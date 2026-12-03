#include "router.hpp"

#include "qr.hpp"
#include "web_assets.hpp"

#include <algorithm>
#include <array>
#include <cstdio>
#include <cstring>
#include <ctime>
#include <deque>
#include <fcntl.h>
#include <iomanip>
#include <limits>
#include <sstream>
#include <unistd.h>

namespace aegislan {

namespace {

inline constexpr size_t kMaxListEntries = 10000;
inline constexpr size_t kMaxSearchResults = 200;
inline constexpr size_t kMaxSearchVisited = 8000;
inline constexpr int kMaxSearchDepth = 8;
inline constexpr size_t kMaxPreviewBytes = 256 * 1024;
inline constexpr size_t kMaxUploadChunk = 64 * 1024;
// W8-5 transfer deadlines: an upload may take at least kMinUploadDeadlineSec,
// plus its Content-Length worth of bytes at a floor rate of 16 KiB/s.
inline constexpr uint64_t kMinUploadBytesPerSec = 16 * 1024;
inline constexpr int64_t kMinUploadDeadlineSec = 60;
// Session TTL is single-sourced from AuthManager::session_ttl_sec()
// (auth.hpp), used by GET /api/info (session_ttl_sec) and the /api/auth +
// /api/pair Set-Cookie Max-Age.
// Pairing payload budget (W1 contracts §1): the QR encoder tops out at
// 134 bytes; v1 payloads are capped at 130 to stay safely renderable.
inline constexpr size_t kMaxPairPayloadBytes = 130;
// Pairing-ticket TTL advertised by POST /api/pair/ticket (contracts §1: 300 s).
inline constexpr int64_t kPairTicketTtlSec = 300;

// RFC 3986 percent-encoding: unreserved bytes (A-Z a-z 0-9 - . _ ~) pass
// through, everything else becomes %XX with uppercase hex.
[[nodiscard]] std::string pct_encode(std::string_view input) {
    static constexpr char kHex[] = "0123456789ABCDEF";
    std::string out;
    out.reserve(input.size());
    for (const unsigned char c : input) {
        const bool unreserved = (c >= 'A' && c <= 'Z') || (c >= 'a' && c <= 'z') ||
                                (c >= '0' && c <= '9') || c == '-' || c == '.' || c == '_' ||
                                c == '~';
        if (unreserved) {
            out.push_back(static_cast<char>(c));
        } else {
            out.push_back('%');
            out.push_back(kHex[(c >> 4U) & 0x0FU]);
            out.push_back(kHex[c & 0x0FU]);
        }
    }
    return out;
}

[[nodiscard]] std::string lower(std::string_view s) {
    return to_lower_ascii(s);
}

[[nodiscard]] uint64_t fnv1a(std::string_view data) {
    uint64_t hash = 1469598103934665603ULL;
    for (const unsigned char c : data) {
        hash ^= static_cast<uint64_t>(c);
        hash *= 1099511628211ULL;
    }
    return hash;
}

[[nodiscard]] std::string_view level_name(LogLevel level) noexcept {
    switch (level) {
        case LogLevel::Trace: return "trace";
        case LogLevel::Debug: return "debug";
        case LogLevel::Info: return "info";
        case LogLevel::Warn: return "warn";
        case LogLevel::Error: return "error";
        case LogLevel::Security: return "security";
    }
    return "info";
}

[[nodiscard]] bool is_active_content(std::string_view mime) {
    return mime.starts_with("text/html") ||
           mime.starts_with("image/svg") ||
           mime.starts_with("application/xml") ||
           mime.starts_with("text/xml") ||
           mime.starts_with("application/javascript") ||
           mime.starts_with("text/javascript") ||
           mime.starts_with("text/css");
}

[[nodiscard]] bool is_textual_mime(std::string_view mime) {
    return mime.starts_with("text/") ||
           mime.starts_with("application/json") ||
           mime.starts_with("application/xml") ||
           mime.starts_with("application/javascript") ||
           mime == "image/svg+xml";
}

// Converts arbitrary bytes to valid UTF-8 while replacing control bytes that
// would make JSON consumers unhappy. NUL bytes are rejected earlier by callers.
[[nodiscard]] std::string sanitize_utf8(std::string_view input, size_t max_bytes) {
    std::string out;
    out.reserve(std::min(input.size(), max_bytes));
    size_t i = 0;
    while (i < input.size() && out.size() < max_bytes) {
        const unsigned char c = static_cast<unsigned char>(input[i]);
        if (c < 0x80U) {
            if (c == '\n' || c == '\r' || c == '\t' || (c >= 0x20U && c != 0x7FU)) {
                out.push_back(static_cast<char>(c));
            } else {
                out.push_back(' ');
            }
            ++i;
            continue;
        }
        size_t need = 0;
        if ((c & 0xE0U) == 0xC0U) need = 1;
        else if ((c & 0xF0U) == 0xE0U) need = 2;
        else if ((c & 0xF8U) == 0xF0U) need = 3;
        bool valid = need != 0 && i + need < input.size();
        if (valid) {
            for (size_t j = 1; j <= need; ++j) {
                const unsigned char cc = static_cast<unsigned char>(input[i + j]);
                if ((cc & 0xC0U) != 0x80U) {
                    valid = false;
                    break;
                }
            }
        }
        if (valid) {
            out.append(input.substr(i, need + 1));
            i += need + 1;
        } else {
            out.append("\xEF\xBF\xBD");
            ++i;
        }
    }
    return out;
}

[[nodiscard]] std::string mime_error_code(ErrorCode code) {
    switch (code) {
        case ErrorCode::NotFound: return "NOT_FOUND";
        case ErrorCode::PermissionDenied: return "PERMISSION_DENIED";
        case ErrorCode::PathTraversal: return "PATH_TRAVERSAL";
        case ErrorCode::SymlinkBlocked: return "SYMLINK_BLOCKED";
        case ErrorCode::HiddenBlocked: return "HIDDEN_BLOCKED";
        case ErrorCode::Forbidden: return "FORBIDDEN";
        case ErrorCode::AlreadyExists: return "ALREADY_EXISTS";
        case ErrorCode::NotDirectory: return "NOT_A_DIRECTORY";
        case ErrorCode::NotRegularFile: return "NOT_A_FILE";
        case ErrorCode::PayloadTooLarge: return "PAYLOAD_TOO_LARGE";
        case ErrorCode::BadRequest: return "BAD_REQUEST";
        case ErrorCode::Unauthorized: return "UNAUTHORIZED";
        case ErrorCode::RateLimited: return "RATE_LIMITED";
        case ErrorCode::Timeout: return "TIMEOUT";
        case ErrorCode::InvalidArgument: return "INVALID_ARGUMENT";
        case ErrorCode::IoError: return "IO_ERROR";
        case ErrorCode::InternalError: return "INTERNAL_ERROR";
        case ErrorCode::Ok: return "OK";
    }
    return "INTERNAL_ERROR";
}

[[nodiscard]] uint16_t status_for_error(ErrorCode code) {
    switch (code) {
        case ErrorCode::NotFound: return 404;
        case ErrorCode::PermissionDenied: return 403;
        case ErrorCode::PathTraversal: return 403;
        case ErrorCode::SymlinkBlocked: return 403;
        case ErrorCode::HiddenBlocked: return 404;
        case ErrorCode::Forbidden: return 403;
        case ErrorCode::AlreadyExists: return 409;
        case ErrorCode::NotDirectory: return 400;
        case ErrorCode::NotRegularFile: return 400;
        case ErrorCode::PayloadTooLarge: return 413;
        case ErrorCode::BadRequest: return 400;
        case ErrorCode::Unauthorized: return 401;
        case ErrorCode::RateLimited: return 429;
        case ErrorCode::Timeout: return 408;
        case ErrorCode::InvalidArgument: return 400;
        case ErrorCode::IoError: return 500;
        case ErrorCode::InternalError: return 500;
        case ErrorCode::Ok: return 200;
    }
    return 500;
}

[[nodiscard]] std::string trim_path(std::string_view raw) {
    std::string out(raw);
    while (out.size() > 1 && out.back() == '/') out.pop_back();
    return out;
}

[[nodiscard]] std::string parent_path(std::string_view path) {
    if (path == "/" || path.empty()) return "/";
    const size_t slash = path.rfind('/');
    if (slash == std::string_view::npos || slash == 0) return "/";
    return std::string(path.substr(0, slash));
}

[[nodiscard]] bool method_is(const HttpRequest& req, std::string_view method) {
    return req.method == method;
}

[[nodiscard]] std::string_view trim_sv(std::string_view s) {
    while (!s.empty() && (s.front() == ' ' || s.front() == '\t')) s.remove_prefix(1);
    while (!s.empty() && (s.back() == ' ' || s.back() == '\t')) s.remove_suffix(1);
    return s;
}

// If-None-Match (RFC 9110 §13.1.2): the header is a comma-separated list of
// entity-tags; a weak "W/" prefix is stripped for the weak comparison this
// header uses, and "*" matches any current representation.
[[nodiscard]] bool etag_list_matches(std::string_view header, std::string_view etag) {
    size_t pos = 0;
    while (pos <= header.size()) {
        const size_t comma = header.find(',', pos);
        std::string_view token =
            trim_sv(header.substr(pos, comma == std::string_view::npos
                                           ? std::string_view::npos
                                           : comma - pos));
        if (token.starts_with("W/")) token = trim_sv(token.substr(2));
        if (token == "*" || token == etag) return true;
        if (comma == std::string_view::npos) break;
        pos = comma + 1;
    }
    return false;
}

// Parses an IMF-fixdate ("Sun, 06 Nov 1994 08:49:37 GMT", RFC 9110 §5.6.7)
// into epoch seconds. Returns nullopt for anything else.
[[nodiscard]] std::optional<int64_t> parse_imf_fixdate(std::string_view value) {
    const std::string text(value);
    std::istringstream iss(text);
    std::tm tm{};
    iss >> std::get_time(&tm, "%a, %d %b %Y %H:%M:%S GMT");
    if (iss.fail()) return std::nullopt;
    return static_cast<int64_t>(plat::timegm_safe(tm));
}

[[nodiscard]] bool all_digits(std::string_view s) {
    return !s.empty() &&
           std::all_of(s.begin(), s.end(), [](char c) { return c >= '0' && c <= '9'; });
}

// Decimal parse that saturates instead of failing on overflow, so an absurd
// range start still compares correctly against the file size.
[[nodiscard]] uint64_t parse_u64_saturating(std::string_view s) {
    uint64_t value = 0;
    for (const char c : s) {
        const uint64_t digit = static_cast<uint64_t>(c - '0');
        if (value > (std::numeric_limits<uint64_t>::max() - digit) / 10) {
            return std::numeric_limits<uint64_t>::max();
        }
        value = value * 10 + digit;
    }
    return value;
}

struct RangeDecision {
    enum class Kind { Ignore, Use, Unsatisfiable };
    Kind kind{Kind::Ignore};
    ByteRange range{};
};

// Range classification (RFC 9110 §14): a header that is syntactically
// unparseable, multi-range, or carries an unknown range unit is IGNORED and
// the full representation is served (200). Only a syntactically valid single
// byte-range that cannot be satisfied (start at or past EOF, or any range on
// an empty file) is Unsatisfiable -> 416.
[[nodiscard]] RangeDecision classify_range(std::string_view header, uint64_t file_size) {
    const std::string_view h = trim_sv(header);
    const size_t eq = h.find('=');
    if (eq == std::string_view::npos) return {};
    if (lower(trim_sv(h.substr(0, eq))) != "bytes") return {};  // Unknown unit: ignore.
    const std::string_view spec = trim_sv(h.substr(eq + 1));
    if (spec.find(',') != std::string_view::npos) return {};  // Multi-range: ignore.

    if (auto parsed = parse_single_byte_range(header, file_size)) {
        return {RangeDecision::Kind::Use, *parsed};
    }
    // The strict parser rejected it. Decide 416 vs ignore by syntax: the spec
    // must be exactly <digits?>-<digits?> with at least one side present.
    const size_t dash = spec.find('-');
    if (dash == std::string_view::npos) return {};
    if (spec.find('-', dash + 1) != std::string_view::npos) return {};
    const std::string_view first = trim_sv(spec.substr(0, dash));
    const std::string_view last = trim_sv(spec.substr(dash + 1));
    if (first.empty() && last.empty()) return {};
    if ((!first.empty() && !all_digits(first)) || (!last.empty() && !all_digits(last))) {
        return {};
    }
    if (first.empty()) return {};  // Suffix form: a failed parse here means a
                                    // zero suffix length — not a 416 case.
    const uint64_t start = parse_u64_saturating(first);
    if (!last.empty() && parse_u64_saturating(last) < start) {
        return {};  // last < first is invalid, not merely unsatisfiable.
    }
    if (file_size == 0 || start >= file_size) {
        return {RangeDecision::Kind::Unsatisfiable, {}};
    }
    return {};
}

}  // namespace

Router::Router(const ServerConfig& cfg,
               const SafeVfs& vfs,
               AuthManager& auth,
               Logger& logger,
               ServerStats& stats,
               std::vector<LanInterface> interfaces,
               std::string hostname)
    : cfg_(cfg),
      vfs_(vfs),
      auth_(auth),
      logger_(logger),
      stats_(stats),
      interfaces_(std::move(interfaces)),
      hostname_(std::move(hostname)) {
    // Server identity (W1 contracts §1): 16 CSPRNG bytes -> 32 hex chars.
    // Fail-closed: on CSPRNG failure instance_id_ stays empty and main.cpp
    // refuses to start (identity_ok() == false).
    std::array<uint8_t, 16> id_bytes{};
    if (csprng_bytes(id_bytes)) {
        instance_id_ = bytes_to_hex(id_bytes);
    }

    auto add_host = [&](std::string host) {
        host = lower(host);
        while (!host.empty() && host.back() == '.') host.pop_back();
        if (host.empty()) return;
        if (std::find(allowed_hosts_.begin(), allowed_hosts_.end(), host) == allowed_hosts_.end()) {
            allowed_hosts_.push_back(std::move(host));
        }
    };

    add_host("localhost");
    add_host("127.0.0.1");
    add_host("::1");
    add_host(hostname_);
    add_host(hostname_ + ".local");
    if (cfg_.bind_host != "0.0.0.0" && cfg_.bind_host != "::" && cfg_.bind_host != "*") {
        add_host(cfg_.bind_host);
    }
    for (const auto& iface : interfaces_) add_host(iface.ip);
    for (const auto& host : cfg_.extra_allowed_hosts) add_host(host);

    std::string url_ip;
    if (cfg_.bind_host != "0.0.0.0" && cfg_.bind_host != "::" && cfg_.bind_host != "*") {
        url_ip = cfg_.bind_host;
    } else if (auto primary = primary_lan_interface(interfaces_)) {
        url_ip = primary->ip;
    } else {
        url_ip = "127.0.0.1";
    }
    primary_url_ = url_for(url_ip, cfg_.port);
}

std::string Router::url_for(std::string_view ip, uint16_t port) {
    std::ostringstream oss;
    if (ip.find(':') != std::string_view::npos) {
        oss << "http://[" << ip << "]:" << port;
    } else {
        oss << "http://" << ip << ':' << port;
    }
    return oss.str();
}

std::string Router::primary_url() const {
    return primary_url_;
}

std::optional<std::string> Router::build_pair_payload() const {
    // Mint first (contracts §1: tickets are minted only by the server itself
    // for display surfaces). nullopt = CSPRNG failure — fail closed, the
    // caller must NOT fall back to a ticket-less v1 payload.
    auto ticket = auth_.mint_pairing_ticket();
    if (!ticket) return std::nullopt;

    std::string payload = "aegislan://pair?v=1&url=" + pct_encode(primary_url_) +
                          "&t=" + *ticket + "&sid=" + sid();
    // Optional display name (untrusted, contracts §1: <= 20 bytes) — added
    // only if the whole payload still fits the QR budget; dropped first.
    if (!hostname_.empty()) {
        const std::string with_name =
            payload + "&n=" + pct_encode(std::string_view(hostname_).substr(0, 20));
        if (with_name.size() <= kMaxPairPayloadBytes) payload = std::move(with_name);
    }
    if (payload.size() > kMaxPairPayloadBytes) {
        // Still over budget (e.g. IPv6 primary URL): documented legacy
        // fallback — emit the bare URL, never a truncated v1 payload. The
        // minted ticket simply expires unused (300 s, max 4 live).
        return primary_url_;
    }
    return payload;
}

bool Router::is_allowed_host(std::string_view host) const {
    std::string h(host);
    // Trim surrounding whitespace and optional trailing dot.
    while (!h.empty() && (h.front() == ' ' || h.front() == '\t')) h.erase(h.begin());
    while (!h.empty() && (h.back() == ' ' || h.back() == '\t')) h.pop_back();
    while (!h.empty() && h.back() == '.') h.pop_back();
    if (h.empty()) return false;

    std::string name;
    if (h.front() == '[') {
        const size_t close = h.find(']');
        if (close == std::string::npos) return false;
        name = h.substr(1, close - 1);
    } else {
        const size_t colon = h.rfind(':');
        if (colon != std::string::npos && h.find(':') == colon) {
            name = h.substr(0, colon);
        } else {
            name = h;
        }
    }
    name = lower(name);
    return std::find(allowed_hosts_.begin(), allowed_hosts_.end(), name) != allowed_hosts_.end();
}

bool Router::host_allowed(std::string_view host_header) const {
    return is_allowed_host(host_header);
}

Router::RequestContext Router::make_context(const HttpRequest& req) const {
    RequestContext ctx;
    ctx.token = req.extract_auth_token();
    ctx.authenticated = !ctx.token.empty() && auth_.validate_token(ctx.token);
    ctx.read_allowed = !auth_.requires_read_auth() || ctx.authenticated;
    ctx.write_allowed = auth_.write_allowed_by_mode() &&
                        (!auth_.requires_write_auth() || ctx.authenticated);
    return ctx;
}

bool Router::csrf_ok(const HttpRequest& req) const {
    if (method_is(req, "GET") || method_is(req, "HEAD") || method_is(req, "OPTIONS")) {
        return true;
    }

    auto custom = req.header("x-aegislan");
    if (!custom || *custom != "1") {
        return false;
    }

    if (auto origin = req.header("origin")) {
        const std::string lower_origin = lower(*origin);
        const size_t scheme_end = lower_origin.find("://");
        if (scheme_end == std::string::npos) return false;
        const std::string scheme = lower_origin.substr(0, scheme_end);
        if (scheme != "http" && scheme != "https") return false;
        const std::string authority = lower_origin.substr(scheme_end + 3);
        auto host = req.header("host");
        if (!host) return false;
        std::string expected = lower(*host);
        while (!expected.empty() && expected.back() == '.') expected.pop_back();
        if (authority != expected) return false;
    }

    if (auto site = req.header("sec-fetch-site")) {
        const std::string s = lower(*site);
        if (s != "same-origin" && s != "none") return false;
    }
    return true;
}

bool Router::rate_limit_ok(std::string_view client_ip) {
    const auto now = std::chrono::steady_clock::now();
    std::lock_guard lock(rate_mutex_);
    auto& bucket = rate_buckets_[std::string(client_ip)];
    const double elapsed =
        std::chrono::duration_cast<std::chrono::duration<double>>(now - bucket.last).count();
    bucket.tokens = std::min(400.0, bucket.tokens + elapsed * 100.0);
    bucket.last = now;

    if (rate_buckets_.size() > 4096) {
        for (auto it = rate_buckets_.begin(); it != rate_buckets_.end();) {
            if (std::chrono::duration_cast<std::chrono::seconds>(now - it->second.last).count() > 60) {
                it = rate_buckets_.erase(it);
            } else {
                ++it;
            }
        }
        while (rate_buckets_.size() > 4096) {
            rate_buckets_.erase(rate_buckets_.begin());
        }
    }

    if (bucket.tokens < 1.0) {
        stats_.blocked.fetch_add(1, std::memory_order_relaxed);
        return false;
    }
    bucket.tokens -= 1.0;
    return true;
}

void Router::log_vfs_denial(std::string_view client_ip,
                            std::string_view path,
                            const Error& error) const {
    switch (error.code) {
        case ErrorCode::PathTraversal:
        case ErrorCode::SymlinkBlocked:
        case ErrorCode::Forbidden:
        case ErrorCode::PermissionDenied:
            logger_.log_security("VFS", client_ip, path, error.message);
            break;
        default:
            break;
    }
}

HttpResponse Router::json_error(uint16_t status,
                                std::string_view code,
                                std::string_view message,
                                bool close) const {
    HttpResponse res;
    res.status = status;
    res.content_type = "application/json; charset=utf-8";
    res.close = close;
    std::ostringstream oss;
    oss << "{\"ok\":false,\"error\":\"" << json_escape(message)
        << "\",\"code\":\"" << json_escape(code) << "\"}";
    res.body = oss.str();
    res.set_header("Cache-Control", "no-store");
    return res;
}

HttpResponse Router::json_ok(std::string body, uint16_t status) const {
    HttpResponse res;
    res.status = status;
    res.content_type = "application/json; charset=utf-8";
    res.body = std::move(body);
    res.set_header("Cache-Control", "no-store");
    return res;
}

bool Router::require_read(const RequestContext& ctx, HttpResponse& out) const {
    if (ctx.read_allowed) return true;
    out = json_error(401, "UNAUTHORIZED", "Pairing is required to browse this vault");
    out.set_header("WWW-Authenticate", "Bearer realm=\"aegislan\"");
    return false;
}

bool Router::require_write(const RequestContext& ctx, HttpResponse& out) const {
    if (!auth_.write_allowed_by_mode()) {
        out = json_error(403, "READ_ONLY", "This server is running in read-only mode");
        return false;
    }
    if (!ctx.write_allowed) {
        out = json_error(401, "UNAUTHORIZED", "Enter the pairing PIN to make changes");
        out.set_header("WWW-Authenticate", "Bearer realm=\"aegislan\"");
        return false;
    }
    return true;
}

HttpResponse Router::handle(const HttpRequest& req,
                            plat::sock_t client_fd,
                            std::string_view client_ip) {
    stats_.requests.fetch_add(1, std::memory_order_relaxed);

    if (!host_allowed(req.header("host").value_or(""))) {
        stats_.errors.fetch_add(1, std::memory_order_relaxed);
        return json_error(421, "BAD_HOST", "Unrecognized Host header. Open the server by its LAN address.");
    }

    if (!rate_limit_ok(client_ip)) {
        HttpResponse res = json_error(429, "RATE_LIMITED", "Too many requests. Slow down.");
        res.set_header("Retry-After", "1");
        return res;
    }

    if (!csrf_ok(req)) {
        stats_.blocked.fetch_add(1, std::memory_order_relaxed);
        logger_.log_security("CSRF", client_ip, req.path, "blocked cross-site state-changing request");
        return json_error(403, "CSRF_BLOCKED", "Request origin rejected");
    }

    const RequestContext ctx = make_context(req);
    HttpResponse res = route(req, client_fd, client_ip, ctx);
    if (res.status >= 400) {
        stats_.errors.fetch_add(1, std::memory_order_relaxed);
    }
    return res;
}

HttpResponse Router::route(const HttpRequest& req,
                           plat::sock_t client_fd,
                           std::string_view client_ip,
                           const RequestContext& ctx) {
    const std::string& path = req.path;

    if (path == "/healthz") {
        return json_ok("{\"ok\":true,\"service\":\"aegislan\",\"version\":\"" +
                       std::string(kAppVersion) + "\"}");
    }

    if (path.starts_with("/api/")) {
        if (path == "/api/health") {
            if (!method_is(req, "GET") && !method_is(req, "HEAD")) {
                return json_error(405, "METHOD_NOT_ALLOWED", "Use GET");
            }
            return json_ok("{\"ok\":true,\"service\":\"aegislan\",\"version\":\"" +
                           std::string(kAppVersion) + "\",\"uptime_sec\":" +
                           std::to_string(std::chrono::duration_cast<std::chrono::seconds>(
                                              std::chrono::steady_clock::now() - stats_.started_at)
                                              .count()) +
                           "}");
        }
        if (path == "/api/info") {
            if (!method_is(req, "GET") && !method_is(req, "HEAD")) {
                return json_error(405, "METHOD_NOT_ALLOWED", "Use GET");
            }
            return handle_info(req, ctx);
        }
        if (path == "/api/session") {
            if (!method_is(req, "GET") && !method_is(req, "HEAD")) {
                return json_error(405, "METHOD_NOT_ALLOWED", "Use GET");
            }
            return handle_session(req, ctx);
        }
        if (path == "/api/auth") {
            if (!method_is(req, "POST")) {
                return json_error(405, "METHOD_NOT_ALLOWED", "Use POST");
            }
            return handle_auth(req, client_fd, client_ip);
        }
        if (path == "/api/pair") {
            if (!method_is(req, "POST")) {
                return json_error(405, "METHOD_NOT_ALLOWED", "Use POST");
            }
            return handle_pair(req, client_fd, client_ip);
        }
        if (path == "/api/pair/ticket") {
            if (!method_is(req, "POST")) {
                return json_error(405, "METHOD_NOT_ALLOWED", "Use POST");
            }
            return handle_pair_ticket(req, client_ip, ctx);
        }
        if (path == "/api/logout") {
            if (!method_is(req, "POST")) {
                return json_error(405, "METHOD_NOT_ALLOWED", "Use POST");
            }
            return handle_logout(req);
        }
        if (path == "/api/list") {
            if (!method_is(req, "GET") && !method_is(req, "HEAD")) {
                return json_error(405, "METHOD_NOT_ALLOWED", "Use GET");
            }
            return handle_list(req, ctx);
        }
        if (path == "/api/search") {
            if (!method_is(req, "GET") && !method_is(req, "HEAD")) {
                return json_error(405, "METHOD_NOT_ALLOWED", "Use GET");
            }
            return handle_search(req, ctx);
        }
        if (path == "/api/file") {
            if (method_is(req, "PUT")) {
                return handle_upload(req, client_fd, client_ip, ctx);
            }
            if (method_is(req, "GET") || method_is(req, "HEAD")) {
                return handle_file(req, ctx);
            }
            return json_error(405, "METHOD_NOT_ALLOWED", "Use GET, HEAD or PUT");
        }
        if (path == "/api/preview") {
            if (!method_is(req, "GET") && !method_is(req, "HEAD")) {
                return json_error(405, "METHOD_NOT_ALLOWED", "Use GET");
            }
            return handle_preview(req, ctx);
        }
        if (path == "/api/logs") {
            if (!method_is(req, "GET") && !method_is(req, "HEAD")) {
                return json_error(405, "METHOD_NOT_ALLOWED", "Use GET");
            }
            return handle_logs(req, ctx);
        }
        if (path == "/api/mkdir") {
            if (!method_is(req, "POST")) {
                return json_error(405, "METHOD_NOT_ALLOWED", "Use POST");
            }
            return handle_mkdir(req, client_fd, ctx);
        }
        if (path == "/api/rename") {
            if (!method_is(req, "POST")) {
                return json_error(405, "METHOD_NOT_ALLOWED", "Use POST");
            }
            return handle_rename(req, client_fd, ctx);
        }
        if (path == "/api/entry") {
            if (!method_is(req, "DELETE")) {
                return json_error(405, "METHOD_NOT_ALLOWED", "Use DELETE");
            }
            return handle_delete(req, client_ip, ctx);
        }
        if (path == "/api/qr.svg") {
            if (!method_is(req, "GET") && !method_is(req, "HEAD")) {
                return json_error(405, "METHOD_NOT_ALLOWED", "Use GET");
            }
            return handle_qr(req, ctx);
        }
        return json_error(404, "NOT_FOUND", "Unknown API endpoint");
    }

    if (method_is(req, "GET") || method_is(req, "HEAD")) {
        if (path == "/" || path == "/index.html") {
            return handle_asset("/", req);
        }
        if (path == "/assets/app.css") return handle_asset("/assets/app.css", req);
        if (path == "/assets/app.js") return handle_asset("/assets/app.js", req);
        if (path.starts_with("/assets/fonts/")) return handle_asset(path, req);
        if (path == "/logo.svg") return handle_asset("/logo.svg", req);
        if (path == "/favicon.svg" || path == "/favicon.ico") {
            return handle_asset("/favicon.svg", req);
        }
        if (path == "/favicon-32.png") return handle_asset("/favicon-32.png", req);
        if (path == "/apple-touch-icon.png") return handle_asset("/apple-touch-icon.png", req);
        if (path == "/icon-192.png") return handle_asset("/icon-192.png", req);
        if (path == "/manifest.webmanifest") return handle_asset("/manifest.webmanifest", req);
    }

    if (method_is(req, "OPTIONS") || method_is(req, "TRACE") || method_is(req, "CONNECT")) {
        return json_error(405, "METHOD_NOT_ALLOWED", "Method not allowed");
    }

    return handle_not_found(req);
}

std::optional<std::string> Router::query_path(const HttpRequest& req,
                                              std::string_view fallback) const {
    const auto params = parse_query_string(req.query);
    auto it = params.find("path");
    std::string path = (it == params.end() || it->second.empty()) ? std::string(fallback) : it->second;
    if (path.empty()) return std::nullopt;
    if (path.front() != '/') return std::nullopt;
    if (path.size() > 2048) return std::nullopt;
    return trim_path(path);
}

Router::~Router() {
    // The census worker touches vfs_ and the summary members; it must be
    // fully stopped before any member is destroyed. The walk is bounded
    // (20k entries), so this join is bounded too.
    if (summary_worker_.joinable()) {
        summary_worker_.join();
    }
}

// Starts the background census if none is running. Caller must hold
// summary_mutex_. The worker walks WITHOUT the lock and only takes it to
// publish the result, so request paths never block on the walk (v2.2.2:
// previously cached_summary() held the mutex across the entire walk, so
// the first /api/info on a large vault — and every 60 s cache refresh —
// stalled every client for the full duration of a 20k-entry census).
void Router::start_summary_worker_locked() const {
    if (summary_computing_) return;
    if (summary_worker_.joinable()) {
        // The previous worker has already published (it clears
        // summary_computing_ under this same lock before exiting), so this
        // join cannot deadlock.
        summary_worker_.join();
    }
    summary_computing_ = true;
    summary_worker_ = std::thread([this] {
        FolderSummary summary = vfs_.compute_summary(20000);
        {
            std::lock_guard lock(summary_mutex_);
            summary_cache_ = summary;
            summary_cached_at_ = std::chrono::steady_clock::now();
            summary_computing_ = false;
        }
        summary_cv_.notify_all();
    });
}

FolderSummary Router::cached_summary() const {
    std::lock_guard lock(summary_mutex_);
    const auto now = std::chrono::steady_clock::now();
    if (summary_cache_.has_value() &&
        std::chrono::duration_cast<std::chrono::seconds>(now - summary_cached_at_).count() < 60) {
        return *summary_cache_;
    }
    // Stale or missing: kick off a background refresh and serve what we
    // have (the last census, or an empty placeholder while the first one
    // is still walking — summary_pending() tells the caller which).
    start_summary_worker_locked();
    return summary_cache_.value_or(FolderSummary{});
}

bool Router::summary_pending() const {
    std::lock_guard lock(summary_mutex_);
    return !summary_cache_.has_value();
}

void Router::warm_summary() const {
    std::unique_lock lock(summary_mutex_);
    const auto now = std::chrono::steady_clock::now();
    if (summary_cache_.has_value() &&
        std::chrono::duration_cast<std::chrono::seconds>(now - summary_cached_at_).count() < 60) {
        return;
    }
    start_summary_worker_locked();
    summary_cv_.wait(lock, [this] { return !summary_computing_; });
}

std::string Router::file_kind(const FileEntry& entry) {
    if (entry.is_dir) return "folder";
    const std::string& mime = entry.mime_type;
    if (mime.starts_with("image/")) return "image";
    if (mime.starts_with("video/")) return "video";
    if (mime.starts_with("audio/")) return "audio";
    if (mime == "application/pdf") return "pdf";
    if (mime == "application/zip" || mime == "application/x-tar" || mime == "application/gzip") {
        return "archive";
    }
    if (mime == "application/vnd.android.package-archive") return "apk";
    if (mime.starts_with("text/") || mime.starts_with("application/json") ||
        mime.starts_with("application/xml") || mime.starts_with("application/javascript")) {
        const std::string lower_name = lower(entry.name);
        static constexpr std::array<std::string_view, 18> kCodeExt = {
            ".c", ".cc", ".cpp", ".h", ".hpp", ".kt", ".java", ".py", ".rs", ".go",
            ".sh", ".ts", ".tsx", ".jsx", ".sql", ".toml", ".yaml", ".yml"};
        for (const auto ext : kCodeExt) {
            if (lower_name.ends_with(ext)) return "code";
        }
        return "text";
    }
    return "file";
}

std::string Router::entry_json(const FileEntry& entry) const {
    std::ostringstream oss;
    oss << "{\"name\":\"" << json_escape(entry.name)
        << "\",\"path\":\"" << json_escape(entry.rel_path)
        << "\",\"is_dir\":" << (entry.is_dir ? "true" : "false")
        << ",\"size\":" << entry.size
        << ",\"modified_ms\":" << entry.modified_ms
        << ",\"mime\":\"" << json_escape(entry.mime_type)
        << "\",\"kind\":\"" << file_kind(entry)
        << "\",\"previewable\":" << ((entry.previewable && !entry.is_dir) ? "true" : "false")
        << '}';
    return oss.str();
}

HttpResponse Router::handle_info(const HttpRequest& req, const RequestContext& ctx) {
    (void)req;
    const bool locked_view = auth_.requires_read_auth() && !ctx.authenticated;
    FolderSummary summary;
    bool pending = false;
    if (!locked_view) {
        summary = cached_summary();
        pending = summary_pending();
    }

    std::ostringstream oss;
    oss << "{\"ok\":true"
        << ",\"app\":\"AegisLAN\""
        << ",\"version\":\"" << kAppVersion << "\""
        // instance_id / sid are random ids, not info: UNMASKED even in the
        // locked view (W1 contracts §1 — wrong-server + restart detection).
        << ",\"instance_id\":\"" << json_escape(instance_id_) << "\""
        << ",\"sid\":\"" << json_escape(sid()) << "\""
        << ",\"hostname\":\"" << json_escape(locked_view ? "protected" : hostname_) << "\""
        << ",\"root_name\":\"" << json_escape(locked_view ? "Protected vault" : vfs_.root_name()) << "\""
        << ",\"mode\":\"" << security_mode_name(cfg_.security_mode) << "\""
        << ",\"port\":" << cfg_.port
        << ",\"read_requires_auth\":" << (auth_.requires_read_auth() ? "true" : "false")
        << ",\"write_requires_auth\":" << (auth_.requires_write_auth() ? "true" : "false")
        << ",\"writes_enabled\":" << (auth_.write_allowed_by_mode() ? "true" : "false")
        << ",\"requires_pin\":"
        << ((auth_.requires_read_auth() || auth_.requires_write_auth()) ? "true" : "false")
        << ",\"authenticated\":" << (ctx.authenticated ? "true" : "false")
        << ",\"can_write\":" << (ctx.write_allowed ? "true" : "false")
        << ",\"upload_limit\":" << cfg_.max_upload_bytes
        << ",\"session_ttl_sec\":" << AuthManager::session_ttl_sec()
        << ",\"uptime_sec\":"
        << std::chrono::duration_cast<std::chrono::seconds>(
               std::chrono::steady_clock::now() - stats_.started_at)
               .count()
        << ",\"summary_pending\":" << (pending ? "true" : "false");
    if (pending) {
        // No census has completed yet: null (not zeros) so clients can show
        // a placeholder instead of a wrong "0 files" (v2.2.2).
        oss << ",\"summary\":null";
    } else {
        oss << ",\"summary\":{\"files\":" << summary.files
            << ",\"dirs\":" << summary.dirs
            << ",\"bytes\":" << summary.total_bytes
            << ",\"truncated\":" << (summary.truncated ? "true" : "false") << '}';
    }
    oss
        << ",\"urls\":[";

    bool first_url = true;
    for (const auto& iface : interfaces_) {
        if (!first_url) oss << ',';
        oss << '"' << json_escape(url_for(iface.ip, cfg_.port)) << '"';
        first_url = false;
    }
    if (first_url) {
        oss << '"' << json_escape(primary_url_) << '"';
    }
    oss << ']' << '}';
    return json_ok(oss.str());
}

HttpResponse Router::handle_session(const HttpRequest& req, const RequestContext& ctx) {
    (void)req;
    const bool locked_view = auth_.requires_read_auth() && !ctx.authenticated;
    std::ostringstream oss;
    oss << "{\"ok\":true"
        << ",\"authenticated\":" << (ctx.authenticated ? "true" : "false")
        << ",\"mode\":\"" << security_mode_name(cfg_.security_mode) << "\""
        << ",\"read_requires_auth\":" << (auth_.requires_read_auth() ? "true" : "false")
        << ",\"write_requires_auth\":" << (auth_.requires_write_auth() ? "true" : "false")
        << ",\"writes_enabled\":" << (auth_.write_allowed_by_mode() ? "true" : "false")
        << ",\"requires_pin\":"
        << ((auth_.requires_read_auth() || auth_.requires_write_auth()) ? "true" : "false")
        << ",\"can_write\":" << (ctx.write_allowed ? "true" : "false")
        << ",\"root_name\":\""
        << json_escape(locked_view ? "Protected vault" : vfs_.root_name()) << "\"}";
    return json_ok(oss.str());
}

HttpResponse Router::handle_auth(const HttpRequest& req,
                                 plat::sock_t client_fd,
                                 std::string_view client_ip) {
    auto body_res = read_bounded_body(client_fd, req, 4096, 5000);
    if (!body_res) {
        return json_error(400, "BAD_BODY", "Unable to read authentication payload", true);
    }
    const std::string_view body(reinterpret_cast<const char*>(body_res->data()), body_res->size());
    auto parsed = parse_flat_json_object(body);
    if (!parsed) {
        return json_error(400, "BAD_JSON", "Expected a JSON object with a PIN");
    }
    auto pin_it = parsed->find("pin");
    if (pin_it == parsed->end() || pin_it->second.empty()) {
        return json_error(400, "PIN_REQUIRED", "PIN is required");
    }

    AuthResult result = auth_.authenticate(client_ip, pin_it->second);
    if (result.internal_error) {
        // Fail-closed CSPRNG (W1 contracts §2): no session was issued.
        stats_.auth_failures.fetch_add(1, std::memory_order_relaxed);
        logger_.log_security("AUTH", client_ip, "/api/auth", "authentication unavailable");
        return json_error(503, "AUTH_UNAVAILABLE", "Authentication is temporarily unavailable");
    }
    if (result.rate_limited) {
        stats_.auth_failures.fetch_add(1, std::memory_order_relaxed);
        logger_.log_security("AUTH", client_ip, "/api/auth", "rate limited after repeated failures");
        HttpResponse res = json_error(429, "RATE_LIMITED", "Too many attempts. Try again shortly.");
        res.set_header("Retry-After", std::to_string(std::max(1, result.retry_after_sec)));
        return res;
    }
    if (!result.ok) {
        stats_.auth_failures.fetch_add(1, std::memory_order_relaxed);
        logger_.log_security("AUTH", client_ip, "/api/auth", "incorrect PIN");
        return json_error(401, "BAD_PIN", "That PIN is not correct");
    }

    logger_.log_security("AUTH", client_ip, "/api/auth", "pairing accepted");
    HttpResponse res = json_ok("{\"ok\":true,\"token\":\"" + result.token +
                               "\",\"expires_in\":" + std::to_string(result.expires_in_sec) + "}");
    res.set_header("Set-Cookie",
                   "aegislan_token=" + result.token +
                       "; Path=/; HttpOnly; SameSite=Strict; Max-Age=" +
                       std::to_string(AuthManager::session_ttl_sec()));
    return res;
}

HttpResponse Router::handle_pair(const HttpRequest& req,
                                 plat::sock_t client_fd,
                                 std::string_view client_ip) {
    // Pairing-ticket redemption (W1 contracts §1). Same global gates as
    // /api/auth: Host + global rate limit + CSRF (X-AegisLAN: 1) already ran
    // in handle(). Ticket and sid values are NEVER logged — fixed strings only.
    auto body_res = read_bounded_body(client_fd, req, 4096, 5000);
    if (!body_res) {
        return json_error(400, "BAD_BODY", "Unable to read pairing payload", true);
    }
    const std::string_view body(reinterpret_cast<const char*>(body_res->data()), body_res->size());
    auto parsed = parse_flat_json_object(body);
    if (!parsed) {
        return json_error(400, "BAD_JSON", "Expected a JSON object with a pairing ticket");
    }

    // Wrong-server check FIRST: a foreign server must NOT consume the ticket,
    // so redeem_pairing_ticket() is not called on sid mismatch.
    auto sid_it = parsed->find("sid");
    if (sid_it == parsed->end() || sid_it->second != sid()) {
        logger_.log_security("PAIR", client_ip, "/api/pair", "pairing ticket rejected");
        return json_error(401, "SERVER_MISMATCH", "This pairing code belongs to a different server");
    }
    auto ticket_it = parsed->find("ticket");
    if (ticket_it == parsed->end() || ticket_it->second.empty()) {
        logger_.log_security("PAIR", client_ip, "/api/pair", "pairing ticket rejected");
        return json_error(401, "PAIR_TICKET_INVALID", "That pairing code is not valid");
    }

    AuthResult result = auth_.redeem_pairing_ticket(client_ip, ticket_it->second);
    if (result.internal_error) {
        // CSPRNG failure while issuing the session (W1 contracts §1/§2).
        stats_.auth_failures.fetch_add(1, std::memory_order_relaxed);
        logger_.log_security("PAIR", client_ip, "/api/pair", "pairing unavailable");
        return json_error(503, "AUTH_UNAVAILABLE", "Pairing is temporarily unavailable");
    }
    if (result.rate_limited) {
        stats_.auth_failures.fetch_add(1, std::memory_order_relaxed);
        logger_.log_security("PAIR", client_ip, "/api/pair", "rate limited after repeated failures");
        HttpResponse res = json_error(429, "RATE_LIMITED", "Too many attempts. Try again shortly.");
        res.set_header("Retry-After", std::to_string(std::max(1, result.retry_after_sec)));
        return res;
    }
    if (!result.ok) {
        // Unknown / expired / consumed are indistinguishable by design.
        stats_.auth_failures.fetch_add(1, std::memory_order_relaxed);
        logger_.log_security("PAIR", client_ip, "/api/pair", "pairing ticket rejected");
        return json_error(401, "PAIR_TICKET_INVALID", "That pairing code is not valid");
    }

    logger_.log_security("PAIR", client_ip, "/api/pair", "pairing ticket accepted");
    HttpResponse res = json_ok("{\"ok\":true,\"token\":\"" + result.token +
                               "\",\"expires_in\":" + std::to_string(result.expires_in_sec) + "}");
    res.set_header("Set-Cookie",
                   "aegislan_token=" + result.token +
                       "; Path=/; HttpOnly; SameSite=Strict; Max-Age=" +
                       std::to_string(AuthManager::session_ttl_sec()));
    return res;
}

HttpResponse Router::handle_pair_ticket(const HttpRequest& req,
                                        std::string_view client_ip,
                                        const RequestContext& ctx) {
    (void)req;
    // The ONLY HTTP mint path, and it is authenticated (W1 contracts §1:
    // tickets are never minted by an unauthenticated HTTP request). A valid
    // session token is required in EVERY mode — including balanced, where
    // reads are open — mirroring the strict token check in handle_logs.
    // (The global CSRF gate for POST already ran in handle().)
    if (!ctx.authenticated) {
        HttpResponse res = json_error(401, "UNAUTHORIZED", "Unlock the vault to pair a device");
        res.set_header("WWW-Authenticate", "Bearer realm=\"aegislan\"");
        return res;
    }

    auto payload = build_pair_payload();
    if (!payload) {
        // CSPRNG failure while minting (contracts §1/§2) — fixed string only.
        logger_.log_security("PAIR", client_ip, "/api/pair/ticket", "pairing unavailable");
        return json_error(503, "AUTH_UNAVAILABLE", "Pairing is temporarily unavailable");
    }

    logger_.log_security("PAIR", client_ip, "/api/pair/ticket", "pairing ticket minted");
    return json_ok("{\"ok\":true,\"payload\":\"" + json_escape(*payload) +
                   "\",\"expires_in\":" + std::to_string(kPairTicketTtlSec) + "}");
}

HttpResponse Router::handle_logout(const HttpRequest& req) {
    const std::string token = req.extract_auth_token();
    auth_.revoke_token(token);
    HttpResponse res = json_ok("{\"ok\":true}");
    res.set_header("Set-Cookie",
                   "aegislan_token=; Path=/; HttpOnly; SameSite=Strict; Max-Age=0");
    return res;
}

HttpResponse Router::handle_list(const HttpRequest& req, const RequestContext& ctx) {
    HttpResponse denied;
    if (!require_read(ctx, denied)) return denied;

    auto path_opt = query_path(req, "/");
    if (!path_opt) {
        return json_error(400, "BAD_PATH", "Path must start with '/'");
    }
    const std::string path = *path_opt;

    auto entries_res = vfs_.list_directory(path);
    if (!entries_res) {
        log_vfs_denial("", path, entries_res.error());
        return json_error(status_for_error(entries_res.error().code),
                          mime_error_code(entries_res.error().code),
                          entries_res.error().message);
    }

    auto& entries = *entries_res;
    std::sort(entries.begin(), entries.end(), [](const FileEntry& a, const FileEntry& b) {
        if (a.is_dir != b.is_dir) return a.is_dir;
        return lower(a.name) < lower(b.name);
    });

    bool truncated = false;
    if (entries.size() > kMaxListEntries) {
        entries.resize(kMaxListEntries);
        truncated = true;
    }

    std::ostringstream oss;
    oss << "{\"ok\":true,\"path\":\"" << json_escape(path)
        << "\",\"parent\":\"" << json_escape(parent_path(path))
        << "\",\"count\":" << entries.size()
        << ",\"truncated\":" << (truncated ? "true" : "false")
        << ",\"entries\":[";
    for (size_t i = 0; i < entries.size(); ++i) {
        if (i != 0) oss << ',';
        oss << entry_json(entries[i]);
    }
    oss << "]}";
    return json_ok(oss.str());
}

HttpResponse Router::handle_search(const HttpRequest& req, const RequestContext& ctx) {
    HttpResponse denied;
    if (!require_read(ctx, denied)) return denied;

    const auto params = parse_query_string(req.query);
    auto q_it = params.find("q");
    if (q_it == params.end()) {
        return json_error(400, "QUERY_REQUIRED", "Search query is required");
    }
    const std::string query = q_it->second;
    if (query.empty() || query.size() > 128) {
        return json_error(400, "BAD_QUERY", "Search query must be 1..128 bytes");
    }
    auto path_opt = query_path(req, "/");
    if (!path_opt) {
        return json_error(400, "BAD_PATH", "Path must start with '/'");
    }
    const std::string query_lower = lower(query);

    struct PendingDir {
        std::string path;
        int depth;
    };
    std::deque<PendingDir> queue;
    queue.push_back({*path_opt, 0});
    size_t visited = 0;
    bool truncated = false;
    std::vector<FileEntry> results;

    while (!queue.empty()) {
        PendingDir current = std::move(queue.front());
        queue.pop_front();
        auto entries_res = vfs_.list_directory(current.path);
        if (!entries_res) continue;
        for (const auto& entry : *entries_res) {
            ++visited;
            if (visited > kMaxSearchVisited) {
                truncated = true;
                queue.clear();
                break;
            }
            if (lower(entry.name).find(query_lower) != std::string::npos) {
                results.push_back(entry);
                if (results.size() >= kMaxSearchResults) {
                    truncated = true;
                    queue.clear();
                    break;
                }
            }
            if (entry.is_dir && current.depth < kMaxSearchDepth) {
                queue.push_back({entry.rel_path, current.depth + 1});
            }
        }
    }

    std::sort(results.begin(), results.end(), [](const FileEntry& a, const FileEntry& b) {
        if (a.is_dir != b.is_dir) return a.is_dir;
        return lower(a.name) < lower(b.name);
    });

    std::ostringstream oss;
    oss << "{\"ok\":true,\"query\":\"" << json_escape(query)
        << "\",\"count\":" << results.size()
        << ",\"truncated\":" << (truncated ? "true" : "false")
        << ",\"results\":[";
    for (size_t i = 0; i < results.size(); ++i) {
        if (i != 0) oss << ',';
        oss << entry_json(results[i]);
    }
    oss << "]}";
    return json_ok(oss.str());
}

std::string Router::make_etag(uint64_t size, int64_t mtime_ms) {
    std::ostringstream oss;
    oss << '"' << std::hex << size << '-' << mtime_ms << '"';
    return oss.str();
}

std::string Router::http_date(int64_t epoch_ms) {
    const std::time_t secs = static_cast<std::time_t>(epoch_ms / 1000);
    std::tm tm{};
    (void)plat::gmtime_safe(secs, tm);
    std::array<char, 40> buf{};
    std::strftime(buf.data(), buf.size(), "%a, %d %b %Y %H:%M:%S GMT", &tm);
    return std::string(buf.data());
}

std::string Router::content_disposition(std::string_view filename, bool attachment) {
    if (!attachment) return "inline";
    std::string fallback;
    fallback.reserve(filename.size());
    for (const char ch : filename) {
        const unsigned char c = static_cast<unsigned char>(ch);
        if (c >= 0x20U && c <= 0x7EU && ch != '"' && ch != '\\') {
            fallback.push_back(ch);
        } else {
            fallback.push_back('_');
        }
    }
    if (fallback.empty()) fallback = "download";

    static constexpr char kHex[] = "0123456789ABCDEF";
    std::string encoded;
    for (const unsigned char c : filename) {
        const bool unreserved = (c >= 'A' && c <= 'Z') || (c >= 'a' && c <= 'z') ||
                                (c >= '0' && c <= '9') || c == '-' || c == '.' || c == '_' ||
                                c == '~';
        if (unreserved) {
            encoded.push_back(static_cast<char>(c));
        } else {
            encoded.push_back('%');
            encoded.push_back(kHex[(c >> 4U) & 0x0FU]);
            encoded.push_back(kHex[c & 0x0FU]);
        }
    }
    return "attachment; filename=\"" + fallback + "\"; filename*=UTF-8''" + encoded;
}

HttpResponse Router::handle_file(const HttpRequest& req, const RequestContext& ctx) {
    HttpResponse denied;
    if (!require_read(ctx, denied)) return denied;

    auto path_opt = query_path(req, "");
    if (!path_opt) {
        return json_error(400, "BAD_PATH", "A file path is required");
    }
    const std::string path = *path_opt;

    auto file_res = vfs_.open_file_for_read(path);
    if (!file_res) {
        log_vfs_denial("", path, file_res.error());
        return json_error(status_for_error(file_res.error().code),
                          mime_error_code(file_res.error().code),
                          file_res.error().message);
    }
    OpenedFile file = std::move(*file_res);

    const std::string etag = make_etag(file.size, file.modified_ms);
    auto make_not_modified = [&]() {
        HttpResponse res;
        res.status = 304;
        res.omit_content_length = true;
        res.set_header("ETag", etag);
        res.set_header("Cache-Control", "private, max-age=0, must-revalidate");
        return res;
    };
    // W8-6 conditionals: If-None-Match is a list with weak comparison and
    // takes precedence; If-Modified-Since is evaluated only in its absence
    // (RFC 9110 §13.2.2).
    const auto inm = req.header("if-none-match");
    if (inm && etag_list_matches(*inm, etag)) {
        return make_not_modified();
    }
    if (!inm) {
        if (auto ims = req.header("if-modified-since")) {
            if (auto since = parse_imf_fixdate(*ims)) {
                if (file.modified_ms / 1000 <= *since) {
                    return make_not_modified();
                }
            }
        }
    }

    const auto params = parse_query_string(req.query);
    const bool download_requested = params.contains("download") && params.at("download") == "1";
    const bool active = is_active_content(file.mime_type);
    const bool attachment = download_requested || active;

    uint64_t offset = 0;
    uint64_t length = file.size;
    uint16_t status = 200;
    bool has_range = false;
    if (auto range_header = req.header("range"); range_header && !range_header->empty()) {
        bool range_allowed = true;
        if (auto if_range = req.header("if-range"); if_range) {
            range_allowed = (*if_range == etag);
        }
        if (range_allowed) {
            // W8-6: unparseable / multi-range / unknown-unit Range headers
            // are ignored (200 full body); only a syntactically valid but
            // unsatisfiable single range earns a 416.
            const RangeDecision decision = classify_range(*range_header, file.size);
            if (decision.kind == RangeDecision::Kind::Unsatisfiable) {
                HttpResponse res = json_error(416, "RANGE_NOT_SATISFIABLE", "Requested range is not satisfiable");
                res.set_header("Content-Range", "bytes */" + std::to_string(file.size));
                return res;
            }
            if (decision.kind == RangeDecision::Kind::Use) {
                offset = decision.range.start;
                length = decision.range.end - decision.range.start + 1;
                status = 206;
                has_range = true;
            }
        }
    }

    HttpResponse res;
    res.status = status;
    res.content_type = file.mime_type;
    res.is_file = true;
    res.file_fd = std::move(file.fd);
    res.file_offset = offset;
    res.file_length = length;
    res.user_content = true;
    res.set_header("ETag", etag);
    res.set_header("Last-Modified", http_date(file.modified_ms));
    res.set_header("Accept-Ranges", "bytes");
    res.set_header("Cache-Control", "private, max-age=0, must-revalidate");
    res.set_header("Content-Disposition", content_disposition(file.name, attachment));
    if (has_range) {
        res.set_header("Content-Range",
                       "bytes " + std::to_string(offset) + '-' +
                           std::to_string(offset + length - 1) + '/' +
                           std::to_string(file.size));
    }
    res.log_detail = format_bytes(length);
    stats_.downloads.fetch_add(1, std::memory_order_relaxed);
    return res;
}

HttpResponse Router::handle_preview(const HttpRequest& req, const RequestContext& ctx) {
    HttpResponse denied;
    if (!require_read(ctx, denied)) return denied;

    auto path_opt = query_path(req, "");
    if (!path_opt) {
        return json_error(400, "BAD_PATH", "A file path is required");
    }
    const std::string path = *path_opt;

    auto file_res = vfs_.open_file_for_read(path);
    if (!file_res) {
        log_vfs_denial("", path, file_res.error());
        return json_error(status_for_error(file_res.error().code),
                          mime_error_code(file_res.error().code),
                          file_res.error().message);
    }
    OpenedFile file = std::move(*file_res);
    if (!is_textual_mime(file.mime_type)) {
        return json_error(415, "NOT_TEXT", "This file cannot be previewed as text");
    }

    const size_t want = static_cast<size_t>(std::min<uint64_t>(file.size, kMaxPreviewBytes));
    std::string raw;
    raw.resize(want);
    size_t got = 0;
    while (got < want) {
        const ssize_t n = plat::file_read_at(file.fd.get(), raw.data() + got,
                                             want - got, static_cast<uint64_t>(got));
        if (n > 0) {
            got += static_cast<size_t>(n);
        } else if (n < 0 && errno == EINTR) {
            continue;
        } else {
            break;
        }
    }
    raw.resize(got);
    if (raw.find('\0') != std::string::npos) {
        return json_error(415, "BINARY_FILE", "This file looks like binary data");
    }

    const std::string text = sanitize_utf8(raw, kMaxPreviewBytes);
    std::ostringstream oss;
    oss << "{\"ok\":true,\"path\":\"" << json_escape(path)
        << "\",\"mime\":\"" << json_escape(file.mime_type)
        << "\",\"size\":" << file.size
        << ",\"truncated\":" << (file.size > got ? "true" : "false")
        << ",\"text\":\"" << json_escape(text) << "\"}";
    return json_ok(oss.str());
}

HttpResponse Router::handle_upload(const HttpRequest& req,
                                   plat::sock_t client_fd,
                                   std::string_view client_ip,
                                   const RequestContext& ctx) {
    HttpResponse denied;
    if (!require_write(ctx, denied)) return denied;

    if (!req.has_content_length) {
        return json_error(411, "LENGTH_REQUIRED", "Content-Length is required for uploads", true);
    }
    if (req.content_length > cfg_.max_upload_bytes) {
        return json_error(413, "PAYLOAD_TOO_LARGE",
                          "Upload exceeds the configured limit (" +
                              format_bytes(cfg_.max_upload_bytes) + ")",
                          true);
    }

    const auto params = parse_query_string(req.query);
    auto path_it = params.find("path");
    std::string dir = (path_it == params.end() || path_it->second.empty()) ? "/" : path_it->second;
    if (dir.empty() || dir.front() != '/') {
        return json_error(400, "BAD_PATH", "Upload directory must start with '/'");
    }
    dir = trim_path(dir);

    auto name_it = params.find("name");
    if (name_it == params.end() || name_it->second.empty()) {
        return json_error(400, "NAME_REQUIRED", "A filename is required", true);
    }
    const std::string filename = name_it->second;

    // W8 upload overwrite policy (documented API change): an upload whose
    // target already exists is refused with 409 ALREADY_EXISTS unless the
    // client passes overwrite=1, in which case the current atomic replace
    // behaviour applies. The flag is threaded into the VFS, which enforces
    // it at commit time (no TOCTOU window); a refusal surfaces either from
    // begin_atomic_upload (existing directory / early check) or from
    // AtomicUpload::commit(), both as ErrorCode::AlreadyExists, and both are
    // mapped to 409 below / by the generic error mapping.
    const bool allow_overwrite = params.contains("overwrite") && params.at("overwrite") == "1";

    auto upload_res = vfs_.begin_atomic_upload(dir, filename, allow_overwrite);
    if (!upload_res) {
        log_vfs_denial(client_ip, dir + "/" + filename, upload_res.error());
        return json_error(status_for_error(upload_res.error().code),
                          mime_error_code(upload_res.error().code),
                          upload_res.error().message,
                          true);
    }
    SafeVfs::AtomicUpload upload = std::move(*upload_res);

    // W8-5 upload deadline: max(60 s, content_length at 16 KiB/s). On expiry
    // the handler returns 408 and `upload` goes out of scope uncommitted, so
    // the staging file cleans itself up.
    const auto upload_started = std::chrono::steady_clock::now();
    const int64_t upload_deadline_sec =
        std::max<int64_t>(kMinUploadDeadlineSec,
                          static_cast<int64_t>((req.content_length + kMinUploadBytesPerSec - 1) /
                                               kMinUploadBytesPerSec));
    auto upload_expired = [&]() {
        return std::chrono::duration_cast<std::chrono::seconds>(
                   std::chrono::steady_clock::now() - upload_started)
                   .count() > upload_deadline_sec;
    };

    uint64_t remaining = req.content_length;
    bool extra_leftover = false;
    if (!req.leftover_body.empty() && remaining > 0) {
        const size_t take = static_cast<size_t>(
            std::min<uint64_t>(remaining, req.leftover_body.size()));
        auto write_res = upload.write_chunk(
            std::span<const uint8_t>(req.leftover_body.data(), take));
        if (!write_res) {
            return json_error(500, "WRITE_FAILED", "Unable to store upload", true);
        }
        remaining -= take;
        extra_leftover = req.leftover_body.size() > take;
    } else if (!req.leftover_body.empty()) {
        extra_leftover = true;
    }

    std::array<uint8_t, kMaxUploadChunk> buffer{};
    while (remaining > 0) {
        if (upload_expired()) {
            return json_error(408, "UPLOAD_TIMEOUT", "Upload exceeded its time budget", true);
        }
        const size_t want = static_cast<size_t>(
            std::min<uint64_t>(remaining, buffer.size()));
        auto recv_res = recv_some_timeout(client_fd, std::span<uint8_t>(buffer.data(), want), 30000);
        if (!recv_res) {
            return json_error(recv_res.error().code == ErrorCode::Timeout ? 408 : 400,
                              recv_res.error().code == ErrorCode::Timeout ? "UPLOAD_TIMEOUT"
                                                                          : "UPLOAD_FAILED",
                              "Upload interrupted", true);
        }
        if (*recv_res == 0) {
            return json_error(400, "UPLOAD_TRUNCATED", "Client closed the connection mid-upload", true);
        }
        auto write_res = upload.write_chunk(
            std::span<const uint8_t>(buffer.data(), *recv_res));
        if (!write_res) {
            return json_error(500, "WRITE_FAILED", "Unable to store upload", true);
        }
        remaining -= *recv_res;
    }

    req.body_consumed = true;
    auto commit_res = upload.commit();
    if (!commit_res) {
        // Overwrite-policy refusal (W8): the VFS reports an existing target
        // with ErrorCode::AlreadyExists — surface it as 409, not a 500.
        if (commit_res.error().code == ErrorCode::AlreadyExists) {
            return json_error(409, "ALREADY_EXISTS", commit_res.error().message, true);
        }
        return json_error(500, "COMMIT_FAILED", commit_res.error().message, true);
    }

    stats_.uploads.fetch_add(1, std::memory_order_relaxed);
    stats_.bytes_in.fetch_add(req.content_length, std::memory_order_relaxed);
    logger_.log_security("UPLOAD", client_ip, dir + "/" + filename,
                         "stored " + format_bytes(req.content_length));

    HttpResponse res = json_ok("{\"ok\":true,\"name\":\"" + json_escape(filename) +
                                   "\",\"path\":\"" + json_escape(dir + "/" + filename) +
                                   "\",\"size\":" + std::to_string(req.content_length) + "}",
                               201);
    res.log_detail = "upload " + format_bytes(req.content_length);
    if (extra_leftover) res.close = true;
    return res;
}

HttpResponse Router::handle_mkdir(const HttpRequest& req,
                                  plat::sock_t client_fd,
                                  const RequestContext& ctx) {
    HttpResponse denied;
    if (!require_write(ctx, denied)) return denied;

    auto body_res = read_bounded_body(client_fd, req, 16384, 5000);
    if (!body_res) {
        return json_error(400, "BAD_BODY", "Unable to read request body", true);
    }
    const std::string_view body(reinterpret_cast<const char*>(body_res->data()), body_res->size());
    auto parsed = parse_flat_json_object(body);
    if (!parsed) {
        return json_error(400, "BAD_JSON", "Expected a JSON object");
    }

    std::string parent = "/";
    if (auto it = parsed->find("path"); it != parsed->end() && !it->second.empty()) {
        parent = it->second;
    }
    if (parent.empty() || parent.front() != '/') {
        return json_error(400, "BAD_PATH", "Directory path must start with '/'");
    }
    parent = trim_path(parent);

    auto name_it = parsed->find("name");
    if (name_it == parsed->end() || name_it->second.empty()) {
        return json_error(400, "NAME_REQUIRED", "Folder name is required");
    }

    auto result = vfs_.create_directory(parent, name_it->second);
    if (!result) {
        log_vfs_denial("", parent + "/" + name_it->second, result.error());
        return json_error(status_for_error(result.error().code),
                          mime_error_code(result.error().code),
                          result.error().message);
    }

    const std::string created = (parent == "/") ? ("/" + name_it->second)
                                                : (parent + "/" + name_it->second);
    HttpResponse res = json_ok("{\"ok\":true,\"path\":\"" + json_escape(created) + "\"}", 201);
    res.body_consumed = true;
    return res;
}

HttpResponse Router::handle_rename(const HttpRequest& req,
                                   plat::sock_t client_fd,
                                   const RequestContext& ctx) {
    HttpResponse denied;
    if (!require_write(ctx, denied)) return denied;

    auto body_res = read_bounded_body(client_fd, req, 16384, 5000);
    if (!body_res) {
        return json_error(400, "BAD_BODY", "Unable to read request body", true);
    }
    const std::string_view body(reinterpret_cast<const char*>(body_res->data()), body_res->size());
    auto parsed = parse_flat_json_object(body);
    if (!parsed) {
        return json_error(400, "BAD_JSON", "Expected a JSON object");
    }

    auto path_it = parsed->find("path");
    if (path_it == parsed->end() || path_it->second.empty()) {
        return json_error(400, "PATH_REQUIRED", "Path is required");
    }
    if (path_it->second.front() != '/') {
        return json_error(400, "BAD_PATH", "Path must start with '/'");
    }
    auto name_it = parsed->find("name");
    if (name_it == parsed->end() || name_it->second.empty()) {
        return json_error(400, "NAME_REQUIRED", "New name is required");
    }

    // W8: rename has NO overwrite parameter — an existing destination is a
    // hard 409. The VFS reports it as ErrorCode::AlreadyExists (renameat2
    // RENAME_NOREPLACE), which the generic mapping below turns into
    // 409 {"code":"ALREADY_EXISTS"}.
    auto result = vfs_.rename_entry(path_it->second, name_it->second);
    if (!result) {
        log_vfs_denial("", path_it->second, result.error());
        return json_error(status_for_error(result.error().code),
                          mime_error_code(result.error().code),
                          result.error().message);
    }

    HttpResponse res = json_ok("{\"ok\":true,\"path\":\"" + json_escape(path_it->second) +
                               "\",\"name\":\"" + json_escape(name_it->second) + "\"}");
    res.body_consumed = true;
    return res;
}

HttpResponse Router::handle_delete(const HttpRequest& req,
                                   std::string_view client_ip,
                                   const RequestContext& ctx) {
    HttpResponse denied;
    if (!require_write(ctx, denied)) return denied;

    auto path_opt = query_path(req, "");
    if (!path_opt) {
        return json_error(400, "BAD_PATH", "A path is required");
    }
    const auto params = parse_query_string(req.query);
    auto confirm_it = params.find("confirm");
    if (confirm_it == params.end() || confirm_it->second != "1") {
        return json_error(400, "CONFIRM_REQUIRED", "Deletion requires confirm=1");
    }

    auto del_res = vfs_.delete_entry(*path_opt);
    if (!del_res) {
        log_vfs_denial(client_ip, *path_opt, del_res.error());
        return json_error(status_for_error(del_res.error().code),
                          mime_error_code(del_res.error().code),
                          del_res.error().message);
    }
    logger_.log_security("DELETE", client_ip, *path_opt, "entry deleted");
    return json_ok("{\"ok\":true,\"path\":\"" + json_escape(*path_opt) + "\"}");
}

HttpResponse Router::handle_logs(const HttpRequest& req, const RequestContext& ctx) {
    const bool can_view = ctx.authenticated || cfg_.security_mode == SecurityMode::OpenRW;
    if (!can_view) {
        HttpResponse res = json_error(401, "UNAUTHORIZED", "Unlock the vault to view activity");
        res.set_header("WWW-Authenticate", "Bearer realm=\"aegislan\"");
        return res;
    }

    size_t limit = 100;
    const auto params = parse_query_string(req.query);
    if (auto it = params.find("limit"); it != params.end()) {
        try {
            const int parsed = std::stoi(it->second);
            if (parsed > 0) limit = static_cast<size_t>(std::min(parsed, 200));
        } catch (...) {
            limit = 100;
        }
    }

    const auto entries = logger_.recent_audit(limit);
    std::ostringstream oss;
    oss << "{\"ok\":true,\"entries\":[";
    for (size_t i = 0; i < entries.size(); ++i) {
        if (i != 0) oss << ',';
        const auto& entry = entries[i];
        oss << "{\"id\":" << entry.id
            << ",\"ts\":\"" << json_escape(entry.timestamp_iso)
            << "\",\"level\":\"" << level_name(entry.level)
            << "\",\"category\":\"" << json_escape(entry.category)
            << "\",\"ip\":\"" << json_escape(entry.client_ip)
            << "\",\"method\":\"" << json_escape(entry.method)
            << "\",\"status\":" << entry.status
            << ",\"path\":\"" << json_escape(entry.path)
            << "\",\"detail\":\"" << json_escape(entry.detail)
            << "\",\"latency_ms\":" << entry.latency_ms
            << ",\"bytes\":" << entry.bytes << '}';
    }
    oss << "]}";
    return json_ok(oss.str());
}

HttpResponse Router::handle_qr(const HttpRequest& req, const RequestContext& ctx) {
    (void)req;
    // v2.2.2: an authenticated viewer (the web UI after PIN unlock, cookie
    // or bearer) gets a real pairing QR — a fresh single-use ticket payload,
    // exactly like the terminal QR — so scanning it with the Android app
    // signs in automatically. Before this fix the web QR always encoded the
    // bare URL, the app treated it as a legacy code, and auto-login never
    // happened. An UNAUTHENTICATED request still gets the bare-URL QR:
    // pairing tickets are never minted for anonymous HTTP requests
    // (contracts §1 — a ticket is a PIN equivalent).
    std::string text = primary_url();
    if (ctx.authenticated) {
        if (auto payload = build_pair_payload()) {
            text = *payload;
        }
    }
    auto qr = QrCode::encode_text(text);
    if (!qr) {
        return json_error(500, "QR_FAILED", "Unable to render QR code");
    }
    HttpResponse res;
    res.status = 200;
    res.content_type = "image/svg+xml";
    res.body = qr->to_svg(3);
    res.set_header("Cache-Control", "no-store");
    return res;
}

HttpResponse Router::handle_asset(std::string_view path, const HttpRequest& req) {
    const web::Asset* asset = web::find(path);
    if (asset == nullptr) {
        return handle_not_found(req);
    }

    const std::string etag = "\"" + std::to_string(fnv1a(asset->body)) + "\"";
    if (auto inm = req.header("if-none-match")) {
        if (*inm == etag) {
            HttpResponse res;
            res.status = 304;
            res.omit_content_length = true;
            res.set_header("ETag", etag);
            res.set_header("Cache-Control", "no-cache");
            return res;
        }
    }

    HttpResponse res;
    res.status = 200;
    res.content_type = std::string(asset->content_type);
    res.body = std::string(asset->body);
    res.set_header("ETag", etag);
    res.set_header("Cache-Control", "no-cache");
    return res;
}

HttpResponse Router::handle_not_found(const HttpRequest& req) {
    if (req.path.starts_with("/api/")) {
        return json_error(404, "NOT_FOUND", "Not found");
    }
    const web::Asset* asset = web::find("/404.html");
    HttpResponse res;
    res.status = 404;
    res.content_type = "text/html; charset=utf-8";
    if (asset != nullptr) {
        res.body = std::string(asset->body);
    } else {
        res.body = "<!doctype html><title>Not found</title><h1>404</h1>";
    }
    res.set_header("Cache-Control", "no-store");
    return res;
}

}  // namespace aegislan
