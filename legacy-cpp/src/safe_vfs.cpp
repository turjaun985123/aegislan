#include "safe_vfs.hpp"
#include "safe_vfs_internal.hpp"

#include <algorithm>
#include <array>
#include <atomic>
#include <cerrno>
#include <cstring>
#include <ctime>
#include <dirent.h>
#include <fcntl.h>
#include <sys/stat.h>
#include <sys/syscall.h>
#include <unistd.h>

#ifndef RENAME_NOREPLACE
#define RENAME_NOREPLACE (1U << 0)
#endif

namespace aegislan {

namespace {

using namespace vfs_detail;

[[nodiscard]] Error map_errno(int err, std::string_view context) {
    switch (err) {
        case ELOOP:
            return Error{ErrorCode::SymlinkBlocked, std::string(context) + ": symbolic link blocked"};
        case ENOENT:
            return Error{ErrorCode::NotFound, std::string(context) + ": path not found"};
        case ENOTDIR:
            return Error{ErrorCode::NotDirectory, std::string(context) + ": expected directory"};
        case EACCES:
        case EPERM:
            return Error{ErrorCode::PermissionDenied, std::string(context) + ": permission denied"};
        case EEXIST:
            return Error{ErrorCode::AlreadyExists, std::string(context) + ": already exists"};
        default:
            return Error{ErrorCode::IoError, std::string(context) + ": " + std::strerror(err)};
    }
}

[[nodiscard]] int64_t stat_mtime_ms(const struct stat& st) noexcept {
#if defined(__APPLE__)
    // BSD spelling: st_mtimespec instead of Linux st_mtim.
    return static_cast<int64_t>(st.st_mtimespec.tv_sec) * 1000LL +
           static_cast<int64_t>(st.st_mtimespec.tv_nsec / 1000000L);
#else
    return static_cast<int64_t>(st.st_mtim.tv_sec) * 1000LL +
           static_cast<int64_t>(st.st_mtim.tv_nsec / 1000000L);
#endif
}

// fdatasync(2) equivalent. macOS has no fdatasync; F_FULLFSYNC is the
// stronger Apple durability primitive and the correct stand-in here.
[[nodiscard]] int fdatasync_compat(int fd) noexcept {
#if defined(__APPLE__)
    return ::fcntl(fd, F_FULLFSYNC);
#else
    return ::fdatasync(fd);
#endif
}

// W8-2: renameat2(RENAME_NOREPLACE) so the destination-exists check and the
// rename are a single atomic operation (closes the check-then-rename TOCTOU
// window). Returns 0 on success or the errno value on failure.
// If renameat2 is unavailable at runtime (ENOSYS), falls back to plain
// renameat(); in that fallback the caller MUST already have verified the
// destination does not exist (both call sites do), so the only loss is the
// race window on such kernels — noted here per W8-2.
[[nodiscard]] int rename_noreplace(int old_dirfd, const char* old_name,
                                   int new_dirfd, const char* new_name) {
    static std::atomic<bool> renameat2_unsupported{false};
#ifdef SYS_renameat2
    if (!renameat2_unsupported.load(std::memory_order_relaxed)) {
        if (::syscall(SYS_renameat2, old_dirfd, old_name, new_dirfd, new_name,
                      static_cast<unsigned int>(RENAME_NOREPLACE)) == 0) {
            return 0;
        }
        const int err = errno;
        if (err != ENOSYS) {
            return err;
        }
        renameat2_unsupported.store(true, std::memory_order_relaxed);
    }
#endif
    if (::renameat(old_dirfd, old_name, new_dirfd, new_name) == 0) {
        return 0;
    }
    return errno;
}

}  // namespace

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
        const ssize_t n = ::write(tmp_fd_.get(), data.data() + offset, data.size() - offset);
        if (n > 0) {
            const size_t written = static_cast<size_t>(n);
            offset += written;
            bytes_written_ += written;
        } else if (n < 0 && errno == EINTR) {
            continue;
        } else {
            return std::unexpected(map_errno(errno, "upload write"));
        }
    }
    return {};
}

