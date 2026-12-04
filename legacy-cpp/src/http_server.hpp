#pragma once

#include "auth.hpp"
#include "config.hpp"
#include "http_types.hpp"
#include "logger.hpp"
#include "net_utils.hpp"
#include "plat_compat.hpp"
#include "router.hpp"
#include "safe_vfs.hpp"

#include <atomic>
#include <condition_variable>
#include <cstdint>
#include <deque>
#include <mutex>
#include <string>
#include <thread>
#include <vector>

namespace aegislan {

class HttpServer {
public:
    HttpServer(const ServerConfig& cfg,
               const SafeVfs& vfs,
               AuthManager& auth,
               Logger& logger,
               std::vector<LanInterface> interfaces,
               std::string hostname);

    HttpServer(const HttpServer&) = delete;
    HttpServer& operator=(const HttpServer&) = delete;

    ~HttpServer();

    [[nodiscard]] Result<void> start();
    // signal_fd is a POSIX signalfd on POSIX platforms; pass -1 elsewhere
    // (Windows shutdown arrives through stop(), driven by the console
    // control handler in main).
    void run(int signal_fd = -1);
    void stop();

    [[nodiscard]] uint16_t port() const noexcept { return cfg_.port; }
    [[nodiscard]] const ServerStats& stats() const noexcept { return stats_; }
    [[nodiscard]] const Router& router() const noexcept { return router_; }

private:
    struct PendingClient {
        plat::sock_t fd{plat::kInvalidSocket};
        std::string ip;
    };

    void accept_loop(int signal_fd);
    void worker_loop();
    void handle_connection(plat::sock_t client_fd, std::string_view client_ip);
    [[nodiscard]] bool write_response(plat::sock_t client_fd, HttpResponse& res, bool keep_alive);
    [[nodiscard]] bool discard_request_body(plat::sock_t client_fd, const HttpRequest& req);
    void enqueue(plat::sock_t fd, std::string ip);
    void shutdown_workers();

    const ServerConfig& cfg_;
    Logger& logger_;
    ServerStats stats_;
    Router router_;

    plat::SocketHandle listener_;
    plat::WakeChannel stop_channel_;
    std::atomic<bool> running_{false};
    std::atomic<bool> stopping_{false};

    mutable std::mutex queue_mutex_;
    std::condition_variable queue_cv_;
    std::deque<PendingClient> queue_;
    static constexpr size_t kMaxQueue = 256;

    std::vector<std::thread> workers_;
};

}  // namespace aegislan
