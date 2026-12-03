// AegisLAN unit tests — no test framework, just a small deterministic harness.
// Build: make test

#include "http_parser.hpp"
#include "safe_types.hpp"
#include "safe_vfs.hpp"

#include <cstdlib>
#include <filesystem>
#include <fstream>
#include <iostream>
#include <iterator>
#include <string>
#include <vector>

#if defined(_WIN32)
#include <process.h>  // _getpid
#include <windows.h>  // CreateSymbolicLinkW (see make_symlink below)
#else
#include <unistd.h>
#endif

namespace {

int g_failures = 0;
int g_checks = 0;

#define CHECK(cond)                                                                  \
    do {                                                                             \
        ++g_checks;                                                                  \
        if (!(cond)) {                                                               \
            std::cerr << "FAIL " << __FILE__ << ':' << __LINE__ << ": " #cond "\n"; \
            ++g_failures;                                                            \
        }                                                                            \
    } while (0)

template <typename T>
void expect_error(const aegislan::Result<T>& result,
                  aegislan::ErrorCode code,
                  const char* what) {
    ++g_checks;
    if (result) {
        std::cerr << "FAIL " << what << ": expected an error, got success\n";
        ++g_failures;
        return;
    }
    if (result.error().code != code) {
        std::cerr << "FAIL " << what << ": expected error code "
                  << static_cast<int>(code) << ", got "
                  << static_cast<int>(result.error().code) << " ("
                  << result.error().message << ")\n";
        ++g_failures;
    }
}

// Creates a symlink. On Windows this calls CreateSymbolicLinkW directly:
// the MinGW libstdc++ std::filesystem::create_symlink is an ENOSYS stub
// ("Function not implemented"), which would silently skip the escape
// cases this suite exists to prove. Returns false + message on failure.
[[nodiscard]] bool make_symlink(const std::filesystem::path& target,
                                const std::filesystem::path& link, bool is_dir,
                                std::string& err) {
#if defined(_WIN32)
    const DWORD flags = (is_dir ? SYMBOLIC_LINK_FLAG_DIRECTORY : 0) |
                        0x2;  // SYMBOLIC_LINK_FLAG_ALLOW_UNPRIVILEGED_CREATE
    if (::CreateSymbolicLinkW(link.wstring().c_str(), target.wstring().c_str(), flags) != 0) {
        return true;
    }
    err = "CreateSymbolicLinkW failed (error " + std::to_string(::GetLastError()) + ")";
    return false;
#else
    std::error_code ec;
    if (is_dir) {
        std::filesystem::create_directory_symlink(target, link, ec);
    } else {
        std::filesystem::create_symlink(target, link, ec);
    }
    if (ec) {
        err = ec.message();
        return false;
    }
    return true;
#endif
}

[[nodiscard]] int test_pid() {
#if defined(_WIN32)
    return ::_getpid();
#else
    return ::getpid();
#endif
}

void write_file(const std::filesystem::path& path, std::string_view content) {
    std::ofstream out(path, std::ios::binary);
    out.write(content.data(), static_cast<std::streamsize>(content.size()));
}

std::string read_file(const std::filesystem::path& path) {
    std::ifstream in(path, std::ios::binary);
    return std::string(std::istreambuf_iterator<char>(in), std::istreambuf_iterator<char>());
}

void test_percent_decode() {
    using aegislan::ErrorCode;
    using aegislan::SafeVfs;

    auto decoded = SafeVfs::percent_decode_strict("/Photos/Aurora%20Light.png");
    CHECK(decoded.has_value());
    CHECK(*decoded == "/Photos/Aurora Light.png");

    expect_error(SafeVfs::percent_decode_strict("/bad%2"), ErrorCode::BadRequest, "truncated escape");
    expect_error(SafeVfs::percent_decode_strict("/bad%zz"), ErrorCode::BadRequest, "invalid hex");
    expect_error(SafeVfs::percent_decode_strict("/bad%00"), ErrorCode::PathTraversal, "null byte");
    expect_error(SafeVfs::percent_decode_strict("/bad%5c"), ErrorCode::PathTraversal, "backslash");
    expect_error(SafeVfs::percent_decode_strict("/bad\\path"), ErrorCode::PathTraversal, "raw backslash");
}

void test_normalize_path() {
    using aegislan::SafeVfs;

    const std::vector<std::string> empty;
    CHECK(SafeVfs::normalize_clean_rel_path(empty) == "/");

    const std::vector<std::string> nested{"Photos", "2026"};
    CHECK(SafeVfs::normalize_clean_rel_path(nested) == "/Photos/2026");
}

void test_ranges() {
    using aegislan::parse_single_byte_range;

    auto full = parse_single_byte_range("bytes=0-4", 10);
    CHECK(full.has_value());
    CHECK(full->start == 0 && full->end == 4);

    auto suffix = parse_single_byte_range("bytes=-3", 10);
    CHECK(suffix.has_value());
    CHECK(suffix->start == 7 && suffix->end == 9);

    auto open_ended = parse_single_byte_range("bytes=5-", 10);
    CHECK(open_ended.has_value());
    CHECK(open_ended->start == 5 && open_ended->end == 9);

    auto clamped = parse_single_byte_range("bytes=8-99", 10);
    CHECK(clamped.has_value());
    CHECK(clamped->start == 8 && clamped->end == 9);

    CHECK(!parse_single_byte_range("bytes=10-", 10).has_value());
    CHECK(!parse_single_byte_range("bytes=4-2", 10).has_value());
    CHECK(!parse_single_byte_range("bytes=0-1,4-5", 10).has_value());
    CHECK(!parse_single_byte_range("items=0-1", 10).has_value());
    CHECK(!parse_single_byte_range("bytes=0-1", 0).has_value());
}

void test_json() {
    using aegislan::ErrorCode;
    using aegislan::parse_flat_json_object;

    auto parsed = parse_flat_json_object(R"({"path":"/Photos","name":"Aurora \"light\".png"})");
    CHECK(parsed.has_value());
    CHECK(parsed->at("path") == "/Photos");
    CHECK(parsed->at("name") == "Aurora \"light\".png");