Result<void> SafeVfs::AtomicUpload::commit() {
    if (!tmp_fd_.valid() || !parent_fd_.valid() || committed_) {
        return make_error(ErrorCode::InternalError, "Cannot commit closed upload");
    }
    // Check target is not an existing symlink or directory right before atomic rename
    struct stat st{};
    bool target_exists = false;
    if (::fstatat(parent_fd_.get(), target_name_.c_str(), &st, AT_SYMLINK_NOFOLLOW) == 0) {
        target_exists = true;
        if (S_ISLNK(st.st_mode)) {
            abort();
            return make_error(ErrorCode::SymlinkBlocked, "Refusing to overwrite symbolic link");
        }
        if (S_ISDIR(st.st_mode)) {
            abort();
            return make_error(ErrorCode::AlreadyExists, "Target is an existing directory");
        }
        if (!S_ISREG(st.st_mode)) {
            abort();
            return make_error(ErrorCode::Forbidden, "Refusing to overwrite special file");
        }
        // W8-2: an existing regular file is refused unless the caller opted
        // in to overwrite at begin_atomic_upload() time. With
        // RENAME_NOREPLACE below this is also enforced atomically.
        if (!allow_overwrite_) {
            abort();
            return make_error(ErrorCode::AlreadyExists, "Target file already exists");
        }
    }

    // W8-7 durability: flush the staging file's data to storage BEFORE the
    // rename, so a crash cannot leave a committed name pointing at lost
    // data. fdatasync failure is a commit failure: abort, no rename.
    if (fdatasync_compat(tmp_fd_.get()) != 0) {
        const int err = errno;
        abort();
        return std::unexpected(map_errno(err, "upload commit fdatasync"));
    }
    tmp_fd_.reset();

    int rename_err = 0;
    if (allow_overwrite_ && target_exists) {
        // Caller-requested replacement: plain atomic renameat is the
        // intended semantics (rename(2) replaces a regular file atomically).
        if (::renameat(parent_fd_.get(), tmp_name_.c_str(),
                       parent_fd_.get(), target_name_.c_str()) != 0) {
            rename_err = errno;
        }
    } else {
        rename_err = rename_noreplace(parent_fd_.get(), tmp_name_.c_str(),
                                      parent_fd_.get(), target_name_.c_str());
    }
    if (rename_err != 0) {
        abort();
        // EEXIST from RENAME_NOREPLACE maps to AlreadyExists via map_errno.
        return std::unexpected(map_errno(rename_err, "upload commit"));
    }
    committed_ = true;
    // W8-7: fsync the parent directory so the new directory entry itself is
    // durable. Best-effort only: the rename has already happened, so a
    // failure here still reports success (the file is committed; only the
    // crash-durability of its name is unguaranteed).
    (void)::fsync(parent_fd_.get());
    return {};
}

void SafeVfs::AtomicUpload::abort() noexcept {
    tmp_fd_.reset();
    if (!committed_ && parent_fd_.valid() && !tmp_name_.empty()) {
        ::unlinkat(parent_fd_.get(), tmp_name_.c_str(), 0);
        committed_ = true;
    }
}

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

    const std::string canon_str = canon.string();
    UniqueFd fd(::open(canon_str.c_str(), O_RDONLY | O_DIRECTORY | O_CLOEXEC));
    if (!fd.valid()) {
        return std::unexpected(map_errno(errno, "open root directory"));
    }

    std::string name = canon.filename().string();
    if (name.empty()) {
        name = canon_str;
    }
    SafeVfs vfs(std::move(fd), canon_str, std::move(name), allow_hidden);
    // W8-1: the orphaned-staging sweep is NOT run here any more (v2.2.2):
    // it recursively walks the whole vault, which blocked startup on large
    // vaults. main() calls sweep_staging() on a background thread after the
    // listener is up; the count is exposed via swept_staging_files().
    return vfs;
}

