// SafeVfs — platform-independent logic shared by the POSIX backend
// (safe_vfs.cpp) and the Windows backend (safe_vfs_win.cpp): strict percent
// decoding, path/name validation (the traversal rules live here, once),
// the summary walk, and the MIME tables. Anything in this file behaves
// identically on every platform by construction.

#include "safe_vfs.hpp"
#include "safe_vfs_internal.hpp"

#include <string>
#include <vector>

namespace aegislan {

using namespace vfs_detail;

Result<std::string> SafeVfs::percent_decode_strict(std::string_view input) {
    if (input.size() > kMaxPathLength * 3U) {
        return make_error(ErrorCode::BadRequest, "URI path too long");
    }
    std::string out;
    out.reserve(input.size());
    for (size_t i = 0; i < input.size(); ++i) {
        const char ch = input[i];
        if (ch == '%') {
            if (i + 2 >= input.size()) {
                return make_error(ErrorCode::BadRequest, "Truncated percent-encoding in path");
            }
            const int hi = hex_val(input[i + 1]);
            const int lo = hex_val(input[i + 2]);
            if (hi < 0 || lo < 0) {
                return make_error(ErrorCode::BadRequest, "Invalid hex digit in percent-encoding");
            }
            const char decoded = static_cast<char>((hi << 4) | lo);
            if (decoded == '\0') {
                return make_error(ErrorCode::PathTraversal, "Null byte in path blocked");
            }
            if (decoded == '\\') {
                return make_error(ErrorCode::PathTraversal, "Backslash in path blocked");
            }
            out.push_back(decoded);
            i += 2;
        } else {
            if (ch == '\0') {
                return make_error(ErrorCode::PathTraversal, "Null byte in path blocked");
            }
            if (ch == '\\') {
                return make_error(ErrorCode::PathTraversal, "Backslash in path blocked");
            }
            out.push_back(ch);
        }
    }
    return out;
}

Result<std::vector<std::string>> SafeVfs::split_and_validate(std::string_view rel_path,
                                                               bool percent_decode) const {
    std::string decoded;
    if (percent_decode) {
        auto res = percent_decode_strict(rel_path);
        if (!res) return std::unexpected(res.error());
        decoded = std::move(*res);
    } else {
        decoded = std::string(rel_path);
        if (decoded.find('\0') != std::string::npos || decoded.find('\\') != std::string::npos) {
            return make_error(ErrorCode::PathTraversal, "Illegal character in path");
        }
    }

    if (decoded.size() > kMaxPathLength) {
        return make_error(ErrorCode::BadRequest, "Path exceeds maximum length");
    }

    std::vector<std::string> segments;
    size_t start = 0;
    while (start < decoded.size()) {
        const size_t slash = decoded.find('/', start);
        const size_t end = (slash == std::string::npos) ? decoded.size() : slash;
        if (end > start) {
            std::string_view seg(decoded.data() + start, end - start);
            if (seg == "." || seg == "..") {
                return make_error(ErrorCode::PathTraversal, "Dot-segment traversal blocked");
            }
            if (seg.size() > 255U) {
                return make_error(ErrorCode::BadRequest, "Filename segment exceeds 255 bytes");
            }
            for (const char ch : seg) {
                const unsigned char c = static_cast<unsigned char>(ch);
                if (c < 0x20U || c == 0x7FU) {
                    return make_error(ErrorCode::PathTraversal, "Control character in path blocked");
                }
            }
            if (is_internal_temp_name(seg)) {
                return make_error(ErrorCode::Forbidden, "Internal staging file protected");
            }
            if (!allow_hidden_ && seg.front() == '.') {
                return make_error(ErrorCode::HiddenBlocked, "Hidden dot-entry access blocked");
            }
            segments.emplace_back(seg);
            if (segments.size() > kMaxPathDepth) {
                return make_error(ErrorCode::BadRequest, "Directory nesting depth exceeded");
            }
        }
        if (slash == std::string::npos) break;
        start = slash + 1;
    }
    return segments;
}

Result<std::string> SafeVfs::validate_single_name(std::string_view raw_name) const {
    if (raw_name.empty() || raw_name.size() > 255U) {
        return make_error(ErrorCode::BadRequest, "Invalid filename length");
    }
    if (raw_name == "." || raw_name == "..") {
        return make_error(ErrorCode::PathTraversal, "Dot filename blocked");
    }
    for (const char ch : raw_name) {
        const unsigned char c = static_cast<unsigned char>(ch);
        if (c < 0x20U || c == 0x7FU || ch == '/' || ch == '\\') {
            return make_error(ErrorCode::PathTraversal, "Illegal character in filename");
        }
    }
    if (is_internal_temp_name(raw_name)) {
        return make_error(ErrorCode::Forbidden, "Reserved filename prefix");
    }
    if (!allow_hidden_ && raw_name.front() == '.') {
        return make_error(ErrorCode::HiddenBlocked, "Hidden filename blocked");
    }
    return std::string(raw_name);
}

std::string SafeVfs::normalize_clean_rel_path(std::span<const std::string> segments) {
    if (segments.empty()) return "/";
    std::string out;
    for (const auto& s : segments) {
        out.push_back('/');
        out.append(s);
    }
    return out;
}

FolderSummary SafeVfs::compute_summary(size_t max_entries) const {
    FolderSummary sum;
    std::vector<std::string> stack;
    stack.emplace_back("/");
    size_t visited = 0;

    while (!stack.empty()) {
        const std::string cur = std::move(stack.back());
        stack.pop_back();
        auto entries = list_directory(cur);
        if (!entries) continue;
        for (const auto& e : *entries) {
            ++visited;
            if (visited > max_entries) {
                sum.truncated = true;
                return sum;
            }
            if (e.is_dir) {
                ++sum.dirs;
                stack.push_back(e.rel_path);
            } else {
                ++sum.files;
                sum.total_bytes += e.size;
            }
        }
    }
    return sum;
}

std::string SafeVfs::mime_type_for_name(std::string_view filename) {
    const size_t dot = filename.rfind('.');
    if (dot == std::string_view::npos) {
        return "application/octet-stream";
    }
    const std::string ext = to_lower_ascii(filename.substr(dot));
    if (ext == ".html" || ext == ".htm") return "text/html; charset=utf-8";
    if (ext == ".css") return "text/css; charset=utf-8";
    if (ext == ".js" || ext == ".mjs") return "application/javascript; charset=utf-8";
    if (ext == ".json") return "application/json; charset=utf-8";
    if (ext == ".xml") return "application/xml; charset=utf-8";
    if (ext == ".txt" || ext == ".log" || ext == ".ini" || ext == ".conf" || ext == ".cfg" ||
        ext == ".env" || ext == ".csv" || ext == ".yaml" || ext == ".yml" || ext == ".toml" ||
        ext == ".c" || ext == ".cpp" || ext == ".h" || ext == ".hpp" || ext == ".kt" ||
        ext == ".kts" || ext == ".java" || ext == ".py" || ext == ".rs" || ext == ".go" ||
        ext == ".sh" || ext == ".ts" || ext == ".tsx" || ext == ".jsx" || ext == ".sql") {
        return "text/plain; charset=utf-8";
    }
    if (ext == ".md" || ext == ".markdown") return "text/markdown; charset=utf-8";
    if (ext == ".png") return "image/png";
    if (ext == ".jpg" || ext == ".jpeg") return "image/jpeg";
    if (ext == ".gif") return "image/gif";
    if (ext == ".webp") return "image/webp";
    if (ext == ".svg") return "image/svg+xml";
    if (ext == ".ico") return "image/x-icon";
    if (ext == ".bmp") return "image/bmp";
    if (ext == ".mp4" || ext == ".m4v") return "video/mp4";
    if (ext == ".webm") return "video/webm";
    if (ext == ".mkv") return "video/x-matroska";
    if (ext == ".mov") return "video/quicktime";
    if (ext == ".mp3") return "audio/mpeg";
    if (ext == ".wav") return "audio/wav";
    if (ext == ".ogg" || ext == ".opus") return "audio/ogg";
    if (ext == ".flac") return "audio/flac";
    if (ext == ".m4a") return "audio/mp4";
    if (ext == ".pdf") return "application/pdf";
    if (ext == ".zip") return "application/zip";
    if (ext == ".tar") return "application/x-tar";
    if (ext == ".gz" || ext == ".tgz") return "application/gzip";
    if (ext == ".apk") return "application/vnd.android.package-archive";
    return "application/octet-stream";
}

bool SafeVfs::is_previewable_mime(std::string_view mime) {
    return mime.starts_with("image/") ||
           mime.starts_with("video/") ||
           mime.starts_with("audio/") ||
           mime.starts_with("text/") ||
           mime == "application/json; charset=utf-8" ||
           mime == "application/javascript; charset=utf-8" ||
           mime == "application/xml; charset=utf-8" ||
           mime == "application/pdf";
}

}  // namespace aegislan