    auto empty = parse_flat_json_object("{}");
    CHECK(empty.has_value());
    CHECK(empty->empty());

    expect_error(parse_flat_json_object("[]"), ErrorCode::BadRequest, "array json");
    expect_error(parse_flat_json_object(R"({"pin":})"), ErrorCode::BadRequest, "missing value");
    expect_error(parse_flat_json_object(R"({"pin":"12})"), ErrorCode::BadRequest, "unterminated string");
}

void test_mime() {
    using aegislan::SafeVfs;

    CHECK(SafeVfs::mime_type_for_name("photo.PNG") == "image/png");
    CHECK(SafeVfs::mime_type_for_name("brief.pdf") == "application/pdf");
    CHECK(SafeVfs::mime_type_for_name("router.cpp") == "text/plain; charset=utf-8");
    CHECK(SafeVfs::mime_type_for_name("archive.unknownext") == "application/octet-stream");
    CHECK(SafeVfs::is_previewable_mime("text/plain; charset=utf-8"));
    CHECK(SafeVfs::is_previewable_mime("image/png"));
    CHECK(!SafeVfs::is_previewable_mime("application/octet-stream"));
}

void test_vfs() {
    using aegislan::ErrorCode;
    using aegislan::SafeVfs;

    const std::filesystem::path root =
        std::filesystem::temp_directory_path() /
        ("aegislan-test-" + std::to_string(test_pid()));
    std::error_code ec;
    std::filesystem::remove_all(root, ec);
    std::filesystem::create_directories(root / "Photos", ec);
    CHECK(!ec);
    write_file(root / "hello.txt", "hello from aegislan");
    write_file(root / "Photos" / "aurora.png", "not really a png");
    write_file(root / ".hidden", "secret");

    auto vfs_result = SafeVfs::create(root, false);
    CHECK(vfs_result.has_value());
    if (!vfs_result) {
        std::filesystem::remove_all(root, ec);
        return;
    }
    SafeVfs vfs = std::move(*vfs_result);
    CHECK(vfs.root_name() == root.filename().string());

    // Regression: listing the same directory twice must return entries both times.
    auto first = vfs.list_directory("/");
    CHECK(first.has_value());
    auto second = vfs.list_directory("/");
    CHECK(second.has_value());
    if (first && second) {
        CHECK(first->size() == second->size());
        CHECK(first->size() >= 2);
    }

    bool saw_photos = false;
    bool saw_hidden = false;
    if (first) {
        for (const auto& entry : *first) {
            if (entry.name == "Photos" && entry.is_dir) saw_photos = true;
            if (entry.name == ".hidden") saw_hidden = true;
        }
    }
    CHECK(saw_photos);
    CHECK(!saw_hidden);

    auto file = vfs.open_file_for_read("/hello.txt");
    CHECK(file.has_value());
    if (file) {
        CHECK(file->size == 19);
        CHECK(file->mime_type == "text/plain; charset=utf-8");
    }

    expect_error(vfs.open_file_for_read("/../etc/passwd"), ErrorCode::PathTraversal, "parent traversal");
    expect_error(vfs.open_file_for_read("/.."), ErrorCode::PathTraversal, "dot-dot");
    expect_error(vfs.open_file_for_read("/.hidden"), ErrorCode::HiddenBlocked, "hidden file");
    expect_error(vfs.open_file_for_read("/Photos"), ErrorCode::NotRegularFile, "directory as file");

    // Symlink escape must be refused, not followed. The target is a real
    // file OUTSIDE the vault root (portable form of the original
    // /etc/passwd case, and a stronger one: the target exists).
    const std::filesystem::path outside =
        std::filesystem::temp_directory_path() /
        ("aegislan-test-outside-" + std::to_string(test_pid()) + ".txt");
    write_file(outside, "outside the vault");
    std::string link_err;
    const bool link_ok = make_symlink(outside, root / "escape", false, link_err);
    if (link_ok) {
        auto escape = vfs.open_file_for_read("/escape");
        CHECK(!escape.has_value());
        // The link must not appear in listings either.
        auto listing = vfs.list_directory("/");
        CHECK(listing.has_value());
        if (listing) {
            bool saw_escape = false;
            for (const auto& entry : *listing) {
                if (entry.name == "escape") saw_escape = true;
            }
            CHECK(!saw_escape);
        }
        std::filesystem::remove(root / "escape", ec);
    } else {
        // Visible in CI logs: a skipped escape test must never be silent.
        std::cout << "NOTE: symlink creation unavailable (" << link_err
                  << "); escape cases skipped on this platform\n";
    }

#if defined(_WIN32)
    // Directory symlink pointing outside: opening through it and listing
    // it must both be refused (junctions are covered below).
    const std::filesystem::path outside_dir =
        std::filesystem::temp_directory_path() /
        ("aegislan-test-outdir-" + std::to_string(test_pid()));
    std::filesystem::create_directories(outside_dir, ec);
    write_file(outside_dir / "loot.txt", "loot");
    std::string dlink_err;
    const bool dlink_ok = make_symlink(outside_dir, root / "dirlink", true, dlink_err);
    if (dlink_ok) {
        CHECK(!vfs.open_file_for_read("/dirlink/loot.txt").has_value());
        CHECK(!vfs.list_directory("/dirlink").has_value());
        auto listing = vfs.list_directory("/");
        CHECK(listing.has_value());
        if (listing) {
            bool saw_link = false;
            for (const auto& entry : *listing) {
                if (entry.name == "dirlink") saw_link = true;
            }
            CHECK(!saw_link);
        }
        std::filesystem::remove(root / "dirlink", ec);
    } else {
        std::cout << "NOTE: directory symlink creation unavailable (" << dlink_err
                  << "); dirlink cases skipped\n";
    }

    // Junction (mklink /J needs no privilege): same expectations.
    {
        const std::string cmd = "cmd /c mklink /J \"" + (root / "junction").string() +
                                "\" \"" + outside_dir.string() + "\" >nul 2>&1";
        if (std::system(cmd.c_str()) == 0 && std::filesystem::exists(root / "junction")) {
            CHECK(!vfs.open_file_for_read("/junction/loot.txt").has_value());
            CHECK(!vfs.list_directory("/junction").has_value());
            std::filesystem::remove(root / "junction", ec);
        } else {
            std::cout << "NOTE: junction creation via mklink unavailable; junction cases skipped\n";
        }
    }
    std::filesystem::remove_all(outside_dir, ec);
#endif
    std::filesystem::remove(outside, ec);

    // Atomic upload: invisible until commit, then readable.
    auto upload = vfs.begin_atomic_upload("/", "upload.txt");
    CHECK(upload.has_value());
    if (upload) {
        const std::string payload = "atomic payload";
        const auto* bytes = reinterpret_cast<const uint8_t*>(payload.data());
        auto wrote = upload->write_chunk(std::span<const uint8_t>(bytes, payload.size()));
        CHECK(wrote.has_value());
        CHECK(!std::filesystem::exists(root / "upload.txt"));
        auto committed = upload->commit();
        CHECK(committed.has_value());
        CHECK(read_file(root / "upload.txt") == payload);
    }

    auto renamed = vfs.rename_entry("/upload.txt", "renamed.txt");
    CHECK(renamed.has_value());
    CHECK(std::filesystem::exists(root / "renamed.txt"));

    auto made_dir = vfs.create_directory("/", "New Folder");
    CHECK(made_dir.has_value());
    CHECK(std::filesystem::is_directory(root / "New Folder"));

    expect_error(vfs.create_directory("/", "../escape"), ErrorCode::PathTraversal, "mkdir traversal");
    expect_error(vfs.begin_atomic_upload("/", "../evil"), ErrorCode::PathTraversal, "upload traversal");
    expect_error(vfs.begin_atomic_upload("/", ".hidden"), ErrorCode::HiddenBlocked, "upload hidden");

    auto removed = vfs.delete_entry("/renamed.txt");
    CHECK(removed.has_value());
    CHECK(!std::filesystem::exists(root / "renamed.txt"));

    auto removed_dir = vfs.delete_entry("/New Folder");
    CHECK(removed_dir.has_value());
    CHECK(!std::filesystem::exists(root / "New Folder"));

    auto summary = vfs.compute_summary();
    CHECK(summary.files >= 2);
    CHECK(summary.dirs >= 1);
    CHECK(summary.total_bytes >= 19);

    std::filesystem::remove_all(root, ec);
}

