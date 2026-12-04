#include "net_utils.hpp"

#include <arpa/inet.h>
#include <cerrno>
#include <cstring>
#include <ifaddrs.h>
#include <memory>
#include <net/if.h>
#include <netdb.h>
#include <netinet/in.h>
#include <netinet/tcp.h>
#include <poll.h>
#include <sys/socket.h>
#include <sys/time.h>
#include <unistd.h>

#if defined(__APPLE__)
// macOS lacks the Linux socket-type flags and MSG_NOSIGNAL: the flags are
// applied with fcntl after socket creation, and SIGPIPE is suppressed
// per-socket with SO_NOSIGPIPE (see plat::accept_cloexec).
#include <fcntl.h>
#ifndef SOCK_CLOEXEC
#define SOCK_CLOEXEC 0
#endif
#ifndef SOCK_NONBLOCK
#define SOCK_NONBLOCK 0
#endif
#ifndef MSG_NOSIGNAL
#define MSG_NOSIGNAL 0
#endif
#endif

namespace aegislan {

namespace {

struct IfAddrsDeleter {
    void operator()(struct ifaddrs* p) const noexcept {
        if (p != nullptr) {
            ::freeifaddrs(p);
        }
    }
};
using UniqueIfAddrs = std::unique_ptr<struct ifaddrs, IfAddrsDeleter>;

struct AddrInfoDeleter {
    void operator()(struct addrinfo* p) const noexcept {
        if (p != nullptr) {
            ::freeaddrinfo(p);
        }
    }
};
using UniqueAddrInfo = std::unique_ptr<struct addrinfo, AddrInfoDeleter>;

}  // namespace

std::vector<LanInterface> discover_lan_interfaces() {
    struct ifaddrs* raw_list = nullptr;
    if (::getifaddrs(&raw_list) != 0) {
        return {};
    }
    UniqueIfAddrs list(raw_list);

    std::vector<LanInterface> out;
    for (const struct ifaddrs* ifa = list.get(); ifa != nullptr; ifa = ifa->ifa_next) {
        if (ifa->ifa_addr == nullptr) continue;
        if ((ifa->ifa_flags & IFF_UP) == 0U) continue;
        if ((ifa->ifa_flags & IFF_LOOPBACK) != 0U) continue;
        if (ifa->ifa_addr->sa_family != AF_INET) continue;

        std::array<char, INET_ADDRSTRLEN> ip_buf{};
        const auto* sin = reinterpret_cast<const struct sockaddr_in*>(ifa->ifa_addr);
        if (::inet_ntop(AF_INET, &sin->sin_addr, ip_buf.data(), static_cast<socklen_t>(ip_buf.size())) == nullptr) {
            continue;
        }

        std::string bcast;
        if (ifa->ifa_broadaddr != nullptr && ifa->ifa_broadaddr->sa_family == AF_INET) {
            std::array<char, INET_ADDRSTRLEN> b_buf{};
            const auto* bsin = reinterpret_cast<const struct sockaddr_in*>(ifa->ifa_broadaddr);
            if (::inet_ntop(AF_INET, &bsin->sin_addr, b_buf.data(), static_cast<socklen_t>(b_buf.size())) != nullptr) {
                bcast = b_buf.data();
            }
        }

        out.push_back(LanInterface{
            .if_name = ifa->ifa_name != nullptr ? std::string(ifa->ifa_name) : "net",
            .ip = std::string(ip_buf.data()),
            .broadcast = std::move(bcast)});
    }
    return out;
}

std::optional<LanInterface> primary_lan_interface(const std::vector<LanInterface>& interfaces) {
    const LanInterface* best = nullptr;
    for (const auto& iface : interfaces) {
        if (iface.ip.starts_with("169.254.")) continue;
        if (iface.ip.starts_with("0.")) continue;
        if (best == nullptr) best = &iface;
        if (!iface.broadcast.empty()) {
            best = &iface;
            break;
        }
    }
    if (best == nullptr && !interfaces.empty()) {
        best = &interfaces.front();
    }
    if (best == nullptr) return std::nullopt;
    return *best;
}

std::string local_hostname() {
    std::array<char, 256> buf{};
    if (::gethostname(buf.data(), buf.size() - 1) == 0) {
        buf.back() = '\0';
        std::string h(buf.data());
        if (!h.empty()) return h;
    }
    return "aegislan-host";
}

Result<plat::SocketHandle> create_tcp_listener(std::string_view bind_host, uint16_t port) {
    struct addrinfo hints{};
    hints.ai_family = AF_UNSPEC;
    hints.ai_socktype = SOCK_STREAM;
    hints.ai_flags = AI_PASSIVE | AI_NUMERICHOST;

    const std::string host_str(bind_host);
    const std::string port_str = std::to_string(port);

    struct addrinfo* raw_res = nullptr;
    int gai_err = ::getaddrinfo(host_str.c_str(), port_str.c_str(), &hints, &raw_res);
    if (gai_err != 0) {
        // Retry without AI_NUMERICHOST if hostname was passed (e.g., localhost)
        hints.ai_flags = AI_PASSIVE;
        gai_err = ::getaddrinfo(host_str.c_str(), port_str.c_str(), &hints, &raw_res);
    }
    if (gai_err != 0 || raw_res == nullptr) {
        return make_error(ErrorCode::InvalidArgument,
                          std::string("Invalid bind host: ") + ::gai_strerror(gai_err));
    }
    UniqueAddrInfo res(raw_res);

    int last_errno = 0;
    for (const struct addrinfo* rp = res.get(); rp != nullptr; rp = rp->ai_next) {
        plat::SocketHandle fd(::socket(rp->ai_family,
                             rp->ai_socktype | SOCK_CLOEXEC | SOCK_NONBLOCK,
                             rp->ai_protocol));
        if (!fd.valid()) {
            last_errno = errno;
            continue;
        }
#if defined(__APPLE__)
        // SOCK_CLOEXEC / SOCK_NONBLOCK were no-ops above; apply them now.
        {
            const int fl = ::fcntl(fd.get(), F_GETFL, 0);
            if (fl >= 0) (void)::fcntl(fd.get(), F_SETFL, fl | O_NONBLOCK);
            const int df = ::fcntl(fd.get(), F_GETFD, 0);
            if (df >= 0) (void)::fcntl(fd.get(), F_SETFD, df | FD_CLOEXEC);
            const int yes = 1;
            (void)::setsockopt(fd.get(), SOL_SOCKET, SO_NOSIGPIPE, &yes, sizeof(yes));
        }
#endif
        const int yes = 1;
        ::setsockopt(fd.get(), SOL_SOCKET, SO_REUSEADDR, &yes, sizeof(yes));

        if (::bind(fd.get(), rp->ai_addr, rp->ai_addrlen) != 0) {
            last_errno = errno;
            continue;
        }
        if (::listen(fd.get(), SOMAXCONN) != 0) {
            last_errno = errno;
            continue;
        }
        return fd;
    }

    return make_error(ErrorCode::IoError,
                      std::string("Failed to bind/listen on ") + host_str + ":" + port_str +
                          " (" + std::strerror(last_errno) + ")");
}

bool configure_client_socket(plat::sock_t fd, int recv_timeout_sec, int send_timeout_sec) noexcept {
    struct timeval rtv{};
    rtv.tv_sec = recv_timeout_sec;
    rtv.tv_usec = 0;
    struct timeval stv{};
    stv.tv_sec = send_timeout_sec;
    stv.tv_usec = 0;

    const int nodelay = 1;
    (void)::setsockopt(fd, IPPROTO_TCP, TCP_NODELAY, &nodelay, sizeof(nodelay));
    const int r1 = ::setsockopt(fd, SOL_SOCKET, SO_RCVTIMEO, &rtv, sizeof(rtv));
    const int r2 = ::setsockopt(fd, SOL_SOCKET, SO_SNDTIMEO, &stv, sizeof(stv));
    return r1 == 0 && r2 == 0;
}

Result<size_t> recv_some_timeout(plat::sock_t fd, std::span<uint8_t> buf, int timeout_ms) {
    while (true) {
        struct pollfd pfd{};
        pfd.fd = fd;
        pfd.events = POLLIN;
        const int pr = ::poll(&pfd, 1, timeout_ms);
        if (pr == 0) {
            return make_error(ErrorCode::Timeout, "Socket read timed out");
        }
        if (pr < 0) {
            if (errno == EINTR) continue;
            return make_error(ErrorCode::IoError, std::string("poll failed: ") + std::strerror(errno));
        }

        const ssize_t n = ::recv(fd, buf.data(), buf.size(), 0);
        if (n > 0) {
            return static_cast<size_t>(n);
        }
        if (n == 0) {
            return size_t{0};
        }
        if (errno == EINTR) {
            continue;
        }
        if (errno == EAGAIN || errno == EWOULDBLOCK) {
            return make_error(ErrorCode::Timeout, "Socket recv timed out");
        }
        return make_error(ErrorCode::IoError, std::string("recv failed: ") + std::strerror(errno));
    }
}

Result<void> send_all(plat::sock_t fd, std::span<const uint8_t> data) {
    size_t sent = 0;
    while (sent < data.size()) {
        const ssize_t n = ::send(fd, data.data() + sent, data.size() - sent, MSG_NOSIGNAL);
        if (n > 0) {
            sent += static_cast<size_t>(n);
        } else if (n < 0 && errno == EINTR) {
            continue;
        } else if (n < 0 && (errno == EAGAIN || errno == EWOULDBLOCK)) {
            return make_error(ErrorCode::Timeout, "Socket send timed out");
        } else {
            return make_error(ErrorCode::IoError,
                              std::string("send failed: ") + std::strerror(errno));
        }
    }
    return {};
}

Result<void> send_all_str(plat::sock_t fd, std::string_view text) {
    return send_all(fd, std::span<const uint8_t>(
                            reinterpret_cast<const uint8_t*>(text.data()), text.size()));
}

}  // namespace aegislan