// Background orphan cleanup (see the header note). Runs the recursive sweep
// with a 60-second staleness horizon: a staging file younger than that may
// belong to an upload in flight right now and is left alone; anything older
// can only be the residue of a crashed or killed process.
size_t SafeVfs::sweep_staging() {
    size_t swept = 0;
    const int64_t stale_before = static_cast<int64_t>(std::time(nullptr)) - 60;
    sweep_staging_locked(root_fd_, 0, swept, stale_before);
    swept_staging_count_ = swept;
    return swept;
}

// W8-1: fd-relative recursive sweep. Only regular files whose name starts
// with the staging prefix are unlinked; subdirectories are entered through
// the same O_NOFOLLOW openat chain as everything else (a symlinked dir
// fails openat with ELOOP and is skipped), so confinement is unchanged.
// Depth-bounded by kMaxPathDepth. Best-effort: individual failures are
// ignored — a leftover staging file is harmless (listings hide the prefix
// and path validation rejects it).
void SafeVfs::sweep_staging_locked(const UniqueFd& dir_fd, int depth, size_t& swept,
                                   int64_t stale_before) const {
    if (depth > static_cast<int>(kMaxPathDepth)) {
        return;
    }
    UniqueFd dup_for_dir(::fcntl(dir_fd.get(), F_DUPFD_CLOEXEC, 0));
    if (!dup_for_dir.valid()) {
        return;
    }
    UniqueDir dir(::fdopendir(dup_for_dir.get()));
    if (!dir) {
        return;
    }
    (void)dup_for_dir.release();

    std::vector<std::string> subdirs;
    while (true) {
        errno = 0;
        const struct dirent* ent = ::readdir(dir.get());
        if (ent == nullptr) {
            break;
        }
        const std::string_view name(ent->d_name);
        if (name == "." || name == "..") {
            continue;
        }
        struct stat st{};
        if (::fstatat(dir_fd.get(), ent->d_name, &st, AT_SYMLINK_NOFOLLOW) != 0) {
            continue;
        }
        if (S_ISREG(st.st_mode) && is_internal_temp_name(name) &&
            static_cast<int64_t>(st.st_mtime) <= stale_before) {
            if (::unlinkat(dir_fd.get(), ent->d_name, 0) == 0) {
                ++swept;
            }
        } else if (S_ISDIR(st.st_mode)) {
            subdirs.emplace_back(name);
        }
    }
    dir.reset();

    for (const auto& sub : subdirs) {
        UniqueFd sub_fd(::openat(dir_fd.get(), sub.c_str(),
                                 O_RDONLY | O_DIRECTORY | O_NOFOLLOW | O_CLOEXEC));
        if (sub_fd.valid()) {
            sweep_staging_locked(sub_fd, depth + 1, swept, stale_before);
        }
    }
}

Result<UniqueFd> SafeVfs::open_dir_chain(std::span<const std::string> segments) const {
    // Re-open the root through openat(".", ...) instead of dup(): dup shares the
    // directory file offset, so a previous readdir() would leave the next listing
    // at EOF. openat() creates a fresh open file description each time.
    UniqueFd cur(::openat(root_fd_.get(), ".", O_RDONLY | O_DIRECTORY | O_NOFOLLOW | O_CLOEXEC));
    if (!cur.valid()) {
        return std::unexpected(map_errno(errno, "open root directory"));
    }
    for (const auto& seg : segments) {
        UniqueFd next(::openat(cur.get(), seg.c_str(), O_RDONLY | O_DIRECTORY | O_NOFOLLOW | O_CLOEXEC));
        if (!next.valid()) {
            return std::unexpected(map_errno(errno, "open directory"));
        }
        cur = std::move(next);
    }
    return cur;
}