// W8 Seat C + v2.2.2: staging sweep via SafeVfs::sweep_staging(). A
// leftover staging file (kTmpPrefix ".aegislan_tmp_" in safe_vfs.cpp)
// planted in a subdirectory must be removed by the sweep, while normal
// files remain. Since v2.2.2 the sweep no longer runs inside create()
// (it walks the whole vault and blocked startup on large vaults), and it
// only removes staging files untouched for over a minute, so a live
// upload's staging file is never swept from under it.
void test_staging_sweep() {
    using aegislan::SafeVfs;

    const std::filesystem::path root =
        std::filesystem::temp_directory_path() /
        ("aegislan-test-sweep-" + std::to_string(test_pid()));
    std::error_code ec;
    std::filesystem::remove_all(root, ec);
    std::filesystem::create_directories(root / "Sub", ec);
    CHECK(!ec);
    write_file(root / "Sub" / ".aegislan_tmp_deadbeef", "partial upload");
    write_file(root / "Sub" / ".aegislan_tmp_fresh", "upload in flight");
    write_file(root / "Sub" / "keep.txt", "keep me");
    write_file(root / "top.txt", "top level");

    auto vfs_result = SafeVfs::create(root, false);
    CHECK(vfs_result.has_value());
    // create() alone must not sweep any more (startup stays fast).
    CHECK(std::filesystem::exists(root / "Sub" / ".aegislan_tmp_deadbeef"));
    if (vfs_result) {
        // Age the orphaned file past the staleness horizon, then sweep.
        const auto old_time = std::filesystem::file_time_type::clock::now() -
                              std::chrono::minutes(5);
        std::filesystem::last_write_time(root / "Sub" / ".aegislan_tmp_deadbeef",
                                         old_time, ec);
        CHECK(!ec);
        CHECK(vfs_result->sweep_staging() == 1);
        CHECK(vfs_result->swept_staging_files() == 1);
    }
    CHECK(!std::filesystem::exists(root / "Sub" / ".aegislan_tmp_deadbeef"));
    // The fresh staging file (a live upload, in sweep terms) survives.
    CHECK(std::filesystem::exists(root / "Sub" / ".aegislan_tmp_fresh"));
    CHECK(std::filesystem::exists(root / "Sub" / "keep.txt"));
    CHECK(read_file(root / "Sub" / "keep.txt") == "keep me");
    CHECK(std::filesystem::exists(root / "top.txt"));
    if (vfs_result) {
        auto listing = vfs_result->list_directory("/Sub");
        CHECK(listing.has_value());
        if (listing) {
            bool saw_keep = false;
            bool saw_staging = false;
            for (const auto& entry : *listing) {
                if (entry.name == "keep.txt") saw_keep = true;
                if (entry.name.starts_with(".aegislan_tmp_")) saw_staging = true;
            }
            CHECK(saw_keep);
            CHECK(!saw_staging);
        }
    }

    std::filesystem::remove_all(root, ec);
}

