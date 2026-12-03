#include "discovery.hpp"

#include "plat_compat.hpp"

#include <array>
#include <chrono>
#include <cstring>
#include <sstream>
#if !defined(_WIN32)
#include <arpa/inet.h>
#include <netinet/in.h>
#include <poll.h>
#include <sys/socket.h>
#include <unistd.h>
#endif

#if defined(__APPLE__) && !defined(SOCK_CLOEXEC)
// macOS does not define SOCK_CLOEXEC; the discovery socket is process-lifetime
// and never survives an exec in practice, so 0 is a safe stand-in here.
#define SOCK_CLOEXEC 0
#endif

namespace aegislan {

namespace {
constexpr std::string_view kMagic = "AEGISLAN_DISCOVER_V1";
constexpr size_t kMaxReplyPerSecond = 40;
}  // namespace

DiscoveryService::DiscoveryService(uint16_t discovery_port,
                                   uint16_t http_port,
                                   std::string server_ip,
                                   std::string hostname,
                                   std::string root_name,
                                   SecurityMode security_mode,
                                   std::string sid,
                                   Logger& logger)
    : discovery_port_(discovery_port),
      http_port_(http_port),
      server_ip_(std::move(server_ip)),
      hostname_(std::move(hostname)),
      root_name_(std::move(root_name)),
      security_mode_(security_mode),
      sid_(std::move(sid)),
      logger_(logger) {}

DiscoveryService::~DiscoveryService() {
    stop();
}

bool DiscoveryService::start() {
    if (running_.load(std::memory_order_acquire)) return true;

    if (!plat::net_init()) {
        logger_.log(LogLevel::Warn, "DISC", "Unable to initialise networking");
        return false;
    }
    plat::SocketHandle sock(::socket(AF_INET, SOCK_DGRAM
#if !defined(_WIN32)
                                     | SOCK_CLOEXEC
#endif
                                     ,
                                     0));
    if (!sock.valid()) {
        logger_.log(LogLevel::Warn, "DISC", "Unable to create discovery socket");
        return false;
    }

    const int yes = 1;
#if defined(_WIN32)
    (void)::setsockopt(sock.get(), SOL_SOCKET, SO_REUSEADDR,
                       reinterpret_cast<const char*>(&yes), sizeof(yes));
    (void)::setsockopt(sock.get(), SOL_SOCKET, SO_BROADCAST,
                       reinterpret_cast<const char*>(&yes), sizeof(yes));
#else
    (void)::setsockopt(sock.get(), SOL_SOCKET, SO_REUSEADDR, &yes, sizeof(yes));
    (void)::setsockopt(sock.get(), SOL_SOCKET, SO_BROADCAST, &yes, sizeof(yes));
#endif

    sockaddr_in addr{};
    addr.sin_family = AF_INET;
    addr.sin_port = htons(discovery_port_);
    addr.sin_addr.s_addr = htonl(INADDR_ANY);
    if (::bind(sock.get(), reinterpret_cast<sockaddr*>(&addr), sizeof(addr)) != 0) {
        logger_.log(LogLevel::Warn, "DISC",
                    std::string("Discovery port ") + std::to_string(discovery_port_) +
                        " unavailable: " +
#if defined(_WIN32)
                        "winsock error " + std::to_string(::WSAGetLastError()));
#else
                        std::strerror(errno));
#endif
        return false;
    }

    socket_ = std::move(sock);
    running_.store(true, std::memory_order_release);
    try {
        thread_ = std::thread([this] { run_loop(); });
    } catch (const std::exception& ex) {
        running_.store(false, std::memory_order_release);
        logger_.log(LogLevel::Warn, "DISC",
                    std::string("Unable to start discovery thread: ") + ex.what());
        return false;
    }
    logger_.log(LogLevel::Debug, "DISC",
                "UDP discovery listening on 0.0.0.0:" + std::to_string(discovery_port_));
    return true;
}

void DiscoveryService::stop() {
    running_.store(false, std::memory_order_release);
    if (thread_.joinable()) thread_.join();
    socket_.reset();
}

void DiscoveryService::run_loop() {
    std::array<char, 512> buffer{};
    double tokens = static_cast<double>(kMaxReplyPerSecond);
    auto last = std::chrono::steady_clock::now();

    while (running_.load(std::memory_order_acquire)) {
        plat::PollFd pfd{};
        pfd.fd = socket_.get();
        pfd.want_read = true;
        const int ready = plat::poll_sockets(std::span<plat::PollFd>(&pfd, 1), 500);
        if (!running_.load(std::memory_order_acquire)) break;
        if (ready < 0) {
            if (plat::sock_errno() == EINTR) continue;
            break;
        }
        if (ready == 0) continue;

        sockaddr_in sender{};
#if defined(_WIN32)
        int sender_len = sizeof(sender);
        const int n = ::recvfrom(socket_.get(), buffer.data(),
                                 static_cast<int>(buffer.size()) - 1, 0,
                                 reinterpret_cast<sockaddr*>(&sender), &sender_len);
#else
        socklen_t sender_len = sizeof(sender);
        const ssize_t n = ::recvfrom(socket_.get(), buffer.data(), buffer.size() - 1, 0,
                                     reinterpret_cast<sockaddr*>(&sender), &sender_len);
#endif
        if (n <= 0) continue;
        std::string_view request(buffer.data(), static_cast<size_t>(n));
        while (!request.empty() &&
               (request.back() == '\n' || request.back() == '\r' || request.back() == ' ')) {
            request.remove_suffix(1);
        }
        if (request != kMagic) continue;

        const auto now = std::chrono::steady_clock::now();
        const double elapsed =
            std::chrono::duration_cast<std::chrono::duration<double>>(now - last).count();
        tokens = std::min(static_cast<double>(kMaxReplyPerSecond),
                          tokens + elapsed * static_cast<double>(kMaxReplyPerSecond));
        last = now;
        if (tokens < 1.0) continue;
        tokens -= 1.0;

        std::ostringstream json;
        json << "{\"service\":\"aegislan\""
             << ",\"version\":\"" << kAppVersion << "\""
             << ",\"hostname\":\"" << json_escape(hostname_) << "\""
             << ",\"root\":\"" << json_escape(root_name_) << "\""
             << ",\"sid\":\"" << json_escape(sid_) << "\""
             << ",\"port\":" << http_port_
             << ",\"mode\":\"" << security_mode_name(security_mode_) << "\""
             << ",\"requires_pin\":"
             << ((security_mode_ == SecurityMode::Balanced ||
                  security_mode_ == SecurityMode::Locked)
                     ? "true"
                     : "false")
             << ",\"url\":\"http://" << server_ip_ << ':' << http_port_ << "\"}";
        const std::string reply = json.str();

#if defined(_WIN32)
        (void)::sendto(socket_.get(), reply.data(), static_cast<int>(reply.size()), 0,
                       reinterpret_cast<const sockaddr*>(&sender), sender_len);
#else
        (void)::sendto(socket_.get(), reply.data(), reply.size(), 0,
                       reinterpret_cast<const sockaddr*>(&sender), sender_len);
#endif
    }
}

}  // namespace aegislan
