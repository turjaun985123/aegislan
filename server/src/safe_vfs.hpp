#pragma once

#include "safe_types.hpp"

#include <cstdint>
#include <filesystem>
#include <string>
#include <string_view>
#include <vector>

namespace aegislan {

struct FileEntry {
    std::string name;
    std::string rel_path;
    bool is_dir{false};
    uint64_t size{0};
    int64_t modified_ms{0};
    std::string mime_type;
    bool previewable{false};
};

struct OpenedFile {
    UniqueFd fd;
    uint64_t size{0};
    int64_t modified_ms{0};
    std::string name;
    std::string mime_type;
};

struct FolderSummary {
    uint64_t files{0};
    uint64_t dirs{0};
    uint64_t total_bytes{0};
    bool truncated{false};
};

class SafeVfs {
public:
    // Hard cap on entries collected by a single list_directory() call.
    // Deliberately one more than the router's display limit (10000) so the
    // router can still tell a capped listing apart from a complete one and
    // set its `truncated` flag honestly.
    static constexpr size_t kMaxListEntries = 10001;

    class AtomicUpload {
    public:
        AtomicUpload() = default;
        AtomicUpload(UniqueFd parent_fd, UniqueFd tmp_fd, std::string tmp_name, std::string target_name,
                     bool allow_overwrite = false);
        ~AtomicUpload();

        AtomicUpload(const AtomicUpload&) = delete;
        AtomicUpload& operator=(const AtomicUpload&) = delete;
        AtomicUpload(AtomicUpload&& other) noexcept;
        AtomicUpload& operator=(AtomicUpload&& other) noexcept;

        [[nodiscard]] Result<void> write_chunk(std::span<const uint8_t> data);
        [[nodiscard]] Result<void> commit();
        void abort() noexcept;

        [[nodiscard]] uint64_t bytes_written() const noexcept { return bytes_written_; }
        [[nodiscard]] const std::string& target_name() const noexcept { return target_name_; }

    private:
        UniqueFd parent_fd_;
        UniqueFd tmp_fd_;
        std::string tmp_name_;
        std::string target_name_;
        uint64_t bytes_written_{0};
        bool committed_{false};
        bool allow_overwrite_{false};
    };

    [[nodiscard]] static Result<SafeVfs> create(const std::filesystem::path& root_dir,
                                                bool allow_hidden);

    SafeVfs(const SafeVfs&) = delete;
    SafeVfs& operator=(const SafeVfs&) = delete;
    SafeVfs(SafeVfs&&) noexcept = default;
    SafeVfs& operator=(SafeVfs&&) noexcept = default;

    [[nodiscard]] const std::string& root_path() const noexcept { return root_path_; }
    [[nodiscard]] const std::string& root_name() const noexcept { return root_name_; }

    // Collects at most `limit` entries (default kMaxListEntries); callers
    // detect truncation as entries.size() >= limit when the directory may
    // hold more. compute_summary()/search inherit the bound via this path.
    [[nodiscard]] Result<std::vector<FileEntry>> list_directory(std::string_view rel_path,
                                                                size_t limit = kMaxListEntries) const;
    [[nodiscard]] Result<OpenedFile> open_file_for_read(std::string_view rel_path) const;
    // allow_overwrite=false (default): committing over an existing regular
    // file fails with ErrorCode::AlreadyExists. Symlink/directory targets
    // are refused regardless of allow_overwrite.
    [[nodiscard]] Result<AtomicUpload> begin_atomic_upload(std::string_view dir_rel_path,
                                                           std::string_view raw_filename,
                                                           bool allow_overwrite = false) const;

    // Number of orphaned staging files removed by the last sweep (W8-1).
    [[nodiscard]] size_t swept_staging_files() const noexcept { return swept_staging_count_; }

    // W8-1 orphan cleanup, deliberately NOT run by create(): the sweep walks
    // every directory in the vault, and on a large vault hosted on slow
    // storage that walk delayed server startup by seconds-to-minutes
    // (v2.2.2 field report: 18.5k files made the server "take very long" to
    // start on both a PC and Termux). main() runs this on a background
    // thread once the listener is up. Only staging files untouched for over
    // a minute are removed, so the sweep can never delete the staging file
    // of an upload that is live right now.
    size_t sweep_staging();
    [[nodiscard]] Result<void> create_directory(std::string_view parent_rel_path,
                                                std::string_view folder_name) const;
    [[nodiscard]] Result<void> rename_entry(std::string_view rel_path,
                                            std::string_view new_name) const;
    [[nodiscard]] Result<void> delete_entry(std::string_view rel_path) const;

    [[nodiscard]] FolderSummary compute_summary(size_t max_entries = 10000) const;

    [[nodiscard]] static Result<std::string> percent_decode_strict(std::string_view input);
    [[nodiscard]] static std::string mime_type_for_name(std::string_view filename);
    [[nodiscard]] static bool is_previewable_mime(std::string_view mime);
    [[nodiscard]] static std::string normalize_clean_rel_path(std::span<const std::string> segments);

private:
    SafeVfs(UniqueFd root_fd, std::string root_path, std::string root_name, bool allow_hidden);

    [[nodiscard]] Result<std::vector<std::string>> split_and_validate(std::string_view rel_path,
                                                                      bool percent_decode) const;
    [[nodiscard]] Result<std::string> validate_single_name(std::string_view raw_name) const;
    [[nodiscard]] Result<UniqueFd> open_dir_chain(std::span<const std::string> segments) const;
    // The recursive helpers take the directory handle itself (a POSIX fd
    // wrapped in UniqueFd, a Win32 HANDLE wrapped in UniqueFd) so the same
    // header serves both backends: safe_vfs.cpp (POSIX dirfd/openat) and
    // safe_vfs_win.cpp (handle-relative NtCreateFile).
    [[nodiscard]] Result<void> remove_dir_recursive_locked(const UniqueFd& parent_fd,
                                                           const std::string& name,
                                                           int depth) const;
    // W8-4 phase 1: validate a whole subtree without unlinking anything.
    [[nodiscard]] Result<void> validate_delete_tree_locked(const UniqueFd& dir_fd,
                                                           int depth,
                                                           size_t& total_entries) const;
    // W8-1: delete orphaned staging files under dir_fd, recursively.
    // `stale_before` is a backend-local timestamp (POSIX: mtime in seconds,
    // Windows: mtime in epoch milliseconds); only staging files at or before
    // it are unlinked.
    void sweep_staging_locked(const UniqueFd& dir_fd, int depth, size_t& swept,
                              int64_t stale_before) const;

    UniqueFd root_fd_;
    size_t swept_staging_count_{0};
    std::string root_path_;
    std::string root_name_;
    bool allow_hidden_{false};
};

}  // namespace aegislan