// W8 Seat C: rename must be NOREPLACE — renaming onto an existing file is
// an error and neither file changes.
void test_rename_noreplace() {
    using aegislan::ErrorCode;
    using aegislan::SafeVfs;

    const std::filesystem::path root =
        std::filesystem::temp_directory_path() /
        ("aegislan-test-rename-" + std::to_string(test_pid()));
    std::error_code ec;
    std::filesystem::remove_all(root, ec);
    std::filesystem::create_directories(root, ec);
    write_file(root / "a.txt", "alpha");
    write_file(root / "b.txt", "beta");

    auto vfs_result = SafeVfs::create(root, false);
    CHECK(vfs_result.has_value());
    if (!vfs_result) {
        std::filesystem::remove_all(root, ec);
        return;
    }
    SafeVfs vfs = std::move(*vfs_result);

    expect_error(vfs.rename_entry("/a.txt", "b.txt"), ErrorCode::AlreadyExists,
                 "rename onto existing file");
    CHECK(std::filesystem::exists(root / "a.txt"));
    CHECK(std::filesystem::exists(root / "b.txt"));
    CHECK(read_file(root / "a.txt") == "alpha");
    CHECK(read_file(root / "b.txt") == "beta");

    std::filesystem::remove_all(root, ec);
}

// W8 Seat C: an atomic upload with allow_overwrite=false (the third
// parameter Seat A adds to begin_atomic_upload) onto an existing file must
// fail — at begin or at commit — and leave the original content intact.
void test_atomic_upload_no_overwrite() {
    using aegislan::SafeVfs;

    const std::filesystem::path root =
        std::filesystem::temp_directory_path() /
        ("aegislan-test-noreplace-" + std::to_string(test_pid()));
    std::error_code ec;
    std::filesystem::remove_all(root, ec);
    std::filesystem::create_directories(root, ec);
    write_file(root / "hello.txt", "original content");

    auto vfs_result = SafeVfs::create(root, false);
    CHECK(vfs_result.has_value());
    if (!vfs_result) {
        std::filesystem::remove_all(root, ec);
        return;
    }
    SafeVfs vfs = std::move(*vfs_result);

    auto upload = vfs.begin_atomic_upload("/", "hello.txt", false);
    if (!upload) {
        // Rejected up front by begin_atomic_upload: also a valid failure.
        CHECK(!upload.has_value());
    } else {
        const std::string payload = "replacement content";
        const auto* bytes = reinterpret_cast<const uint8_t*>(payload.data());
        auto wrote = upload->write_chunk(std::span<const uint8_t>(bytes, payload.size()));
        CHECK(wrote.has_value());
        auto committed = upload->commit();
        CHECK(!committed.has_value());
    }
    CHECK(read_file(root / "hello.txt") == "original content");

    std::filesystem::remove_all(root, ec);
}