Result<std::vector<FileEntry>> SafeVfs::list_directory(std::string_view rel_path,
                                                      size_t limit) const {
    auto segs = split_and_validate(rel_path, false);
    if (!segs) return std::unexpected(segs.error());

    auto dir_fd = open_dir_chain(*segs);
    if (!dir_fd) return std::unexpected(dir_fd.error());

    // fdopendir takes ownership of the fd passed to it
    UniqueFd fd_for_dir(::fcntl(dir_fd->get(), F_DUPFD_CLOEXEC, 0));
    if (!fd_for_dir.valid()) {
        return std::unexpected(map_errno(errno, "dup dir fd"));
    }
    UniqueDir dir(::fdopendir(fd_for_dir.get()));
    if (!dir) {
        return std::unexpected(map_errno(errno, "fdopendir"));
    }
    (void)fd_for_dir.release();

    const std::string base_rel = normalize_clean_rel_path(*segs);
    std::vector<FileEntry> entries;

    while (true) {
        errno = 0;
        const struct dirent* ent = ::readdir(dir.get());
        if (ent == nullptr) {
            if (errno != 0) {
                return std::unexpected(map_errno(errno, "readdir"));
            }
            break;
        }
        const std::string_view name(ent->d_name);
        if (name == "." || name == ".." || is_internal_temp_name(name)) {
            continue;
        }
        if (!allow_hidden_ && name.front() == '.') {
            continue;
        }

        struct stat st{};
        if (::fstatat(dir_fd->get(), ent->d_name, &st, AT_SYMLINK_NOFOLLOW) != 0) {
            continue;
        }
        // Explicitly ignore symbolic links, FIFOs, sockets, and device nodes.
        if (!S_ISREG(st.st_mode) && !S_ISDIR(st.st_mode)) {
            continue;
        }

        const bool is_dir = S_ISDIR(st.st_mode);
        std::string child_rel = (base_rel == "/")
                                    ? ("/" + std::string(name))
                                    : (base_rel + "/" + std::string(name));
        std::string mime = is_dir ? "inode/directory" : mime_type_for_name(name);

        entries.push_back(FileEntry{
            .name = std::string(name),
            .rel_path = std::move(child_rel),
            .is_dir = is_dir,
            .size = is_dir ? 0ULL : static_cast<uint64_t>(std::max<off_t>(0, st.st_size)),
            .modified_ms = stat_mtime_ms(st),
            .mime_type = mime,
            .previewable = !is_dir && is_previewable_mime(mime)});
        // W8-3: stop collecting (and scanning) once the cap is reached so a
        // huge directory cannot grow this vector without bound. Callers
        // detect the truncation as entries.size() >= limit; with the
        // default limit (10001) the router's >10000 check keeps reporting
        // its `truncated` flag exactly as before.
        if (entries.size() >= limit) {
            break;
        }
    }
    return entries;
}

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

    // O_NONBLOCK prevents blocking forever if an attacker dropped a FIFO in the directory
    UniqueFd fd(::openat(parent_fd->get(), filename.c_str(),
                         O_RDONLY | O_NOFOLLOW | O_NONBLOCK | O_CLOEXEC));
    if (!fd.valid()) {
        return std::unexpected(map_errno(errno, "open file"));
    }

    struct stat st{};
    if (::fstat(fd.get(), &st) != 0) {
        return std::unexpected(map_errno(errno, "fstat file"));
    }
    if (!S_ISREG(st.st_mode)) {
        if (S_ISDIR(st.st_mode)) {
            return make_error(ErrorCode::NotRegularFile, "Requested path is a directory");
        }
        return make_error(ErrorCode::Forbidden, "Special file type blocked");
    }

    const int flags = ::fcntl(fd.get(), F_GETFL, 0);
    if (flags >= 0) {
        ::fcntl(fd.get(), F_SETFL, flags & ~O_NONBLOCK);
    }

    return OpenedFile{
        .fd = std::move(fd),
        .size = static_cast<uint64_t>(std::max<off_t>(0, st.st_size)),
        .modified_ms = stat_mtime_ms(st),
        .name = filename,
        .mime_type = mime_type_for_name(filename)};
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

    struct stat st{};
    if (::fstatat(parent_fd->get(), clean_name->c_str(), &st, AT_SYMLINK_NOFOLLOW) == 0) {
        if (S_ISLNK(st.st_mode)) {
            return make_error(ErrorCode::SymlinkBlocked, "Target is a symbolic link");
        }
        if (S_ISDIR(st.st_mode)) {
            return make_error(ErrorCode::AlreadyExists, "Target is an existing directory");
        }
        if (!S_ISREG(st.st_mode)) {
            return make_error(ErrorCode::Forbidden, "Target is a special file");
        }
        // W8-2: fail fast (before any bytes are uploaded) when the caller
        // did not request overwrite; commit() re-checks atomically.
        if (!allow_overwrite) {
            return make_error(ErrorCode::AlreadyExists, "Target file already exists");
        }
    }

    // W8-1 (M-3): the staging name must be unpredictable. If the CSPRNG
    // fails, fail closed — never fall back to a guessable name. On the
    // (astronomically unlikely) EEXIST collision, retry with fresh
    // randomness up to kStagingCreateAttempts times. Nothing in the tree
    // parses the suffix length (only the kTmpPrefix prefix is matched), so
    // widening it to 16 bytes / 32 hex chars is safe.
    for (int attempt = 0; attempt < kStagingCreateAttempts; ++attempt) {
        std::array<uint8_t, kStagingRandomBytes> rnd{};
        if (!csprng_bytes(rnd)) {
            return make_error(ErrorCode::InternalError,
                              "Secure random source unavailable for staging file");
        }
        const std::string tmp_name = std::string(kTmpPrefix) + bytes_to_hex(rnd);

        UniqueFd tmp_fd(::openat(parent_fd->get(), tmp_name.c_str(),
                                 O_WRONLY | O_CREAT | O_EXCL | O_NOFOLLOW | O_CLOEXEC, 0644));
        if (tmp_fd.valid()) {
            return AtomicUpload(std::move(*parent_fd), std::move(tmp_fd), tmp_name,
                                std::move(*clean_name), allow_overwrite);
        }
        if (errno != EEXIST) {
            return std::unexpected(map_errno(errno, "create staging file"));
        }
    }
    return make_error(ErrorCode::AlreadyExists,
                      "Could not allocate a unique staging file name");
}

