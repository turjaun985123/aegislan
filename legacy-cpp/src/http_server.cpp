#include "http_server.hpp"

#include <algorithm>
#include <array>
#include <cerrno>
#include <chrono>
#include <cstring>
#include <ctime>
#include <sstream>
#if !defined(_WIN32)
#include <fcntl.h>
#include <netdb.h>
#include <netinet/in.h>
#include <poll.h>
#include <sys/socket.h>
#include <unistd.h>
#endif

#include "plat_compat.hpp"

#if !defined(MSG_NOSIGNAL)
// macOS and Windows have no MSG_NOSIGNAL; on macOS SIGPIPE is suppressed
// per-socket with SO_NOSIGPIPE (set on accept in plat::accept_cloexec),
// and Windows sockets never raise SIGPIPE at all.
#define MSG_NOSIGNAL 0
#endif

namespace aegislan {

namespace {

[[nodiscard]] std::string http_date_now() {
    const std::time_t now = std::time(nullptr);
    std::tm tm{};
    plat::gmtime_safe(now, tm);
    std::array<char, 40> buf{};
    std::strftime(buf.data(), buf.size(), "%a, %d %b %Y %H:%M:%S GMT", &tm);
    return std::string(buf.data());
}

[[nodiscard]] std::string sanitize_header_value(std::string_view value) {
    std::string out;
    out.reserve(value.size());
    for (const char ch : value) {
        if (ch == '\r' || ch == '\n') {
            out.push_back(' ');
        } else {
            out.push_back(ch);
        }
    }
    return out;
}

[[nodiscard]] std::string peer_ip(plat::sock_t fd) {
    sockaddr_storage addr{};
#if defined(_WIN32)
    int len = sizeof(addr);
#else
    socklen_t len = sizeof(addr);
#endif
    if (::getpeername(fd, reinterpret_cast<sockaddr*>(&addr), &len) != 0) {
        return "unknown";
    }
    std::array<char, NI_MAXHOST> host{};
    if (::getnameinfo(reinterpret_cast<const sockaddr*>(&addr), len, host.data(),
#if defined(_WIN32)
                      static_cast<DWORD>(host.size()),
#else
                      static_cast<socklen_t>(host.size()),
#endif
                      nullptr, 0, NI_NUMERICHOST) != 0) {
        return "unknown";
    }
    return std::string(host.data());
}

}  // namespace

HttpServer::HttpServer(const ServerConfig& cfg,
                       const SafeVfs& vfs,
                       AuthManager& auth,
                       Logger& logger,
                       std::vector<LanInterface> interfaces,
                       std::string hostname)
    : cfg_(cfg),
      logger_(logger),
      router_(cfg, vfs, auth, logger, stats_, std::move(interfaces), std::move(hostname)) {}

HttpServer::~HttpServer() {
    stop();
    shutdown_workers();
}

Result<void> HttpServer::start() {
    if (running_.load(std::memory_order_acquire)) {
        return make_error(ErrorCode::AlreadyExists, "Server is already running");
    }

    auto listener = create_tcp_listener(cfg_.bind_host, cfg_.port);
    if (!listener) return std::unexpected(listener.error());
    listener_ = std::move(*listener);

    if (!stop_channel_.create()) {
        return make_error(ErrorCode::IoError, "Unable to create the stop wake channel");
    }

    stopping_.store(false, std::memory_order_release);
    running_.store(true, std::memory_order_release);

    try {
        workers_.reserve(cfg_.worker_threads);
        for (size_t i = 0; i < cfg_.worker_threads; ++i) {
            workers_.emplace_back([this] { worker_loop(); });
        }
    } catch (const std::exception& ex) {
        running_.store(false, std::memory_order_release);
        shutdown_workers();
        return make_error(ErrorCode::InternalError,
                          std::string("Unable to start worker threads: ") + ex.what());
    }
    return {};
}

void HttpServer::stop() {
    running_.store(false, std::memory_order_release);
    stop_channel_.signal();
}

void HttpServer::run(int signal_fd) {
    if (!running_.load(std::memory_order_acquire)) return;
    accept_loop(signal_fd);
    running_.store(false, std::memory_order_release);
    shutdown_workers();
}

void HttpServer::enqueue(plat::sock_t fd, std::string ip) {
    {
        std::lock_guard lock(queue_mutex_);
        if (queue_.size() >= kMaxQueue) {
            // W8 (Seat 1 High): a full queue used to close the connection
            // silently, which clients read as a dropped server. Best-effort
            // raw 503 with Retry-After before closing; MSG_NOSIGNAL so this
            // write can never raise SIGPIPE, and all errors are ignored.
            static constexpr std::string_view kBusyBody =
                "{\"ok\":false,\"error\":\"Server busy, retry shortly\",\"code\":\"QUEUE_FULL\"}";
            std::string busy = "HTTP/1.1 503 Service Unavailable\r\n"
                               "Content-Type: application/json; charset=utf-8\r\n"
                               "Retry-After: 1\r\n"
                               "Content-Length: " +
                               std::to_string(kBusyBody.size()) +
                               "\r\nConnection: close\r\n\r\n";
            busy.append(kBusyBody);
            size_t sent = 0;
            while (sent < busy.size()) {
                const ssize_t n = ::send(fd, busy.data() + sent,
                                         static_cast<int>(busy.size() - sent), MSG_NOSIGNAL);
                if (n > 0) {
                    sent += static_cast<size_t>(n);
                    continue;
                }
                if (n < 0 && plat::sock_errno() == EINTR) continue;
                break;
            }
            plat::close_sock(fd);
            stats_.blocked.fetch_add(1, std::memory_order_relaxed);
            return;
        }
        queue_.push_back(PendingClient{fd, std::move(ip)});
    }
    queue_cv_.notify_one();
}

void HttpServer::accept_loop(int signal_fd) {
    // Poll set: [0] listener, [1] stop channel, [2] POSIX signalfd when
    // present. plat::poll_sockets hides poll(2) vs WSAPoll.
    std::array<plat::PollFd, 3> fds{};
    size_t count = 0;
    const size_t idx_listener = count;
    fds[count].fd = listener_.get();
    fds[count].want_read = true;
    ++count;
    const size_t idx_stop = count;
    fds[count].fd = stop_channel_.read_handle();
    fds[count].want_read = true;
    ++count;
    size_t idx_signal = count;  // == count when absent
    if (signal_fd >= 0) {
        idx_signal = count;
        fds[count].fd = static_cast<plat::sock_t>(signal_fd);
        fds[count].want_read = true;
        ++count;
    }

    uint64_t queue_full_reports = 0;
    while (running_.load(std::memory_order_acquire)) {
        for (size_t i = 0; i < count; ++i) {
            fds[i].readable = false;
            fds[i].error = false;
            fds[i].hangup = false;
        }
        const int ready = plat::poll_sockets(std::span<plat::PollFd>(fds.data(), count), 1000);
        if (ready < 0) {
            if (plat::sock_errno() == EINTR) continue;
            logger_.log(LogLevel::Error, "NET", "poll failed");
            break;
        }
        if (ready == 0) continue;

        if (idx_signal < count && fds[idx_signal].readable) {
#if !defined(_WIN32)
            uint64_t sig = 0;
            [[maybe_unused]] const ssize_t got = ::read(signal_fd, &sig, sizeof(sig));
#endif
            logger_.log(LogLevel::Info, "LIFE", "shutdown signal received");
            break;
        }
        if (fds[idx_stop].readable) {
            stop_channel_.drain();
            break;
        }

        if (fds[idx_listener].readable) {
            for (int i = 0; i < 32; ++i) {
                sockaddr_storage addr{};
#if defined(_WIN32)
                int addr_len = sizeof(addr);
#else
                socklen_t addr_len = sizeof(addr);
#endif
                const plat::sock_t client = plat::accept_cloexec(
                    listener_.get(), reinterpret_cast<sockaddr*>(&addr), &addr_len);
                if (client == plat::kInvalidSocket) {
                    const int err = plat::sock_errno();
                    if (err == EAGAIN || err == EWOULDBLOCK) break;
                    if (err == EINTR) continue;
                    if (err == EMFILE || err == ENFILE) {
                        ++queue_full_reports;
                        if (queue_full_reports % 100 == 1) {
                            logger_.log(LogLevel::Warn, "NET",
                                        "file descriptor limit reached; refusing connections");
                        }
                        break;
                    }
                    logger_.log(LogLevel::Warn, "NET", "accept failed");
                    break;
                }
                (void)configure_client_socket(client, 30, 30);
                enqueue(client, peer_ip(client));
            }
        }
        if (fds[idx_listener].error || fds[idx_listener].hangup) {
            logger_.log(LogLevel::Error, "NET", "listener became unavailable");
            break;
        }
    }
}

void HttpServer::shutdown_workers() {
    {
        std::lock_guard lock(queue_mutex_);
        stopping_.store(true, std::memory_order_release);
    }
    queue_cv_.notify_all();
    for (auto& worker : workers_) {
        if (worker.joinable()) worker.join();
    }
    workers_.clear();

    std::deque<PendingClient> remaining;
    {
        std::lock_guard lock(queue_mutex_);
        remaining.swap(queue_);
    }
    for (auto& client : remaining) {
        plat::close_sock(client.fd);
    }
}

void HttpServer::worker_loop() {
    while (true) {
        PendingClient client;
        {
            std::unique_lock lock(queue_mutex_);
            queue_cv_.wait(lock, [this] {
                return stopping_.load(std::memory_order_acquire) || !queue_.empty();
            });
            if (queue_.empty()) {
                if (stopping_.load(std::memory_order_acquire)) return;
                continue;
            }
            client = std::move(queue_.front());
            queue_.pop_front();
        }
        handle_connection(client.fd, client.ip);
        plat::close_sock(client.fd);
    }
}

bool HttpServer::discard_request_body(plat::sock_t client_fd, const HttpRequest& req) {
    if (!req.has_content_length || req.content_length == 0) return true;
    if (req.content_length > 1024 * 1024) return false;

    uint64_t remaining = req.content_length;
    if (req.leftover_body.size() > remaining) {
        return false;
    }
    remaining -= req.leftover_body.size();

    std::array<uint8_t, 8192> buffer{};
    while (remaining > 0) {
        const size_t want = static_cast<size_t>(std::min<uint64_t>(remaining, buffer.size()));
        auto recv_res = recv_some_timeout(client_fd, std::span<uint8_t>(buffer.data(), want), 5000);
        if (!recv_res || *recv_res == 0) return false;
        remaining -= *recv_res;
    }
    return true;
}

void HttpServer::handle_connection(plat::sock_t client_fd, std::string_view client_ip) {
    int served = 0;
    while (running_.load(std::memory_order_acquire) && served < 100) {
        auto head_res = read_http_request_head(client_fd, 5000);
        if (!head_res) {
            if (head_res.error().code == ErrorCode::BadRequest ||
                head_res.error().code == ErrorCode::PayloadTooLarge) {
                HttpResponse err;
                err.status = head_res.error().code == ErrorCode::PayloadTooLarge ? 413 : 400;
                err.content_type = "text/plain; charset=utf-8";
                err.body = "Bad request\n";
                err.close = true;
                (void)write_response(client_fd, err, false);
            }
            break;
        }
        if (!head_res->has_value()) {
            break;
        }

        HttpRequest req = std::move(**head_res);
        const bool pipelined_extra =
            (!req.has_content_length && !req.leftover_body.empty()) ||
            (req.has_content_length && req.leftover_body.size() > req.content_length);
        const auto started = std::chrono::steady_clock::now();
        HttpResponse res = router_.handle(req, client_fd, client_ip);
        res.head_only = (req.method == "HEAD");
        const bool keep_alive = req.keep_alive && !res.close && !pipelined_extra;
        const bool sent = write_response(client_fd, res, keep_alive);

        const double latency_ms =
            std::chrono::duration_cast<std::chrono::duration<double, std::milli>>(
                std::chrono::steady_clock::now() - started)
                .count();
        const uint64_t bytes = res.is_file ? res.file_length : res.body.size();
        LogLevel level = LogLevel::Info;
        if (res.status >= 500) level = LogLevel::Error;
        else if (res.status >= 400) level = LogLevel::Warn;
        logger_.log_http(level, client_ip, req.method, res.status, req.path, bytes,
                         latency_ms, res.log_detail);

        if (!sent || !keep_alive) break;

        if (req.has_content_length && req.content_length > 0 && !req.body_consumed) {
            if (!discard_request_body(client_fd, req)) break;
        }
        ++served;
    }
}

bool HttpServer::write_response(plat::sock_t client_fd, HttpResponse& res, bool keep_alive) {
    std::string header;
    header.reserve(1024);
    header.append("HTTP/1.1 ");
    header.append(std::to_string(res.status));
    header.push_back(' ');
    header.append(http_reason_phrase(res.status));
    header.append("\r\n");

    auto append_header = [&](std::string_view name, std::string_view value) {
        header.append(name);
        header.append(": ");
        header.append(sanitize_header_value(value));
        header.append("\r\n");
    };

    append_header("Date", http_date_now());
    append_header("Server", std::string(kAppName) + "/" + std::string(kAppVersion));

    if (!res.has_header("X-Content-Type-Options")) append_header("X-Content-Type-Options", "nosniff");
    if (!res.has_header("X-Frame-Options")) append_header("X-Frame-Options", "SAMEORIGIN");
    if (!res.has_header("Referrer-Policy")) append_header("Referrer-Policy", "no-referrer");
    if (!res.has_header("Permissions-Policy")) {
        append_header("Permissions-Policy", "camera=(), microphone=(), geolocation=(), usb=()");
    }
    if (!res.has_header("Cross-Origin-Resource-Policy")) {
        append_header("Cross-Origin-Resource-Policy", "same-origin");
    }
    if (!res.has_header("Cross-Origin-Opener-Policy")) {
        append_header("Cross-Origin-Opener-Policy", "same-origin");
    }
    if (!res.has_header("Content-Security-Policy")) {
        if (res.user_content) {
            append_header("Content-Security-Policy",
                          "default-src 'none'; style-src 'none'; script-src 'none'; "
                          "sandbox; frame-ancestors 'self'");
        } else {
            append_header("Content-Security-Policy",
                          "default-src 'self'; img-src 'self' data: blob:; "
                          "media-src 'self' blob:; style-src 'self'; script-src 'self'; "
                          "font-src 'self'; connect-src 'self'; object-src 'none'; "
                          "base-uri 'none'; frame-ancestors 'self'; form-action 'self'");
        }
    }
    if (!res.has_header("X-AegisLAN-Version")) {
        append_header("X-AegisLAN-Version", std::string(kAppVersion));
    }

    const bool body_forbidden = res.status == 204 || res.status == 304;
    if (!body_forbidden && !res.content_type.empty()) {
        append_header("Content-Type", res.content_type);
    }
    if (!res.omit_content_length && !body_forbidden) {
        const uint64_t length = res.is_file ? res.file_length : res.body.size();
        append_header("Content-Length", std::to_string(length));
    }
    if (!res.has_header("Cache-Control")) {
        append_header("Cache-Control", "no-store");
    }
    for (const auto& [name, value] : res.headers) {
        append_header(name, value);
    }
    append_header("Connection", keep_alive ? "keep-alive" : "close");
    header.append("\r\n");

    if (!send_all_str(client_fd, header)) {
        return false;
    }

    uint64_t sent_bytes = header.size();
    if (res.head_only || body_forbidden) {
        stats_.bytes_out.fetch_add(sent_bytes, std::memory_order_relaxed);
        return true;
    }

    if (res.is_file) {
        if (!res.file_fd.valid()) return false;
        // W8-5 download deadline: max(120 s, file_length at 32 KiB/s). The
        // budget is derived from the response's own length here (HttpResponse
        // lives in http_types.hpp, outside this seat's files), so in-memory
        // responses are unaffected. On expiry we stop sending and return
        // false, which closes the connection.
        static constexpr uint64_t kMinDownloadBytesPerSec = 32 * 1024;
        static constexpr int64_t kMinDownloadDeadlineSec = 120;
        const int64_t download_deadline_sec =
            std::max<int64_t>(kMinDownloadDeadlineSec,
                              static_cast<int64_t>((res.file_length + kMinDownloadBytesPerSec - 1) /
                                                   kMinDownloadBytesPerSec));
        const auto download_started = std::chrono::steady_clock::now();
        auto download_expired = [&]() {
            return std::chrono::duration_cast<std::chrono::seconds>(
                       std::chrono::steady_clock::now() - download_started)
                       .count() > download_deadline_sec;
        };
        uint64_t offset = res.file_offset;
        uint64_t remaining = res.file_length;
        while (remaining > 0) {
            if (download_expired()) return false;
            const size_t chunk = static_cast<size_t>(
                std::min<uint64_t>(remaining, 1ULL << 30));
            const ssize_t n = plat::send_file(client_fd, res.file_fd.get(), &offset, chunk);
            if (n > 0) {
                const size_t written = static_cast<size_t>(n);
                remaining -= written;
                sent_bytes += written;
                continue;
            }
            if (n < 0 && plat::sock_errno() == EINTR) continue;
            if (n < 0 && (plat::sock_errno() == EAGAIN || plat::sock_errno() == EWOULDBLOCK)) {
                return false;
            }
            return false;
        }
    } else if (!res.body.empty()) {
        if (!send_all_str(client_fd, res.body)) return false;
        sent_bytes += res.body.size();
    }

    stats_.bytes_out.fetch_add(sent_bytes, std::memory_order_relaxed);
    return true;
}

}  // namespace aegislan