// W8 Seat C: list cap. Seat A's landed list_directory() exposes a limit
// parameter (default SafeVfs::kMaxListEntries), so this asserts both that
// a normal directory is listed completely and that a small explicit limit
// caps the result at exactly the limit.
void test_list_complete() {
    using aegislan::SafeVfs;

    const std::filesystem::path root =
        std::filesystem::temp_directory_path() /
        ("aegislan-test-list-" + std::to_string(test_pid()));
    std::error_code ec;
    std::filesystem::remove_all(root, ec);
    std::filesystem::create_directories(root / "Many", ec);
    for (int i = 0; i < 50; ++i) {
        write_file(root / "Many" / ("f" + std::to_string(i) + ".txt"), "x");
    }

    auto vfs_result = SafeVfs::create(root, false);
    CHECK(vfs_result.has_value());
    if (!vfs_result) {
        std::filesystem::remove_all(root, ec);
        return;
    }
    SafeVfs vfs = std::move(*vfs_result);

    auto listing = vfs.list_directory("/Many");
    CHECK(listing.has_value());
    if (listing) {
        CHECK(listing->size() == 50);
    }

    auto capped = vfs.list_directory("/Many", 10);
    CHECK(capped.has_value());
    if (capped) {
        CHECK(capped->size() == 10);
    }

    std::filesystem::remove_all(root, ec);
}

void test_helpers() {
    using aegislan::ct_equal;
    using aegislan::json_escape;
    using aegislan::sanitize_log_text;

    CHECK(ct_equal("abc", "abc"));
    CHECK(!ct_equal("abc", "abd"));
    CHECK(!ct_equal("abc", "abcd"));

    CHECK(json_escape("a\"b\\c\n") == "a\\\"b\\\\c\\n");
    CHECK(sanitize_log_text("ok\x1b[31mred") == "ok?[31mred");
}

}  // namespace

int main() {
    test_percent_decode();
    test_normalize_path();
    test_ranges();
    test_json();
    test_mime();
    test_vfs();
    test_staging_sweep();
    test_rename_noreplace();
    test_atomic_upload_no_overwrite();
    test_list_complete();
    test_helpers();

    if (g_failures == 0) {
        std::cout << "aegislan tests: " << g_checks << " checks passed\n";
        return 0;
    }
    std::cerr << "aegislan tests: " << g_failures << " of " << g_checks << " checks failed\n";
    return 1;
}
