// AegisLAN unit tests — no test framework, just a small deterministic harness.
// Build: make test

#include "http_parser.hpp"
#include "safe_types.hpp"
#include "safe_vfs.hpp"

#include <filesystem>
#include <fstream>
#include <iostream>
#include <iterator>
#include <string>
#include <vector>

#include <unistd.h>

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
        ("aegislan-test-" + std::to_string(::getpid()));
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

    // Symlink escape must be refused, not followed.
    std::error_code link_ec;
    std::filesystem::create_symlink("/etc/passwd", root / "escape", link_ec);
    if (!link_ec) {
        auto escape = vfs.open_file_for_read("/escape");
        CHECK(!escape.has_value());
    }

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
    test_helpers();

    if (g_failures == 0) {
        std::cout << "aegislan tests: " << g_checks << " checks passed\n";
        return 0;
    }
    std::cerr << "aegislan tests: " << g_failures << " of " << g_checks << " checks failed\n";
    return 1;
}