Result<void> SafeVfs::create_directory(std::string_view parent_rel_path,
                                       std::string_view folder_name) const {
    auto clean_name = validate_single_name(folder_name);
    if (!clean_name) return std::unexpected(clean_name.error());

    auto parent_segs = split_and_validate(parent_rel_path, false);
    if (!parent_segs) return std::unexpected(parent_segs.error());

    auto parent_fd = open_dir_chain(*parent_segs);
    if (!parent_fd) return std::unexpected(parent_fd.error());

    if (::mkdirat(parent_fd->get(), clean_name->c_str(), 0755) != 0) {
        return std::unexpected(map_errno(errno, "mkdirat"));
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

    struct stat old_st{};
    if (::fstatat(parent_fd->get(), old_name.c_str(), &old_st, AT_SYMLINK_NOFOLLOW) != 0) {
        return std::unexpected(map_errno(errno, "stat rename source"));
    }
    if (S_ISLNK(old_st.st_mode)) {
        return make_error(ErrorCode::SymlinkBlocked, "Cannot rename symbolic link");
    }

    struct stat new_st{};
    if (::fstatat(parent_fd->get(), clean_new->c_str(), &new_st, AT_SYMLINK_NOFOLLOW) == 0) {
        return make_error(ErrorCode::AlreadyExists, "Destination name already exists");
    }

    // W8-2: RENAME_NOREPLACE makes the destination check atomic with the
    // rename; a destination appearing after the fstatat above now yields
    // EEXIST -> AlreadyExists instead of silently overwriting. (On ENOSYS
    // kernels rename_noreplace falls back to check+renameat; the fstatat
    // check above is that fallback's check.)
    const int rename_err = rename_noreplace(parent_fd->get(), old_name.c_str(),
                                            parent_fd->get(), clean_new->c_str());
    if (rename_err != 0) {
        return std::unexpected(map_errno(rename_err, "renameat"));
    }
    return {};
}

// W8-4 phase 1: walk the subtree rooted at dir_fd (already opened
// O_NOFOLLOW) and validate EVERY entry before anything is unlinked. Any
// symlink or special file (FIFO/socket/device) anywhere in the tree fails
// the whole delete with SymlinkBlocked, so a hostile node deep in the tree
// can no longer leave a half-deleted directory behind (M-4). Total entries
// are bounded by kMaxDeleteEntries.
Result<void> SafeVfs::validate_delete_tree_locked(const UniqueFd& dir_fd,
                                                  int depth,
                                                  size_t& total_entries) const {
    if (depth > static_cast<int>(kMaxPathDepth)) {
        return make_error(ErrorCode::BadRequest, "Directory delete depth exceeded");
    }
    UniqueFd dup_for_dir(::fcntl(dir_fd.get(), F_DUPFD_CLOEXEC, 0));
    if (!dup_for_dir.valid()) {
        return std::unexpected(map_errno(errno, "dup subdir fd"));
    }
    UniqueDir dir(::fdopendir(dup_for_dir.get()));
    if (!dir) {
        return std::unexpected(map_errno(errno, "fdopendir delete validation"));
    }
    (void)dup_for_dir.release();

    std::vector<std::string> subdirs;
    while (true) {
        errno = 0;
        const struct dirent* ent = ::readdir(dir.get());
        if (ent == nullptr) {
            if (errno != 0) return std::unexpected(map_errno(errno, "readdir delete validation"));
            break;
        }
        const std::string_view cname(ent->d_name);
        if (cname == "." || cname == "..") continue;
        if (++total_entries > kMaxDeleteEntries) {
            return make_error(ErrorCode::PayloadTooLarge,
                              "Directory delete exceeds maximum entry count");
        }
        struct stat st{};
        if (::fstatat(dir_fd.get(), ent->d_name, &st, AT_SYMLINK_NOFOLLOW) != 0) {
            return std::unexpected(map_errno(errno, "fstatat delete validation"));
        }
        if (S_ISLNK(st.st_mode)) {
            return make_error(ErrorCode::SymlinkBlocked,
                              "Refusing to delete tree containing a symbolic link");
        }
        if (S_ISDIR(st.st_mode)) {
            subdirs.emplace_back(cname);
        } else if (!S_ISREG(st.st_mode)) {
            return make_error(ErrorCode::SymlinkBlocked,
                              "Refusing to delete tree containing a special file");
        }
    }
    dir.reset();

    for (const auto& sub : subdirs) {
        UniqueFd sub_fd(::openat(dir_fd.get(), sub.c_str(),
                                 O_RDONLY | O_DIRECTORY | O_NOFOLLOW | O_CLOEXEC));
        if (!sub_fd.valid()) {
            return std::unexpected(map_errno(errno, "open subdir for delete validation"));
        }
        auto r = validate_delete_tree_locked(sub_fd, depth + 1, total_entries);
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
    UniqueFd sub_fd(::openat(parent_fd.get(), name.c_str(), O_RDONLY | O_DIRECTORY | O_NOFOLLOW | O_CLOEXEC));
    if (!sub_fd.valid()) {
        return std::unexpected(map_errno(errno, "open subdir for delete"));
    }

    UniqueFd dup_for_dir(::fcntl(sub_fd.get(), F_DUPFD_CLOEXEC, 0));
    if (!dup_for_dir.valid()) {
        return std::unexpected(map_errno(errno, "dup subdir fd"));
    }
    UniqueDir dir(::fdopendir(dup_for_dir.get()));
    if (!dir) {
        return std::unexpected(map_errno(errno, "fdopendir delete"));
    }
    (void)dup_for_dir.release();

    std::vector<std::pair<std::string, bool>> children;
    while (true) {
        errno = 0;
        const struct dirent* ent = ::readdir(dir.get());
        if (ent == nullptr) {
            if (errno != 0) return std::unexpected(map_errno(errno, "readdir delete"));
            break;
        }
        const std::string_view cname(ent->d_name);
        if (cname == "." || cname == "..") continue;
        struct stat st{};
        if (::fstatat(sub_fd.get(), ent->d_name, &st, AT_SYMLINK_NOFOLLOW) != 0) {
            return std::unexpected(map_errno(errno, "fstatat delete"));
        }
        if (S_ISLNK(st.st_mode)) {
            return make_error(ErrorCode::SymlinkBlocked, "Refusing to traverse symbolic link during delete");
        }
        // W8-4: phase 1 already validated the tree, but re-check here so a
        // node swapped in after validation is still never unlinked blind.
        if (!S_ISDIR(st.st_mode) && !S_ISREG(st.st_mode)) {
            return make_error(ErrorCode::SymlinkBlocked,
                              "Refusing to unlink special file during delete");
        }
        children.emplace_back(std::string(cname), S_ISDIR(st.st_mode));
    }
    dir.reset();

    for (const auto& [cname, is_dir] : children) {
        if (is_dir) {
            auto r = remove_dir_recursive_locked(sub_fd, cname, depth + 1);
            if (!r) return r;
        } else {
            if (::unlinkat(sub_fd.get(), cname.c_str(), 0) != 0) {
                return std::unexpected(map_errno(errno, "unlinkat child"));
            }
        }
    }
    sub_fd.reset();
    if (::unlinkat(parent_fd.get(), name.c_str(), AT_REMOVEDIR) != 0) {
        return std::unexpected(map_errno(errno, "unlinkat dir"));
    }
    return {};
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

    struct stat st{};
    if (::fstatat(parent_fd->get(), target.c_str(), &st, AT_SYMLINK_NOFOLLOW) != 0) {
        return std::unexpected(map_errno(errno, "stat delete target"));
    }
    if (S_ISLNK(st.st_mode)) {
        return make_error(ErrorCode::SymlinkBlocked, "Refusing to delete symbolic link");
    }
    if (S_ISDIR(st.st_mode)) {
        // W8-4 two-phase delete: validate the ENTIRE subtree first (any
        // symlink/special file aborts with nothing unlinked), only then
        // run the unlinking pass.
        UniqueFd sub_fd(::openat(parent_fd->get(), target.c_str(),
                                 O_RDONLY | O_DIRECTORY | O_NOFOLLOW | O_CLOEXEC));
        if (!sub_fd.valid()) {
            return std::unexpected(map_errno(errno, "open dir for delete validation"));
        }
        size_t total_entries = 0;
        auto valid = validate_delete_tree_locked(sub_fd, 0, total_entries);
        if (!valid) return valid;
        sub_fd.reset();
        return remove_dir_recursive_locked(*parent_fd, target, 0);
    }
    // W8-4: refuse special files (FIFO/socket/device) consistently with
    // the read/list paths instead of unlinking them directly.
    if (!S_ISREG(st.st_mode)) {
        return make_error(ErrorCode::SymlinkBlocked, "Refusing to delete special file");
    }
    if (::unlinkat(parent_fd->get(), target.c_str(), 0) != 0) {
        return std::unexpected(map_errno(errno, "unlinkat"));
    }
    return {};
}

}  // namespace aegislan
