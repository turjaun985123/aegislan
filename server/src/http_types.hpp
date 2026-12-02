#pragma once

#include "safe_types.hpp"

#include <atomic>
#include <chrono>
#include <cstdint>
#include <string>
#include <string_view>
#include <utility>
#include <vector>

namespace aegislan {

// A response may carry either an in-memory body or an open file descriptor.
// File responses are streamed with sendfile(2); HEAD requests never stream.
struct HttpResponse {
    uint16_t status{200};
    std::string content_type{"application/json; charset=utf-8"};
    std::vector<std::pair<std::string, std::string>> headers;
    std::string body;
    UniqueFd file_fd;
    uint64_t file_offset{0};
    uint64_t file_length{0};
    bool is_file{false};
    bool head_only{false};
    bool body_consumed{false};
    bool close{false};
    bool omit_content_length{false};
    bool user_content{false};
    std::string log_detail;

    void set_header(std::string name, std::string value) {
        for (auto& [k, v] : headers) {
            if (k == name) {
                v = std::move(value);
                return;
            }
        }
        headers.emplace_back(std::move(name), std::move(value));
    }

    [[nodiscard]] bool has_header(std::string_view name) const {
        for (const auto& [k, v] : headers) {
            (void)v;
            if (k == name) return true;
        }
        return false;
    }
};

struct ServerStats {
    std::atomic<uint64_t> requests{0};
    std::atomic<uint64_t> bytes_out{0};
    std::atomic<uint64_t> bytes_in{0};
    std::atomic<uint64_t> uploads{0};
    std::atomic<uint64_t> downloads{0};
    std::atomic<uint64_t> errors{0};
    std::atomic<uint64_t> auth_failures{0};
    std::atomic<uint64_t> blocked{0};
    std::chrono::steady_clock::time_point started_at{std::chrono::steady_clock::now()};
};

[[nodiscard]] inline std::string_view http_reason_phrase(uint16_t status) noexcept {
    switch (status) {
        case 200: return "OK";
        case 201: return "Created";
        case 204: return "No Content";
        case 206: return "Partial Content";
        case 304: return "Not Modified";
        case 400: return "Bad Request";
        case 401: return "Unauthorized";
        case 403: return "Forbidden";
        case 404: return "Not Found";
        case 405: return "Method Not Allowed";
        case 408: return "Request Timeout";
        case 409: return "Conflict";
        case 411: return "Length Required";
        case 412: return "Precondition Failed";
        case 413: return "Payload Too Large";
        case 415: return "Unsupported Media Type";
        case 416: return "Range Not Satisfiable";
        case 421: return "Misdirected Request";
        case 422: return "Unprocessable Content";
        case 429: return "Too Many Requests";
        case 431: return "Request Header Fields Too Large";
        case 500: return "Internal Server Error";
        case 501: return "Not Implemented";
        case 503: return "Service Unavailable";
        case 505: return "HTTP Version Not Supported";
        default: return "Unknown";
    }
}

}  // namespace aegislan
