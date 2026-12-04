#pragma once

#include "plat_compat.hpp"
#include "safe_types.hpp"

#include <cstdint>
#include <optional>
#include <span>
#include <string>
#include <string_view>
#include <unordered_map>
#include <vector>

namespace aegislan {

inline constexpr size_t kMaxHttpHeaderBytes = 16384;
inline constexpr size_t kMaxHttpHeaders = 48;
inline constexpr size_t kMaxRequestLineBytes = 4096;
inline constexpr size_t kMaxSmallBodyBytes = 65536;

struct HttpRequest {
    std::string method;
    std::string raw_target;
    std::string path;   // Raw path component before '?' (not yet percent-decoded)
    std::string query;  // Raw query component after '?'
    std::string version;
    std::unordered_map<std::string, std::string> headers;  // Lowercased header names
    uint64_t content_length{0};
    bool has_content_length{false};
    bool keep_alive{false};
    mutable bool body_consumed{false};
    std::vector<uint8_t> leftover_body;  // Bytes read past \r\n\r\n belonging to body

    [[nodiscard]] std::optional<std::string_view> header(std::string_view lower_name) const;
    [[nodiscard]] std::string extract_auth_token() const;
};

struct ByteRange {
    uint64_t start{0};
    uint64_t end{0};
};

// Reads and validates HTTP/1.1 request line and headers from client socket.
// Returns std::nullopt on clean EOF before any bytes arrive (keep-alive close).
[[nodiscard]] Result<std::optional<HttpRequest>> read_http_request_head(
    plat::sock_t client_fd,
    int header_timeout_ms = 5000);

// Reads exact Content-Length bytes into out (capped at max_bytes) using leftover_body first.
[[nodiscard]] Result<std::vector<uint8_t>> read_bounded_body(
    plat::sock_t client_fd,
    const HttpRequest& req,
    size_t max_bytes,
    int read_timeout_ms = 10000);

[[nodiscard]] std::unordered_map<std::string, std::string> parse_query_string(std::string_view query);
[[nodiscard]] std::optional<ByteRange> parse_single_byte_range(std::string_view header_val,
                                                               uint64_t file_size);

// Minimal strict JSON flat-object parser for API request payloads.
[[nodiscard]] Result<std::unordered_map<std::string, std::string>> parse_flat_json_object(
    std::string_view body);

// Extracts boundary parameter from Content-Type: multipart/form-data; boundary=...
[[nodiscard]] std::optional<std::string> extract_multipart_boundary(std::string_view content_type);

// Extracts filename="..." from Content-Disposition header inside a multipart part.
[[nodiscard]] std::optional<std::string> extract_disposition_filename(std::string_view disposition);

}  // namespace aegislan
