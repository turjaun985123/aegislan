// SafeVfs — Windows backend.
//
// The POSIX backend (safe_vfs.cpp) pins the vault root in an open directory
// fd and walks it with openat(O_NOFOLLOW), so no path string is ever
// re-resolved by the kernel and no component can be swapped for a symlink
// mid-walk. This backend reproduces the same invariants with the Win32/NT
// handle model:
//
//   * The root directory is held open as a HANDLE for the life of the
//     SafeVfs (opened once from the canonical path at create()).
//   * Every path component is opened with NtCreateFile using
//     OBJECT_ATTRIBUTES.RootDirectory = the parent directory's HANDLE and
//     a single-component ObjectName. The kernel resolves the name inside
//     that already-open directory object — exactly the dirfd guarantee.
//   * Every open requests FILE_OPEN_REPARSE_POINT, so a symlink, junction
//     or other reparse point is opened as itself (never followed), and the
//     opened handle's FileAttributeTagInformation is checked immediately:
//     FILE_ATTRIBUTE_REPARSE_POINT -> SymlinkBlocked, the ELOOP analogue.
//     The check is performed on the opened object, not on a path, so it
//     has the same race strength as O_NOFOLLOW + fstat.
//   * Directory enumeration is NtQueryDirectoryFile on the directory
//     HANDLE (never a path glob); every returned name is then classified
//     by a handle-relative attribute open — links are seen, never walked.
//   * Rename goes through NtSetInformationFile(FileRenameInformation)
//     with RootDirectory = parent handle; ReplaceIfExists carries the
//     caller's overwrite choice, so the NOREPLACE case is atomic exactly
//     like renameat2(RENAME_NOREPLACE).
//   * Deletes open the target relative to its parent with DELETE access
//     and set FileDispositionInformation on that handle.
//   * All names cross the API boundary as UTF-8 and are converted to
//     UTF-16 for the W/NT calls; the ANSI codepage is never involved.
//
// Known semantic delta vs POSIX (documented in docs/ARCHITECTURE.md):
// name matching follows the volume's case rules (NTFS is normally
// case-insensitive), where Linux is case-sensitive. Escape behaviour —
// "..", absolute paths, symlink/junction escapes — is identical: those
// are rejected by validation before any open, and by the handle chain
// even if validation were bypassed.

#include "safe_vfs.hpp"
#include "safe_vfs_internal.hpp"

#include <algorithm>
#include <array>
#include <chrono>
#include <cstring>
#include <string>
#include <utility>
#include <vector>

