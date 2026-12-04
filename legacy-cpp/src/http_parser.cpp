#include "http_parser.hpp"

#include "net_utils.hpp"
#include "safe_vfs.hpp"

#include <algorithm>
#include <array>
#include <cctype>
#include <chrono>
#include <limits>

namespace aegislan {

namespace {

[[nodiscard]] std::string_view trim_ascii(std::string_view s) noexcept {
    while (!s.empty() && (s.front() == ' ' || s.front() == '\t' || s.front() == '\r' || s.front() == '\n')) {
        s.remove_prefix(1);
    }
    while (!s.empty() && (s.back() == ' ' || s.back() == '\t' || s.back() == '\r' || s.back() == '\n')) {
        s.remove_suffix(1);
    }
    return s;
}

[[nodiscard]] Result<uint64_t> parse_u64_strict(std::string_view s) {
    if (s.empty()) {
        return make_error(ErrorCode::BadRequest, "Empty integer header");
    }
    uint64_t val = 0;
    for (const char ch : s) {
        if (ch < '0' || ch > '9') {
            return make_error(ErrorCode::BadRequest, "Invalid integer character");
        }
        const uint64_t d = static_cast<uint64_t>(ch - '0');
        if (val > (std::numeric_limits<uint64_t>::max() - d) / 10ULL) {
            return make_error(ErrorCode::BadRequest, "Integer overflow");
        }
        val = val * 10ULL + d;
    }
    return val;
}

}  // namespace

std::optional<std::string_view> HttpRequest::header(std::string_view lower_name) const {
    auto it = headers.find(std::string(lower_name));
    if (it == headers.end()) return std::nullopt;
    return std::string_view(it->second);
}

std::string HttpRequest::extract_auth_token() const {
    if (auto auth = header("authorization")) {
        constexpr std::string_view kBearer = "Bearer ";
        if (auth->size() > kBearer.size() &&
            to_lower_ascii(auth->substr(0, kBearer.size())) == "bearer ") {
            return std::string(trim_ascii(auth->substr(kBearer.size())));
        }
    }
    if (auto cookie = header("cookie")) {
        size_t pos = 0;
        while (pos < cookie->size()) {
            const size_t semi = cookie->find(';', pos);
            const size_t end = (semi == std::string_view::npos) ? cookie->size() : semi;
            const std::string_view item = trim_ascii(cookie->substr(pos, end - pos));
            constexpr std::string_view kKey = "aegislan_token=";
            if (item.starts_with(kKey)) {
                return std::string(item.substr(kKey.size()));
            }
            if (semi == std::string_view::npos) break;
            pos = semi + 1;
        }
    }
    return {};
}

Result<std::optional<HttpRequest>> read_http_request_head(plat::sock_t client_fd, int header_timeout_ms) {
    std::vector<uint8_t> buf;
    buf.reserve(4096);

    const auto deadline =
        std::chrono::steady_clock::now() + std::chrono::milliseconds(header_timeout_ms);
    size_t header_end_pos = std::string::npos;

    while (true) {
        const auto now = std::chrono::steady_clock::now();
        if (now >= deadline) {
            if (buf.empty()) {
                return std::optional<HttpRequest>{std::nullopt};
            }
            return make_error(ErrorCode::Timeout, "HTTP header deadline exceeded");
        }
        const int rem_ms = static_cast<int>(
            std::max<int64_t>(1, std::chrono::duration_cast<std::chrono::milliseconds>(deadline - now).count()));

        std::array<uint8_t, 4096> chunk{};
        auto n_res = recv_some_timeout(client_fd, chunk, rem_ms);
        if (!n_res) {
            if (n_res.error().code == ErrorCode::Timeout && buf.empty()) {
                return std::optional<HttpRequest>{std::nullopt};
            }
            return std::unexpected(n_res.error());
        }
        if (*n_res == 0) {
            if (buf.empty()) {
                return std::optional<HttpRequest>{std::nullopt};
            }
            return make_error(ErrorCode::BadRequest, "Unexpected EOF while reading headers");
        }

        const size_t prev_size = buf.size();
        buf.insert(buf.end(), chunk.begin(), chunk.begin() + static_cast<std::ptrdiff_t>(*n_res));

        const size_t search_from = (prev_size >= 3) ? (prev_size - 3) : 0;
        const std::string_view view(reinterpret_cast<const char*>(buf.data()), buf.size());
        const size_t found = view.find("\r\n\r\n", search_from);
        if (found != std::string_view::npos) {
            if (found > kMaxHttpHeaderBytes) {
                return make_error(ErrorCode::BadRequest, "HTTP headers exceed size limit");
            }
            header_end_pos = found;
            break;
        }
        if (buf.size() > kMaxHttpHeaderBytes) {
            return make_error(ErrorCode::BadRequest, "HTTP headers exceed size limit");
        }
    }

    const std::string_view head_view(reinterpret_cast<const char*>(buf.data()), header_end_pos);
    const size_t first_crlf = head_view.find("\r\n");
    const std::string_view req_line =
        (first_crlf == std::string_view::npos) ? head_view : head_view.substr(0, first_crlf);
    if (req_line.empty() || req_line.size() > kMaxRequestLineBytes) {
        return make_error(ErrorCode::BadRequest, "Invalid request line length");
    }

    const size_t sp1 = req_line.find(' ');
    const size_t sp2 = (sp1 == std::string_view::npos) ? std::string_view::npos : req_line.find(' ', sp1 + 1);
    if (sp1 == std::string_view::npos || sp2 == std::string_view::npos ||
        req_line.find(' ', sp2 + 1) != std::string_view::npos) {
        return make_error(ErrorCode::BadRequest, "Malformed HTTP request line");
    }

    HttpRequest req;
    req.method = std::string(req_line.substr(0, sp1));
    req.raw_target = std::string(req_line.substr(sp1 + 1, sp2 - sp1 - 1));
    req.version = std::string(req_line.substr(sp2 + 1));

    if (req.version != "HTTP/1.1" && req.version != "HTTP/1.0") {
        return make_error(ErrorCode::BadRequest, "Unsupported HTTP version");
    }
    if (req.raw_target.empty() || req.raw_target.front() != '/') {
        return make_error(ErrorCode::BadRequest, "Request target must start with '/'");
    }

    const size_t qm = req.raw_target.find('?');
    if (qm == std::string::npos) {
        req.path = req.raw_target;
    } else {
        req.path = req.raw_target.substr(0, qm);
        req.query = req.raw_target.substr(qm + 1);
    }

    // Parse headers
    if (first_crlf != std::string_view::npos) {
        size_t pos = first_crlf + 2;
        size_t count = 0;
        while (pos < head_view.size()) {
            const size_t next = head_view.find("\r\n", pos);
            const size_t end = (next == std::string_view::npos) ? head_view.size() : next;
            const std::string_view line = head_view.substr(pos, end - pos);
            if (!line.empty()) {
                if (++count > kMaxHttpHeaders) {
                    return make_error(ErrorCode::BadRequest, "Too many HTTP headers");
                }
                const size_t colon = line.find(':');
                if (colon == std::string_view::npos || colon == 0) {
                    return make_error(ErrorCode::BadRequest, "Malformed HTTP header line");
                }
                const std::string key = to_lower_ascii(line.substr(0, colon));
                const std::string val = std::string(trim_ascii(line.substr(colon + 1)));

                // Prevent HTTP Request Smuggling via conflicting Content-Length headers
                if (key == "content-length") {
                    auto cl = parse_u64_strict(val);
                    if (!cl) return std::unexpected(cl.error());
                    if (req.has_content_length && req.content_length != *cl) {
                        return make_error(ErrorCode::BadRequest, "Conflicting Content-Length headers");
                    }
                    req.has_content_length = true;
                    req.content_length = *cl;
                }
                if (key == "transfer-encoding") {
                    return make_error(ErrorCode::BadRequest, "Transfer-Encoding not supported");
                }
                auto [it, inserted] = req.headers.emplace(key, val);
                if (!inserted && key != "content-length") {
                    it->second.append(", ").append(val);
                }
            }
            if (next == std::string_view::npos) break;
            pos = next + 2;
        }
    }

    req.keep_alive = (req.version == "HTTP/1.1");
    if (auto conn = req.header("connection")) {
        const std::string lower_conn = to_lower_ascii(*conn);
        if (lower_conn.find("close") != std::string::npos) {
            req.keep_alive = false;
        } else if (lower_conn.find("keep-alive") != std::string::npos) {
            req.keep_alive = true;
        }
    }

    const size_t body_start = header_end_pos + 4;
    if (body_start < buf.size()) {
        req.leftover_body.assign(
            buf.begin() + static_cast<std::ptrdiff_t>(body_start), buf.end());
    }

    return std::optional<HttpRequest>{std::move(req)};
}

Result<std::vector<uint8_t>> read_bounded_body(plat::sock_t client_fd,
                                               const HttpRequest& req,
                                               size_t max_bytes,
                                               int read_timeout_ms) {
    if (!req.has_content_length || req.content_length == 0) {
        req.body_consumed = true;
        return std::vector<uint8_t>{};
    }
    if (req.content_length > max_bytes) {
        return make_error(ErrorCode::PayloadTooLarge, "Request body exceeds maximum allowed size");
    }

    const size_t total = static_cast<size_t>(req.content_length);
    std::vector<uint8_t> out;
    out.reserve(total);

    const size_t from_leftover = std::min(total, req.leftover_body.size());
    out.insert(out.end(), req.leftover_body.begin(),
               req.leftover_body.begin() + static_cast<std::ptrdiff_t>(from_leftover));

    const auto deadline =
        std::chrono::steady_clock::now() + std::chrono::milliseconds(read_timeout_ms);

    while (out.size() < total) {
        const auto now = std::chrono::steady_clock::now();
        if (now >= deadline) {
            return make_error(ErrorCode::Timeout, "Request body read timed out");
        }
        const int rem_ms = static_cast<int>(
            std::max<int64_t>(1, std::chrono::duration_cast<std::chrono::milliseconds>(deadline - now).count()));

        std::array<uint8_t, 8192> chunk{};
        const size_t want = std::min(chunk.size(), total - out.size());
        auto n = recv_some_timeout(client_fd, std::span<uint8_t>(chunk.data(), want), rem_ms);
        if (!n) return std::unexpected(n.error());
        if (*n == 0) {
            return make_error(ErrorCode::BadRequest, "Client closed connection mid-body");
        }
        out.insert(out.end(), chunk.begin(), chunk.begin() + static_cast<std::ptrdiff_t>(*n));
    }
    req.body_consumed = true;
    return out;
}

std::unordered_map<std::string, std::string> parse_query_string(std::string_view query) {
    std::unordered_map<std::string, std::string> params;
    size_t pos = 0;
    while (pos < query.size()) {
        const size_t amp = query.find('&', pos);
        const size_t end = (amp == std::string_view::npos) ? query.size() : amp;
        const std::string_view pair = query.substr(pos, end - pos);
        if (!pair.empty()) {
            const size_t eq = pair.find('=');
            const std::string_view raw_k = (eq == std::string_view::npos) ? pair : pair.substr(0, eq);
            const std::string_view raw_v = (eq == std::string_view::npos) ? std::string_view{} : pair.substr(eq + 1);

            auto decode_plus = [](std::string_view sv) -> std::string {
                std::string tmp(sv);
                for (char& c : tmp) {
                    if (c == '+') c = ' ';
                }
                auto dec = SafeVfs::percent_decode_strict(tmp);
                return dec ? *dec : std::string{};
            };
            std::string k = decode_plus(raw_k);
            if (!k.empty()) {
                params[std::move(k)] = decode_plus(raw_v);
            }
        }
        if (amp == std::string_view::npos) break;
        pos = amp + 1;
    }
    return params;
}

std::optional<ByteRange> parse_single_byte_range(std::string_view header_val, uint64_t file_size) {
    if (file_size == 0) return std::nullopt;
    const std::string lower = to_lower_ascii(trim_ascii(header_val));
    if (!lower.starts_with("bytes=")) return std::nullopt;
    std::string_view spec(lower.data() + 6, lower.size() - 6);
    if (spec.find(',') != std::string_view::npos) {
        // Multi-range not needed; fallback cleanly
        return std::nullopt;
    }
    const size_t dash = spec.find('-');
    if (dash == std::string_view::npos) return std::nullopt;
    const std::string_view s_part = trim_ascii(spec.substr(0, dash));
    const std::string_view e_part = trim_ascii(spec.substr(dash + 1));

    if (s_part.empty() && e_part.empty()) return std::nullopt;
    if (s_part.empty()) {
        auto suffix = parse_u64_strict(e_part);
        if (!suffix || *suffix == 0) return std::nullopt;
        const uint64_t count = std::min(*suffix, file_size);
        return ByteRange{file_size - count, file_size - 1};
    }

    auto start = parse_u64_strict(s_part);
    if (!start || *start >= file_size) return std::nullopt;
    if (e_part.empty()) {
        return ByteRange{*start, file_size - 1};
    }
    auto end = parse_u64_strict(e_part);
    if (!end || *end < *start) return std::nullopt;
    return ByteRange{*start, std::min(*end, file_size - 1)};
}

Result<std::unordered_map<std::string, std::string>> parse_flat_json_object(std::string_view body) {
    size_t i = 0;
    auto skip_ws = [&]() {
        while (i < body.size() &&
               (body[i] == ' ' || body[i] == '\t' || body[i] == '\n' || body[i] == '\r')) {
            ++i;
        }
    };
    auto parse_string = [&]() -> Result<std::string> {
        if (i >= body.size() || body[i] != '"') {
            return make_error(ErrorCode::BadRequest, "Expected JSON string");
        }
        ++i;
        std::string out;
        while (i < body.size()) {
            const char ch = body[i++];
            if (ch == '"') return out;
            if (ch == '\\') {
                if (i >= body.size()) return make_error(ErrorCode::BadRequest, "Truncated JSON escape");
                const char esc = body[i++];
                switch (esc) {
                    case '"': out.push_back('"'); break;
                    case '\\': out.push_back('\\'); break;
                    case '/': out.push_back('/'); break;
                    case 'b': out.push_back('\b'); break;
                    case 'f': out.push_back('\f'); break;
                    case 'n': out.push_back('\n'); break;
                    case 'r': out.push_back('\r'); break;
                    case 't': out.push_back('\t'); break;
                    default:
                        return make_error(ErrorCode::BadRequest, "Unsupported JSON escape");
                }
            } else if (static_cast<unsigned char>(ch) < 0x20U) {
                return make_error(ErrorCode::BadRequest, "Control char in JSON string");
            } else {
                out.push_back(ch);
            }
        }
        return make_error(ErrorCode::BadRequest, "Unterminated JSON string");
    };

    std::unordered_map<std::string, std::string> result;
    skip_ws();
    if (i >= body.size() || body[i] != '{') {
        return make_error(ErrorCode::BadRequest, "Expected JSON object");
    }
    ++i;
    skip_ws();
    if (i < body.size() && body[i] == '}') {
        return result;
    }

    while (i < body.size()) {
        skip_ws();
        auto key = parse_string();
        if (!key) return std::unexpected(key.error());
        skip_ws();
        if (i >= body.size() || body[i] != ':') {
            return make_error(ErrorCode::BadRequest, "Expected ':' in JSON object");
        }
        ++i;
        skip_ws();
        if (i < body.size() && body[i] == '"') {
            auto val = parse_string();
            if (!val) return std::unexpected(val.error());
            result[std::move(*key)] = std::move(*val);
        } else {
            // Read primitive token (number/bool/null) safely
            const size_t start = i;
            while (i < body.size() && body[i] != ',' && body[i] != '}' &&
                   body[i] != ' ' && body[i] != '\t' && body[i] != '\r' && body[i] != '\n') {
                ++i;
            }
            if (i == start) {
                return make_error(ErrorCode::BadRequest, "Empty JSON value");
            }
            result[std::move(*key)] = std::string(body.substr(start, i - start));
        }
        skip_ws();
        if (i < body.size() && body[i] == ',') {
            ++i;
            continue;
        }
        if (i < body.size() && body[i] == '}') {
            return result;
        }
        return make_error(ErrorCode::BadRequest, "Malformed JSON separator");
    }
    return make_error(ErrorCode::BadRequest, "Unterminated JSON object");
}

std::optional<std::string> extract_multipart_boundary(std::string_view content_type) {
    const std::string lower = to_lower_ascii(content_type);
    if (lower.find("multipart/form-data") == std::string::npos) {
        return std::nullopt;
    }
    const size_t bpos = lower.find("boundary=");
    if (bpos == std::string::npos) return std::nullopt;

    std::string_view raw = content_type.substr(bpos + 9);
    raw = trim_ascii(raw);
    if (!raw.empty() && raw.front() == '"') {
        raw.remove_prefix(1);
        const size_t q = raw.find('"');
        if (q == std::string_view::npos) return std::nullopt;
        raw = raw.substr(0, q);
    } else {
        const size_t semi = raw.find(';');
        if (semi != std::string_view::npos) {
            raw = trim_ascii(raw.substr(0, semi));
        }
    }
    if (raw.empty() || raw.size() > 128) return std::nullopt;
    return std::string(raw);
}

std::optional<std::string> extract_disposition_filename(std::string_view disposition) {
    const std::string lower = to_lower_ascii(disposition);
    const size_t pos = lower.find("filename=\"");
    if (pos != std::string::npos) {
        const size_t start = pos + 10;
        const size_t end = disposition.find('"', start);
        if (end != std::string_view::npos) {
            return std::string(disposition.substr(start, end - start));
        }
    }
    const size_t pos2 = lower.find("filename=");
    if (pos2 != std::string::npos) {
        std::string_view rest = trim_ascii(disposition.substr(pos2 + 9));
        const size_t semi = rest.find(';');
        if (semi != std::string_view::npos) {
            rest = trim_ascii(rest.substr(0, semi));
        }
        if (!rest.empty()) return std::string(rest);
    }
    return std::nullopt;
}

}  // namespace aegislan