namespace aegislan {

using namespace vfs_detail;

namespace {

// ------------------------------------------------------------- NT API
// Prototypes declared locally (the WDK headers are not available under
// MinGW); only the names matter for linking against ntdll.

using NtStatus = LONG;

struct NtUnicodeString {
    USHORT Length;
    USHORT MaximumLength;
    PWSTR Buffer;
};

struct NtObjectAttributes {
    ULONG Length;
    HANDLE RootDirectory;
    NtUnicodeString* ObjectName;
    ULONG Attributes;
    PVOID SecurityDescriptor;
    PVOID SecurityQualityOfService;
};

struct NtIoStatusBlock {
    union {
        NtStatus Status;
        PVOID Pointer;
    } u;
    ULONG_PTR Information;
};

struct NtFileBasicInformation {
    LARGE_INTEGER CreationTime;
    LARGE_INTEGER LastAccessTime;
    LARGE_INTEGER LastWriteTime;
    LARGE_INTEGER ChangeTime;
    ULONG FileAttributes;
};

struct NtFileStandardInformation {
    LARGE_INTEGER AllocationSize;
    LARGE_INTEGER EndOfFile;
    ULONG NumberOfLinks;
    BOOLEAN DeletePending;
    BOOLEAN Directory;
};

struct NtFileAttributeTagInformation {
    ULONG FileAttributes;
    ULONG ReparseTag;
};

struct NtFileNamesInformation {
    ULONG NextEntryOffset;
    ULONG FileIndex;
    ULONG FileNameLength;
    WCHAR FileName[1];
};

struct NtFileDispositionInformation {
    BOOLEAN DeleteFile;
};

extern "C" {
NtStatus NTAPI NtCreateFile(PHANDLE FileHandle, ACCESS_MASK DesiredAccess,
                            NtObjectAttributes* ObjectAttributes,
                            NtIoStatusBlock* IoStatusBlock,
                            LARGE_INTEGER* AllocationSize, ULONG FileAttributes,
                            ULONG ShareAccess, ULONG CreateDisposition,
                            ULONG CreateOptions, PVOID EaBuffer, ULONG EaLength);
NtStatus NTAPI NtQueryInformationFile(HANDLE FileHandle, NtIoStatusBlock* IoStatusBlock,
                                      PVOID FileInformation, ULONG Length,
                                      ULONG FileInformationClass);
NtStatus NTAPI NtSetInformationFile(HANDLE FileHandle, NtIoStatusBlock* IoStatusBlock,
                                    PVOID FileInformation, ULONG Length,
                                    ULONG FileInformationClass);
NtStatus NTAPI NtQueryDirectoryFile(HANDLE FileHandle, HANDLE Event, PVOID ApcRoutine,
                                    PVOID ApcContext, NtIoStatusBlock* IoStatusBlock,
                                    PVOID FileInformation, ULONG Length,
                                    ULONG FileInformationClass, BOOLEAN ReturnSingleEntry,
                                    NtUnicodeString* FileName, BOOLEAN RestartScan);
}  // extern "C"

// FILE_INFORMATION_CLASS values used here.
inline constexpr ULONG kFileBasicInformation = 4;
inline constexpr ULONG kFileStandardInformation = 5;
inline constexpr ULONG kFileRenameInformation = 10;
inline constexpr ULONG kFileNamesInformation = 12;
inline constexpr ULONG kFileDispositionInformation = 13;
inline constexpr ULONG kFileAttributeTagInformation = 35;

// CreateDisposition values.
inline constexpr ULONG kFileOpen = 1;
inline constexpr ULONG kFileCreate = 2;

// CreateOptions values.
inline constexpr ULONG kFileDirectoryFile = 0x00000001;
inline constexpr ULONG kFileSynchronousIoNonalert = 0x00000020;
inline constexpr ULONG kFileNonDirectoryFile = 0x00000040;
inline constexpr ULONG kFileOpenReparsePoint = 0x00200000;
inline constexpr ULONG kFileOpenForBackupIntent = 0x00004000;

// Access masks (winnt.h generic + file-specific bits).
inline constexpr ACCESS_MASK kFileListDirectory = 0x0001;
inline constexpr ACCESS_MASK kFileReadAttributes = 0x0080;
inline constexpr ACCESS_MASK kDeleteAccess = 0x00010000;
inline constexpr ACCESS_MASK kSynchronize = 0x00100000;

inline constexpr ULONG kShareAll = 0x1 | 0x2 | 0x4;  // READ | WRITE | DELETE

// NTSTATUS codes we map precisely.
inline constexpr NtStatus kStatusSuccess = 0;
inline constexpr NtStatus kStatusNoMoreFiles = static_cast<NtStatus>(0x80000006);
inline constexpr NtStatus kStatusObjectNameNotFound = static_cast<NtStatus>(0xC0000034);
inline constexpr NtStatus kStatusObjectPathNotFound = static_cast<NtStatus>(0xC000003A);
inline constexpr NtStatus kStatusObjectNameCollision = static_cast<NtStatus>(0xC0000035);
inline constexpr NtStatus kStatusAccessDenied = static_cast<NtStatus>(0xC0000022);
inline constexpr NtStatus kStatusNotADirectory = static_cast<NtStatus>(0xC0000103);
inline constexpr NtStatus kStatusDeletePending = static_cast<NtStatus>(0xC0000056);
inline constexpr NtStatus kStatusDirectoryNotEmpty = static_cast<NtStatus>(0xC0000101);
inline constexpr NtStatus kStatusCannotDelete = static_cast<NtStatus>(0xC0000121);
inline constexpr NtStatus kStatusSharingViolation = static_cast<NtStatus>(0xC0000043);
inline constexpr NtStatus kStatusFileIsADirectory = static_cast<NtStatus>(0xC00000BA);
inline constexpr NtStatus kStatusDiskFull = static_cast<NtStatus>(0xC000007F);

[[nodiscard]] Error map_nt(NtStatus status, std::string_view context) {
    const std::string ctx(context);
    switch (status) {
        case kStatusObjectNameNotFound:
        case kStatusObjectPathNotFound:
        case kStatusDeletePending:
            return Error{ErrorCode::NotFound, ctx + ": path not found"};
        case kStatusNotADirectory:
            return Error{ErrorCode::NotDirectory, ctx + ": expected directory"};
        case kStatusFileIsADirectory:
            return Error{ErrorCode::NotRegularFile, ctx + ": path is a directory"};
        case kStatusAccessDenied:
        case kStatusCannotDelete:
        case kStatusSharingViolation:
            return Error{ErrorCode::PermissionDenied, ctx + ": permission denied"};
        case kStatusObjectNameCollision:
        case kStatusDirectoryNotEmpty:
            return Error{ErrorCode::AlreadyExists, ctx + ": already exists"};
        case kStatusDiskFull:
            return Error{ErrorCode::IoError, ctx + ": disk full"};
        default: {
            std::string msg = ctx + ": NTSTATUS 0x";
            const auto u = static_cast<uint32_t>(status);
            static constexpr char kHex[] = "0123456789ABCDEF";
            for (int shift = 28; shift >= 0; shift -= 4) {
                msg.push_back(kHex[(u >> static_cast<uint32_t>(shift)) & 0xFU]);
            }
            return Error{ErrorCode::IoError, msg};
        }
    }
}

// ------------------------------------------------------- UTF conversion

[[nodiscard]] bool utf8_to_wide(std::string_view in, std::wstring& out) {
    if (in.empty()) {
        out.clear();
        return true;
    }
    const int need = ::MultiByteToWideChar(CP_UTF8, MB_ERR_INVALID_CHARS, in.data(),
                                           static_cast<int>(in.size()), nullptr, 0);
    if (need <= 0) return false;
    out.assign(static_cast<size_t>(need), L'\0');
    return ::MultiByteToWideChar(CP_UTF8, MB_ERR_INVALID_CHARS, in.data(),
                                 static_cast<int>(in.size()), out.data(), need) == need;
}

[[nodiscard]] bool wide_to_utf8(std::wstring_view in, std::string& out) {
    if (in.empty()) {
        out.clear();
        return true;
    }
    const int need = ::WideCharToMultiByte(CP_UTF8, WC_ERR_INVALID_CHARS, in.data(),
                                           static_cast<int>(in.size()), nullptr, 0,
                                           nullptr, nullptr);
    if (need <= 0) return false;
    out.assign(static_cast<size_t>(need), '\0');
    return ::WideCharToMultiByte(CP_UTF8, WC_ERR_INVALID_CHARS, in.data(),
                                 static_cast<int>(in.size()), out.data(), need,
                                 nullptr, nullptr) == need;
}

// ------------------------------------------------------- handle helpers

struct NtOpenResult {
    NtStatus status{static_cast<NtStatus>(0xC0000001)};  // STATUS_UNSUCCESSFUL
    UniqueFd handle{};
};

// Opens ONE component (`name`, already validated: no separators, no dot
// segments) relative to the open directory `parent`. With
// FILE_OPEN_REPARSE_POINT the object itself is opened, never followed.
[[nodiscard]] NtOpenResult nt_open_relative(HANDLE parent, std::wstring_view name,
                                            ACCESS_MASK access, ULONG disposition,
                                            ULONG options) {
    std::wstring wname(name);
    NtUnicodeString us{};
    us.Length = static_cast<USHORT>(wname.size() * sizeof(WCHAR));
    us.MaximumLength = us.Length;
    us.Buffer = wname.data();

    NtObjectAttributes oa{};
    oa.Length = sizeof(oa);
    oa.RootDirectory = parent;
    oa.ObjectName = &us;
    oa.Attributes = 0;  // case sensitivity follows the volume (see header note)

    NtIoStatusBlock iosb{};
    HANDLE raw = nullptr;
    const NtStatus status = NtCreateFile(
        &raw, access, &oa, &iosb, nullptr, FILE_ATTRIBUTE_NORMAL, kShareAll,
        disposition, options | kFileSynchronousIoNonalert, nullptr, 0);
    NtOpenResult out;
    out.status = status;
    if (status == kStatusSuccess && raw != nullptr && raw != INVALID_HANDLE_VALUE) {
        out.handle.reset(raw);
    }
    return out;
}

struct WinStat {
    bool is_dir{false};
    bool is_reparse{false};
    uint64_t size{0};
    int64_t modified_ms{0};
    ULONG attributes{0};
};

[[nodiscard]] int64_t filetime_to_unix_ms(LARGE_INTEGER ft) noexcept {
    // FILETIME counts 100-ns ticks since 1601-01-01; the Unix epoch offset
    // is 11644473600 seconds.
    const int64_t ticks = static_cast<int64_t>(ft.QuadPart);
    return (ticks - 116444736000000000LL) / 10000LL;
}

// Queries basic + standard + tag information on an open handle.
[[nodiscard]] bool query_stat(HANDLE handle, WinStat& out) {
    NtIoStatusBlock iosb{};
    NtFileBasicInformation basic{};
    if (NtQueryInformationFile(handle, &iosb, &basic, sizeof(basic),
                                 kFileBasicInformation) != kStatusSuccess) {
        return false;
    }
    NtFileStandardInformation standard{};
    if (NtQueryInformationFile(handle, &iosb, &standard, sizeof(standard),
                                 kFileStandardInformation) != kStatusSuccess) {
        return false;
    }
    NtFileAttributeTagInformation tag{};
    ULONG attrs = basic.FileAttributes;
    if (NtQueryInformationFile(handle, &iosb, &tag, sizeof(tag),
                                 kFileAttributeTagInformation) == kStatusSuccess) {
        attrs = tag.FileAttributes;
    }
    out.is_dir = standard.Directory != 0;
    out.is_reparse = (attrs & FILE_ATTRIBUTE_REPARSE_POINT) != 0;
    out.size = standard.Directory
                   ? 0
                   : static_cast<uint64_t>(std::max<LONGLONG>(0, standard.EndOfFile.QuadPart));
    out.modified_ms = filetime_to_unix_ms(basic.LastWriteTime);
    out.attributes = attrs;
    return true;
}

// Stats one component by opening it for attributes only, relative to its
// parent handle, without following reparse points.
[[nodiscard]] Result<WinStat> stat_relative(HANDLE parent, std::string_view name,
                                            std::string_view context) {
    std::wstring wname;
    if (!utf8_to_wide(name, wname)) {
        return make_error(ErrorCode::InvalidArgument,
                          std::string(context) + ": name is not valid UTF-8");
    }
    auto opened = nt_open_relative(parent, wname, kFileReadAttributes | kSynchronize,
                                   kFileOpen, kFileOpenReparsePoint | kFileOpenForBackupIntent);
    if (opened.status != kStatusSuccess) {
        return std::unexpected(map_nt(opened.status, context));
    }
    WinStat st;
    if (!query_stat(opened.handle.get(), st)) {
        return make_error(ErrorCode::IoError, std::string(context) + ": cannot stat entry");
    }
    return st;
}

// Enumerates the raw UTF-16 names inside an open directory handle.
// Handle-relative (NtQueryDirectoryFile), never a path glob.
[[nodiscard]] Result<std::vector<std::wstring>> enumerate_names(HANDLE dir) {
    std::vector<std::wstring> names;
    std::vector<uint8_t> buffer(64 * 1024);
    bool restart = true;
    while (true) {
        NtIoStatusBlock iosb{};
        const NtStatus status = NtQueryDirectoryFile(
            dir, nullptr, nullptr, nullptr, &iosb, buffer.data(),
            static_cast<ULONG>(buffer.size()), kFileNamesInformation, FALSE,
            nullptr, restart ? TRUE : FALSE);
        restart = false;
        if (status == kStatusNoMoreFiles) {
            break;
        }
        if (status != kStatusSuccess) {
            return std::unexpected(map_nt(status, "enumerate directory"));
        }
        size_t offset = 0;
        while (true) {
            const auto* info = reinterpret_cast<const NtFileNamesInformation*>(
                buffer.data() + offset);
            const size_t chars = info->FileNameLength / sizeof(WCHAR);
            std::wstring_view name(info->FileName, chars);
            if (name != L"." && name != L"..") {
                names.emplace_back(name);
            }
            if (info->NextEntryOffset == 0) break;
            offset += info->NextEntryOffset;
        }
    }
    return names;
}

// Marks the object behind `handle` for deletion on close.
[[nodiscard]] bool mark_delete(HANDLE handle) {
    NtFileDispositionInformation disp{};
    disp.DeleteFile = TRUE;
    NtIoStatusBlock iosb{};
    return NtSetInformationFile(handle, &iosb, &disp, sizeof(disp),
                                  kFileDispositionInformation) == kStatusSuccess;
}

// Opens `name` relative to `parent` with DELETE access and marks it
// deleted. Used for files and for directories already known to be empty.
[[nodiscard]] Result<void> delete_relative(HANDLE parent, std::string_view name,
                                           bool is_dir, std::string_view context) {
    std::wstring wname;
    if (!utf8_to_wide(name, wname)) {
        return make_error(ErrorCode::InvalidArgument,
                          std::string(context) + ": name is not valid UTF-8");
    }
    const ULONG options = kFileOpenReparsePoint |
                          (is_dir ? kFileDirectoryFile : kFileNonDirectoryFile);
    auto opened = nt_open_relative(parent, wname, kDeleteAccess | kSynchronize,
                                   kFileOpen, options);
    if (opened.status != kStatusSuccess) {
        return std::unexpected(map_nt(opened.status, context));
    }
    if (!mark_delete(opened.handle.get())) {
        return make_error(ErrorCode::IoError, std::string(context) + ": cannot delete entry");
    }
    return {};  // deletion completes when the handle closes (RAII)
}

// Renames the object behind `handle` to the single component `new_name`
// inside the directory `parent`. ReplaceIfExists mirrors the POSIX
// behaviour split: renameat2(RENAME_NOREPLACE) vs plain renameat.
[[nodiscard]] Result<void> rename_by_handle(HANDLE handle, HANDLE parent,
                                            std::string_view new_name, bool replace,
                                            std::string_view context) {
    std::wstring wname;
    if (!utf8_to_wide(new_name, wname)) {
        return make_error(ErrorCode::InvalidArgument,
                          std::string(context) + ": name is not valid UTF-8");
    }
    struct RenameInfo {
        BOOLEAN ReplaceIfExists;
        HANDLE RootDirectory;
        ULONG FileNameLength;
        WCHAR FileName[256];
    };
    if (wname.size() >= 256) {
        return make_error(ErrorCode::BadRequest,
                          std::string(context) + ": filename too long");
    }
    RenameInfo info{};
    info.ReplaceIfExists = replace ? TRUE : FALSE;
    info.RootDirectory = parent;
    info.FileNameLength = static_cast<ULONG>(wname.size() * sizeof(WCHAR));
    std::memcpy(info.FileName, wname.data(), info.FileNameLength);
    const ULONG total = static_cast<ULONG>(
        offsetof(RenameInfo, FileName) + info.FileNameLength);
    NtIoStatusBlock iosb{};
    const NtStatus status = NtSetInformationFile(handle, &iosb, &info, total,
                                                   kFileRenameInformation);
    if (status != kStatusSuccess) {
        return std::unexpected(map_nt(status, context));
    }
    return {};
}

}  // namespace

// ------------------------------------------------------------------ root

SafeVfs::SafeVfs(UniqueFd root_fd, std::string root_path, std::string root_name, bool allow_hidden)
    : root_fd_(std::move(root_fd)),
      root_path_(std::move(root_path)),
      root_name_(std::move(root_name)),
      allow_hidden_(allow_hidden) {}

Result<SafeVfs> SafeVfs::create(const std::filesystem::path& root_dir, bool allow_hidden) {
    std::error_code ec;
    const auto canon = std::filesystem::canonical(root_dir, ec);
    if (ec) {
        return make_error(ErrorCode::NotFound, "Root directory inaccessible: " + ec.message());
    }
    if (!std::filesystem::is_directory(canon, ec)) {
        return make_error(ErrorCode::NotDirectory, "Root path is not a directory");
    }

    // std::filesystem::path::string() would use the ANSI codepage; the
    // UTF-8 form keeps Bengali/Unicode vault paths intact end to end.
    const std::u8string canon_u8 = canon.u8string();
    const std::string canon_str(reinterpret_cast<const char*>(canon_u8.data()), canon_u8.size());

    const std::wstring canon_w = canon.wstring();
    UniqueFd fd(::CreateFileW(canon_w.c_str(),
                              FILE_LIST_DIRECTORY | kFileReadAttributes | kSynchronize,
                              kShareAll, nullptr, OPEN_EXISTING,
                              FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT,
                              nullptr));
    if (!fd.valid()) {
        return make_error(ErrorCode::IoError, "open root directory failed");
    }
    BY_HANDLE_FILE_INFORMATION root_info{};
    if (!::GetFileInformationByHandle(fd.get(), &root_info) ||
        (root_info.dwFileAttributes & FILE_ATTRIBUTE_DIRECTORY) == 0) {
        return make_error(ErrorCode::NotDirectory, "Root path is not a directory");
    }

    const std::u8string name_u8 = canon.filename().u8string();
    std::string name(reinterpret_cast<const char*>(name_u8.data()), name_u8.size());
    if (name.empty()) {
        name = canon_str;
    }
    SafeVfs vfs(std::move(fd), canon_str, std::move(name), allow_hidden);
    // The staging sweep is NOT run here (v2.2.2, same as the POSIX
    // backend): it walks the whole vault and blocked startup on large
    // vaults. main() calls sweep_staging() on a background thread.
    return vfs;
}

// Background orphan cleanup (see the header note in safe_vfs.hpp). The
// staleness horizon is expressed in epoch milliseconds to match WinStat.
size_t SafeVfs::sweep_staging() {
    size_t swept = 0;
    const int64_t now_ms = std::chrono::duration_cast<std::chrono::milliseconds>(
                               std::chrono::system_clock::now().time_since_epoch())
                               .count();
    sweep_staging_locked(root_fd_, 0, swept, now_ms - 60'000);
    swept_staging_count_ = swept;
    return swept;
}

// ------------------------------------------------------------ dir chains

Result<UniqueFd> SafeVfs::open_dir_chain(std::span<const std::string> segments) const {
    // Re-opening the root = duplicating its handle (the POSIX backend
    // re-opens "."; DuplicateHandle is the same fresh-description move).
    HANDLE dup = nullptr;
    if (!::DuplicateHandle(::GetCurrentProcess(), root_fd_.get(), ::GetCurrentProcess(),
                           &dup, 0, FALSE, DUPLICATE_SAME_ACCESS)) {
        return make_error(ErrorCode::IoError, "open root directory failed");
    }
    UniqueFd cur(dup);
    for (const auto& seg : segments) {
        std::wstring wseg;
        if (!utf8_to_wide(seg, wseg)) {
            return make_error(ErrorCode::InvalidArgument, "path segment is not valid UTF-8");
        }
        auto opened = nt_open_relative(cur.get(), wseg,
                                       kFileListDirectory | kFileReadAttributes | kSynchronize,
                                       kFileOpen,
                                       kFileDirectoryFile | kFileOpenReparsePoint |
                                           kFileOpenForBackupIntent);
        if (opened.status != kStatusSuccess) {
            return std::unexpected(map_nt(opened.status, "open directory"));
        }
        WinStat st;
        if (!query_stat(opened.handle.get(), st)) {
            return make_error(ErrorCode::IoError, "open directory: cannot stat entry");
        }
        if (st.is_reparse) {
            return make_error(ErrorCode::SymlinkBlocked, "open directory: symbolic link blocked");
        }
        if (!st.is_dir) {
            return make_error(ErrorCode::NotDirectory, "open directory: expected directory");
        }
        cur = std::move(opened.handle);
    }
    return cur;
}

// ----------------------------------------------------------------- sweep

void SafeVfs::sweep_staging_locked(const UniqueFd& dir_fd, int depth, size_t& swept,
                                   int64_t stale_before) const {
    if (depth > static_cast<int>(kMaxPathDepth)) {
        return;
    }
    auto names = enumerate_names(dir_fd.get());
    if (!names) return;  // best effort, like the POSIX sweep

    std::vector<std::string> subdirs;
    for (const auto& wname : *names) {
        std::string name;
        if (!wide_to_utf8(wname, name)) continue;
        auto st = stat_relative(dir_fd.get(), name, "sweep");
        if (!st) continue;
        if (!st->is_dir && !st->is_reparse && is_internal_temp_name(name) &&
            st->modified_ms <= stale_before) {
            if (delete_relative(dir_fd.get(), name, false, "sweep")) {
                ++swept;
            }
        } else if (st->is_dir && !st->is_reparse) {
            subdirs.push_back(name);
        }
    }
    for (const auto& sub : subdirs) {
        std::wstring wsub;
        if (!utf8_to_wide(sub, wsub)) continue;
        auto opened = nt_open_relative(dir_fd.get(), wsub,
                                       kFileListDirectory | kFileReadAttributes | kSynchronize,
                                       kFileOpen,
                                       kFileDirectoryFile | kFileOpenReparsePoint |
                                           kFileOpenForBackupIntent);
        if (opened.status == kStatusSuccess) {
            sweep_staging_locked(opened.handle, depth + 1, swept, stale_before);
        }
    }
}

// ---------------------------------------------------------------- listing

Result<std::vector<FileEntry>> SafeVfs::list_directory(std::string_view rel_path,
                                                       size_t limit) const {
    auto segs = split_and_validate(rel_path, false);
    if (!segs) return std::unexpected(segs.error());

    auto dir_fd = open_dir_chain(*segs);
    if (!dir_fd) return std::unexpected(dir_fd.error());

    auto names = enumerate_names(dir_fd->get());
    if (!names) return std::unexpected(names.error());

    const std::string base_rel = normalize_clean_rel_path(*segs);
    std::vector<FileEntry> entries;
    for (const auto& wname : *names) {
        std::string name;
        if (!wide_to_utf8(wname, name)) continue;
        if (is_internal_temp_name(name)) continue;
        if (!allow_hidden_ && !name.empty() && name.front() == '.') continue;

        auto st = stat_relative(dir_fd->get(), name, "list directory");
        if (!st) continue;
        // Explicitly ignore symbolic links and every non-regular,
        // non-directory object — the same rule as the POSIX listing.
        if (st->is_reparse) continue;
        if (!st->is_dir) {
            // Confirm the entry is a plain disk file, not a device.
            std::wstring wn;
            if (!utf8_to_wide(name, wn)) continue;
            auto o = nt_open_relative(dir_fd->get(), wn, kFileReadAttributes | kSynchronize,
                                      kFileOpen,
                                      kFileOpenReparsePoint | kFileNonDirectoryFile);
            if (o.status != kStatusSuccess) continue;
            if (::GetFileType(o.handle.get()) != FILE_TYPE_DISK) continue;
        }

        const bool is_dir = st->is_dir;
        std::string child_rel = (base_rel == "/")
                                    ? ("/" + name)
                                    : (base_rel + "/" + name);
        std::string mime = is_dir ? "inode/directory" : mime_type_for_name(name);
        entries.push_back(FileEntry{
            .name = name,
            .rel_path = std::move(child_rel),
            .is_dir = is_dir,
            .size = is_dir ? 0ULL : st->size,
            .modified_ms = st->modified_ms,
            .mime_type = std::move(mime),
            .previewable = !is_dir && is_previewable_mime(
                                          mime_type_for_name(name))});
        if (entries.size() >= limit) {
            break;
        }
    }
    return entries;
}

// ------------------------------------------------------------------ read

Result<OpenedFile> SafeVfs::open_file_for_read(std::string_view rel_path) const {
    auto segs = split_and_validate(rel_path, false);
    if (!segs) return std::unexpected(segs.error());
    if (segs->empty()) {
        return make_error(ErrorCode::NotRegularFile, "Cannot read root directory as file");
    }

    const std::string filename = segs->back();
    const std::span<const std::string> parent_segs(segs->data(), segs->size() - 1);
    auto parent_fd = open_dir_chain(parent_segs);
    if (!parent_fd) return std::unexpected(parent_fd.error());

    std::wstring wname;
    if (!utf8_to_wide(filename, wname)) {
        return make_error(ErrorCode::InvalidArgument, "filename is not valid UTF-8");
    }
    auto opened = nt_open_relative(parent_fd->get(), wname,
                                   GENERIC_READ | kSynchronize, kFileOpen,
                                   kFileNonDirectoryFile | kFileOpenReparsePoint);
    if (opened.status != kStatusSuccess) {
        return std::unexpected(map_nt(opened.status, "open file"));
    }
    WinStat st;
    if (!query_stat(opened.handle.get(), st)) {
        return make_error(ErrorCode::IoError, "fstat file failed");
    }
    if (st.is_reparse) {
        return make_error(ErrorCode::SymlinkBlocked, "open file: symbolic link blocked");
    }
    if (st.is_dir) {
        return make_error(ErrorCode::NotRegularFile, "Requested path is a directory");
    }
    if (::GetFileType(opened.handle.get()) != FILE_TYPE_DISK) {
        return make_error(ErrorCode::Forbidden, "Special file type blocked");
    }

    return OpenedFile{
        .fd = std::move(opened.handle),
        .size = st.size,
        .modified_ms = st.modified_ms,
        .name = filename,
        .mime_type = mime_type_for_name(filename)};
}

// ---------------------------------------------------------------- uploads

SafeVfs::AtomicUpload::AtomicUpload(UniqueFd parent_fd,
                                    UniqueFd tmp_fd,
                                    std::string tmp_name,
                                    std::string target_name,
                                    bool allow_overwrite)
    : parent_fd_(std::move(parent_fd)),
      tmp_fd_(std::move(tmp_fd)),
      tmp_name_(std::move(tmp_name)),
      target_name_(std::move(target_name)),
      allow_overwrite_(allow_overwrite) {}

SafeVfs::AtomicUpload::~AtomicUpload() {
    abort();
}

SafeVfs::AtomicUpload::AtomicUpload(AtomicUpload&& other) noexcept
    : parent_fd_(std::move(other.parent_fd_)),
      tmp_fd_(std::move(other.tmp_fd_)),
      tmp_name_(std::move(other.tmp_name_)),
      target_name_(std::move(other.target_name_)),
      bytes_written_(other.bytes_written_),
      committed_(other.committed_),
      allow_overwrite_(other.allow_overwrite_) {
    other.committed_ = true;
}

SafeVfs::AtomicUpload& SafeVfs::AtomicUpload::operator=(AtomicUpload&& other) noexcept {
    if (this != &other) {
        abort();
        parent_fd_ = std::move(other.parent_fd_);
        tmp_fd_ = std::move(other.tmp_fd_);
        tmp_name_ = std::move(other.tmp_name_);
        target_name_ = std::move(other.target_name_);
        bytes_written_ = other.bytes_written_;
        committed_ = other.committed_;
        allow_overwrite_ = other.allow_overwrite_;
        other.committed_ = true;
    }
    return *this;
}

Result<void> SafeVfs::AtomicUpload::write_chunk(std::span<const uint8_t> data) {
    if (!tmp_fd_.valid() || committed_) {
        return make_error(ErrorCode::InternalError, "Invalid upload state");
    }
    size_t offset = 0;
    while (offset < data.size()) {
        DWORD wrote = 0;
        const DWORD want = static_cast<DWORD>(data.size() - offset);
        if (!::WriteFile(tmp_fd_.get(), data.data() + offset, want, &wrote, nullptr)) {
            return make_error(ErrorCode::IoError, "upload write failed");
        }
        offset += wrote;
        bytes_written_ += wrote;
    }
    return {};
}

Result<void> SafeVfs::AtomicUpload::commit() {
    if (!tmp_fd_.valid() || !parent_fd_.valid() || committed_) {
        return make_error(ErrorCode::InternalError, "Cannot commit closed upload");
    }
    // Same pre-rename target checks as the POSIX backend.
    bool target_exists = false;
    auto target = stat_relative(parent_fd_.get(), target_name_, "upload commit");
    if (target) {
        target_exists = true;
        if (target->is_reparse) {
            abort();
            return make_error(ErrorCode::SymlinkBlocked, "Refusing to overwrite symbolic link");
        }
        if (target->is_dir) {
            abort();
            return make_error(ErrorCode::AlreadyExists, "Target is an existing directory");
        }
        if (!allow_overwrite_) {
            abort();
            return make_error(ErrorCode::AlreadyExists, "Target file already exists");
        }
    }

    // Durability before the rename, exactly like fdatasync on POSIX: a
    // flush failure is a commit failure — abort, no rename.
    if (!::FlushFileBuffers(tmp_fd_.get())) {
        abort();
        return make_error(ErrorCode::IoError, "upload commit flush failed");
    }

    // Rename by handle: a DELETE-access handle on the staging file, renamed
    // relative to the parent directory handle. ReplaceIfExists is true only
    // on the caller-requested replacement path (with an existing regular
    // target verified above); every other commit is NOREPLACE-atomic.
    std::wstring wtmp;
    if (!utf8_to_wide(tmp_name_, wtmp)) {
        abort();
        return make_error(ErrorCode::InvalidArgument, "staging name is not valid UTF-8");
    }
    auto rename_handle = nt_open_relative(parent_fd_.get(), wtmp,
                                          kDeleteAccess | kSynchronize, kFileOpen,
                                          kFileNonDirectoryFile | kFileOpenReparsePoint);
    if (rename_handle.status != kStatusSuccess) {
        abort();
        return std::unexpected(map_nt(rename_handle.status, "upload commit"));
    }
    tmp_fd_.reset();
    const bool replace = allow_overwrite_ && target_exists;
    auto renamed = rename_by_handle(rename_handle.handle.get(), parent_fd_.get(),
                                    target_name_, replace, "upload commit");
    if (!renamed) {
        abort();
        return renamed;
    }
    committed_ = true;
    // Best-effort parent-directory flush, mirroring the POSIX fsync note:
    // the rename already happened; only name durability is at stake.
    (void)::FlushFileBuffers(parent_fd_.get());
    return {};
}

void SafeVfs::AtomicUpload::abort() noexcept {
    tmp_fd_.reset();
    if (!committed_ && parent_fd_.valid() && !tmp_name_.empty()) {
        (void)delete_relative(parent_fd_.get(), tmp_name_, false, "abort upload");
        committed_ = true;
    }
}

Result<SafeVfs::AtomicUpload> SafeVfs::begin_atomic_upload(std::string_view dir_rel_path,
                                                           std::string_view raw_filename,
                                                           bool allow_overwrite) const {
    auto clean_name = validate_single_name(raw_filename);
    if (!clean_name) return std::unexpected(clean_name.error());

    auto dir_segs = split_and_validate(dir_rel_path, false);
    if (!dir_segs) return std::unexpected(dir_segs.error());

    auto parent_fd = open_dir_chain(*dir_segs);
    if (!parent_fd) return std::unexpected(parent_fd.error());

    auto existing = stat_relative(parent_fd->get(), *clean_name, "create staging file");
    if (existing) {
        if (existing->is_reparse) {
            return make_error(ErrorCode::SymlinkBlocked, "Target is a symbolic link");
        }
        if (existing->is_dir) {
            return make_error(ErrorCode::AlreadyExists, "Target is an existing directory");
        }
        if (!allow_overwrite) {
            return make_error(ErrorCode::AlreadyExists, "Target file already exists");
        }
    }

    // Unpredictable staging names from the CSPRNG, fail-closed — identical
    // contract to the POSIX backend (W8-1).
    for (int attempt = 0; attempt < kStagingCreateAttempts; ++attempt) {
        std::array<uint8_t, kStagingRandomBytes> rnd{};
        if (!csprng_bytes(rnd)) {
            return make_error(ErrorCode::InternalError,
                              "Secure random source unavailable for staging file");
        }
        const std::string tmp_name = std::string(kTmpPrefix) + bytes_to_hex(rnd);
        std::wstring wtmp;
        if (!utf8_to_wide(tmp_name, wtmp)) continue;
        auto created = nt_open_relative(parent_fd->get(), wtmp,
                                        GENERIC_WRITE | kSynchronize, kFileCreate,
                                        kFileNonDirectoryFile | kFileOpenReparsePoint);
        if (created.status == kStatusSuccess) {
            return AtomicUpload(std::move(*parent_fd), std::move(created.handle), tmp_name,
                                std::move(*clean_name), allow_overwrite);
        }
        if (created.status != kStatusObjectNameCollision) {
            return std::unexpected(map_nt(created.status, "create staging file"));
        }
    }
    return make_error(ErrorCode::AlreadyExists,
                      "Could not allocate a unique staging file name");
}

// ------------------------------------------------------- mkdir / rename

Result<void> SafeVfs::create_directory(std::string_view parent_rel_path,
                                       std::string_view folder_name) const {
    auto clean_name = validate_single_name(folder_name);
    if (!clean_name) return std::unexpected(clean_name.error());

    auto parent_segs = split_and_validate(parent_rel_path, false);
    if (!parent_segs) return std::unexpected(parent_segs.error());

    auto parent_fd = open_dir_chain(*parent_segs);
    if (!parent_fd) return std::unexpected(parent_fd.error());

    std::wstring wname;
    if (!utf8_to_wide(*clean_name, wname)) {
        return make_error(ErrorCode::InvalidArgument, "folder name is not valid UTF-8");
    }
    auto created = nt_open_relative(parent_fd->get(), wname,
                                    kFileReadAttributes | kSynchronize, kFileCreate,
                                    kFileDirectoryFile | kFileOpenForBackupIntent);
    if (created.status != kStatusSuccess) {
        return std::unexpected(map_nt(created.status, "create directory"));
    }
    return {};
}

Result<void> SafeVfs::rename_entry(std::string_view rel_path, std::string_view new_name) const {
    auto clean_new = validate_single_name(new_name);
    if (!clean_new) return std::unexpected(clean_new.error());

    auto segs = split_and_validate(rel_path, false);
    if (!segs) return std::unexpected(segs.error());
    if (segs->empty()) {
        return make_error(ErrorCode::Forbidden, "Cannot rename root directory");
    }

    const std::string old_name = segs->back();
    const std::span<const std::string> parent_segs(segs->data(), segs->size() - 1);
    auto parent_fd = open_dir_chain(parent_segs);
    if (!parent_fd) return std::unexpected(parent_fd.error());

    auto old_st = stat_relative(parent_fd->get(), old_name, "stat rename source");
    if (!old_st) return std::unexpected(old_st.error());
    if (old_st->is_reparse) {
        return make_error(ErrorCode::SymlinkBlocked, "Cannot rename symbolic link");
    }
    auto new_st = stat_relative(parent_fd->get(), *clean_new, "stat rename destination");
    if (new_st) {
        return make_error(ErrorCode::AlreadyExists, "Destination name already exists");
    }

    std::wstring wold;
    if (!utf8_to_wide(old_name, wold)) {
        return make_error(ErrorCode::InvalidArgument, "filename is not valid UTF-8");
    }
    const ULONG options = kFileOpenReparsePoint |
                          (old_st->is_dir ? kFileDirectoryFile : kFileNonDirectoryFile) |
                          (old_st->is_dir ? kFileOpenForBackupIntent : 0UL);
    auto handle = nt_open_relative(parent_fd->get(), wold,
                                   kDeleteAccess | kSynchronize, kFileOpen, options);
    if (handle.status != kStatusSuccess) {
        return std::unexpected(map_nt(handle.status, "rename"));
    }
    // NOREPLACE: a destination appearing after the stat above yields
    // NAME_COLLISION -> AlreadyExists, never a silent overwrite.
    return rename_by_handle(handle.handle.get(), parent_fd->get(), *clean_new,
                            /*replace=*/false, "rename");
}

// ---------------------------------------------------------------- delete

Result<void> SafeVfs::validate_delete_tree_locked(const UniqueFd& dir_fd,
                                                  int depth,
                                                  size_t& total_entries) const {
    if (depth > static_cast<int>(kMaxPathDepth)) {
        return make_error(ErrorCode::BadRequest, "Directory delete depth exceeded");
    }
    auto names = enumerate_names(dir_fd.get());
    if (!names) return std::unexpected(names.error());

    std::vector<std::string> subdirs;
    for (const auto& wname : *names) {
        std::string name;
        if (!wide_to_utf8(wname, name)) {
            return make_error(ErrorCode::InvalidArgument, "directory entry is not valid UTF-8");
        }
        if (++total_entries > kMaxDeleteEntries) {
            return make_error(ErrorCode::PayloadTooLarge,
                              "Directory delete exceeds maximum entry count");
        }
        auto st = stat_relative(dir_fd.get(), name, "fstatat delete validation");
        if (!st) return std::unexpected(st.error());
        if (st->is_reparse) {
            return make_error(ErrorCode::SymlinkBlocked,
                              "Refusing to delete tree containing a symbolic link");
        }
        if (st->is_dir) {
            subdirs.push_back(name);
        } else {
            // Regular-file confirmation (device objects are refused).
            std::wstring wn;
            if (!utf8_to_wide(name, wn)) {
                return make_error(ErrorCode::InvalidArgument, "filename is not valid UTF-8");
            }
            auto o = nt_open_relative(dir_fd.get(), wn, kFileReadAttributes | kSynchronize,
                                      kFileOpen, kFileOpenReparsePoint | kFileNonDirectoryFile);
            if (o.status != kStatusSuccess || ::GetFileType(o.handle.get()) != FILE_TYPE_DISK) {
                return make_error(ErrorCode::SymlinkBlocked,
                                  "Refusing to delete tree containing a special file");
            }
        }
    }
    for (const auto& sub : subdirs) {
        std::wstring wsub;
        if (!utf8_to_wide(sub, wsub)) {
            return make_error(ErrorCode::InvalidArgument, "filename is not valid UTF-8");
        }
        auto opened = nt_open_relative(dir_fd.get(), wsub,
                                       kFileListDirectory | kFileReadAttributes | kSynchronize,
                                       kFileOpen,
                                       kFileDirectoryFile | kFileOpenReparsePoint |
                                           kFileOpenForBackupIntent);
        if (opened.status != kStatusSuccess) {
            return std::unexpected(map_nt(opened.status, "open subdir for delete validation"));
        }
        WinStat st;
        if (!query_stat(opened.handle.get(), st) || st.is_reparse) {
            return make_error(ErrorCode::SymlinkBlocked,
                              "Refusing to delete tree containing a symbolic link");
        }
        auto r = validate_delete_tree_locked(opened.handle, depth + 1, total_entries);
        if (!r) return r;
    }
    return {};
}

Result<void> SafeVfs::remove_dir_recursive_locked(const UniqueFd& parent_fd,
                                                  const std::string& name,
                                                  int depth) const {
    if (depth > static_cast<int>(kMaxPathDepth)) {
        return make_error(ErrorCode::BadRequest, "Directory delete depth exceeded");
    }
    std::wstring wname;
    if (!utf8_to_wide(name, wname)) {
        return make_error(ErrorCode::InvalidArgument, "filename is not valid UTF-8");
    }
    auto sub = nt_open_relative(parent_fd.get(), wname,
                                kFileListDirectory | kFileReadAttributes | kSynchronize,
                                kFileOpen,
                                kFileDirectoryFile | kFileOpenReparsePoint |
                                    kFileOpenForBackupIntent);
    if (sub.status != kStatusSuccess) {
        return std::unexpected(map_nt(sub.status, "open subdir for delete"));
    }

    auto names = enumerate_names(sub.handle.get());
    if (!names) return std::unexpected(names.error());

    std::vector<std::pair<std::string, bool>> children;
    for (const auto& wn : *names) {
        std::string cname;
        if (!wide_to_utf8(wn, cname)) {
            return make_error(ErrorCode::InvalidArgument, "directory entry is not valid UTF-8");
        }
        auto st = stat_relative(sub.handle.get(), cname, "fstatat delete");
        if (!st) return std::unexpected(st.error());
        if (st->is_reparse) {
            return make_error(ErrorCode::SymlinkBlocked,
                              "Refusing to traverse symbolic link during delete");
        }
        if (!st->is_dir) {
            std::wstring wc;
            if (!utf8_to_wide(cname, wc)) {
                return make_error(ErrorCode::InvalidArgument, "filename is not valid UTF-8");
            }
            auto o = nt_open_relative(sub.handle.get(), wc,
                                      kFileReadAttributes | kSynchronize, kFileOpen,
                                      kFileOpenReparsePoint | kFileNonDirectoryFile);
            if (o.status != kStatusSuccess || ::GetFileType(o.handle.get()) != FILE_TYPE_DISK) {
                return make_error(ErrorCode::SymlinkBlocked,
                                  "Refusing to unlink special file during delete");
            }
        }
        children.emplace_back(cname, st->is_dir);
    }

    for (const auto& [cname, is_dir] : children) {
        if (is_dir) {
            auto r = remove_dir_recursive_locked(sub.handle, cname, depth + 1);
            if (!r) return r;
        } else {
            auto r = delete_relative(sub.handle.get(), cname, false, "unlinkat child");
            if (!r) return r;
        }
    }
    sub.handle.reset();
    return delete_relative(parent_fd.get(), name, true, "unlinkat dir");
}

Result<void> SafeVfs::delete_entry(std::string_view rel_path) const {
    auto segs = split_and_validate(rel_path, false);
    if (!segs) return std::unexpected(segs.error());
    if (segs->empty()) {
        return make_error(ErrorCode::Forbidden, "Cannot delete root directory");
    }

    const std::string target = segs->back();
    const std::span<const std::string> parent_segs(segs->data(), segs->size() - 1);
    auto parent_fd = open_dir_chain(parent_segs);
    if (!parent_fd) return std::unexpected(parent_fd.error());

    auto st = stat_relative(parent_fd->get(), target, "stat delete target");
    if (!st) return std::unexpected(st.error());
    if (st->is_reparse) {
        return make_error(ErrorCode::SymlinkBlocked, "Refusing to delete symbolic link");
    }
    if (st->is_dir) {
        // Two-phase delete, identical to POSIX: validate the whole subtree
        // first (any link/special file aborts with nothing unlinked), only
        // then run the unlinking pass.
        std::wstring wtarget;
        if (!utf8_to_wide(target, wtarget)) {
            return make_error(ErrorCode::InvalidArgument, "filename is not valid UTF-8");
        }
        auto sub = nt_open_relative(parent_fd->get(), wtarget,
                                    kFileListDirectory | kFileReadAttributes | kSynchronize,
                                    kFileOpen,
                                    kFileDirectoryFile | kFileOpenReparsePoint |
                                        kFileOpenForBackupIntent);
        if (sub.status != kStatusSuccess) {
            return std::unexpected(map_nt(sub.status, "open dir for delete validation"));
        }
        size_t total_entries = 0;
        auto valid = validate_delete_tree_locked(sub.handle, 0, total_entries);
        if (!valid) return valid;
        sub.handle.reset();
        return remove_dir_recursive_locked(*parent_fd, target, 0);
    }
    // Refuse special files consistently with the read/list paths.
    {
        std::wstring wtarget;
        if (!utf8_to_wide(target, wtarget)) {
            return make_error(ErrorCode::InvalidArgument, "filename is not valid UTF-8");
        }
        auto o = nt_open_relative(parent_fd->get(), wtarget,
                                  kFileReadAttributes | kSynchronize, kFileOpen,
                                  kFileOpenReparsePoint | kFileNonDirectoryFile);
        if (o.status != kStatusSuccess || ::GetFileType(o.handle.get()) != FILE_TYPE_DISK) {
            return make_error(ErrorCode::SymlinkBlocked, "Refusing to delete special file");
        }
    }
    return delete_relative(parent_fd->get(), target, false, "unlinkat");
}

}  // namespace aegislan
