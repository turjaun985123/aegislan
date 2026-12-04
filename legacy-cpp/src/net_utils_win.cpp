// net_utils — Windows implementation (Winsock2 + IP Helper).
//
// Implements the same net_utils.hpp contract as the POSIX file:
//   * discover_lan_interfaces() via GetAdaptersAddresses (the getifaddrs
//     analogue); the broadcast address is derived from the unicast
//     address + OnLinkPrefixLength, and primary_lan_interface() below is
//     the same selection logic as POSIX, so the two platforms pick the
//     primary interface the same way.
//   * create_tcp_listener() over getaddrinfo + Winsock, non-blocking so
//     the accept loop's WSAPoll gate is what blocks.
//   * Timeout I/O via plat::poll_sockets (WSAPoll) + recv/send.

#include "net_utils.hpp"

#include <array>
#include <cstring>
#include <string>
#include <vector>

#include <iphlpapi.h>  // GetAdaptersAddresses

namespace aegislan {

namespace {

[[nodiscard]] bool wide_to_utf8_into(const wchar_t* in, std::string& out) {
    if (in == nullptr) return false;
    const int len = static_cast<int>(std::wcslen(in));
    const int need = ::WideCharToMultiByte(CP_UTF8, 0, in, len, nullptr, 0, nullptr, nullptr);
    if (need <= 0) return false;
    out.assign(static_cast<size_t>(need), '\0');
    return ::WideCharToMultiByte(CP_UTF8, 0, in, len, out.data(), need, nullptr, nullptr) == need;
}

[[nodiscard]] std::string ipv4_to_string(const sockaddr_in& sin) {
    char buf[INET_ADDRSTRLEN]{};
    if (::inet_ntop(AF_INET, const_cast<IN_ADDR*>(&sin.sin_addr), buf, sizeof(buf)) == nullptr) {
        return {};
    }
    return std::string(buf);
}

}  // namespace

std::vector<LanInterface> discover_lan_interfaces() {
    if (!plat::net_init()) return {};

    ULONG flags = GAA_FLAG_SKIP_ANYCAST | GAA_FLAG_SKIP_MULTICAST | GAA_FLAG_SKIP_DNS_SERVER;
    ULONG size = 16 * 1024;
    std::vector<uint8_t> buffer(size);
    ULONG rc = ERROR_BUFFER_OVERFLOW;
    for (int attempt = 0; attempt < 3 && rc == ERROR_BUFFER_OVERFLOW; ++attempt) {
        buffer.assign(size, 0);
        rc = ::GetAdaptersAddresses(AF_INET, flags, nullptr,
                                    reinterpret_cast<IP_ADAPTER_ADDRESSES*>(buffer.data()),
                                    &size);
    }
    if (rc != ERROR_SUCCESS) return {};

    std::vector<LanInterface> out;
    for (auto* adapter = reinterpret_cast<IP_ADAPTER_ADDRESSES*>(buffer.data());
         adapter != nullptr; adapter = adapter->Next) {
        if (adapter->OperStatus != IfOperStatusUp) continue;
        if (adapter->IfType == IF_TYPE_SOFTWARE_LOOPBACK) continue;

        std::string if_name;
        if (!wide_to_utf8_into(adapter->FriendlyName, if_name) || if_name.empty()) {
            if_name = adapter->AdapterName != nullptr ? adapter->AdapterName : "net";
        }
        for (auto* uni = adapter->FirstUnicastAddress; uni != nullptr; uni = uni->Next) {
            if (uni->Address.lpSockaddr == nullptr) continue;
            if (uni->Address.lpSockaddr->sa_family != AF_INET) continue;
            const auto* sin = reinterpret_cast<const sockaddr_in*>(uni->Address.lpSockaddr);
            const std::string ip = ipv4_to_string(*sin);
            if (ip.empty()) continue;

            // Broadcast = ip | ~netmask, with the netmask built from the
            // on-link prefix length — the GetAdaptersAddresses analogue of
            // ifa_broadaddr on POSIX.
            std::string bcast;
            const UINT8 prefix = uni->OnLinkPrefixLength;
            if (prefix <= 32) {
                const uint32_t mask = prefix == 0 ? 0u : (0xFFFFFFFFu << (32 - prefix));
                uint32_t addr_n = 0;
                std::memcpy(&addr_n, &sin->sin_addr, sizeof(addr_n));
                const uint32_t host = ::ntohl(addr_n);
                const uint32_t b = host | ~mask;
                sockaddr_in bsin{};
                const uint32_t b_n = ::htonl(b);
                std::memcpy(&bsin.sin_addr, &b_n, sizeof(b_n));
                bcast = ipv4_to_string(bsin);
            }
            out.push_back(LanInterface{.if_name = if_name, .ip = ip, .broadcast = std::move(bcast)});
        }
    }
    return out;
}

// Identical selection semantics to the POSIX implementation.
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
    if (!plat::net_init()) return "aegislan-host";
    std::array<char, 256> buf{};
    if (::gethostname(buf.data(), static_cast<int>(buf.size()) - 1) == 0) {
        buf.back() = '\0';
        std::string h(buf.data());
        if (!h.empty()) return h;
    }
    return "aegislan-host";
}

Result<plat::SocketHandle> create_tcp_listener(std::string_view bind_host, uint16_t port) {
    if (!plat::net_init()) {
        return make_error(ErrorCode::IoError, "Winsock initialisation failed");
    }
    struct addrinfo hints{};
    hints.ai_family = AF_UNSPEC;
    hints.ai_socktype = SOCK_STREAM;
    hints.ai_flags = AI_PASSIVE | AI_NUMERICHOST;

    const std::string host_str(bind_host);
    const std::string port_str = std::to_string(port);

    struct addrinfo* raw_res = nullptr;
    int gai_err = ::getaddrinfo(host_str.c_str(), port_str.c_str(), &hints, &raw_res);
    if (gai_err != 0) {
        hints.ai_flags = AI_PASSIVE;
        gai_err = ::getaddrinfo(host_str.c_str(), port_str.c_str(), &hints, &raw_res);
    }
    if (gai_err != 0 || raw_res == nullptr) {
        return make_error(ErrorCode::InvalidArgument,
                          std::string("Invalid bind host: ") + ::gai_strerror(gai_err));
    }
    struct AddrInfoFree {
        void operator()(struct addrinfo* p) const noexcept {
            if (p != nullptr) ::freeaddrinfo(p);
        }
    };
    std::unique_ptr<struct addrinfo, AddrInfoFree> res(raw_res);

    int last_err = 0;
    for (const struct addrinfo* rp = res.get(); rp != nullptr; rp = rp->ai_next) {
        plat::SocketHandle fd(::socket(rp->ai_family, rp->ai_socktype, rp->ai_protocol));
        if (!fd.valid()) {
            last_err = plat::sock_errno();
            continue;
        }
        const char yes = 1;
        (void)::setsockopt(fd.get(), SOL_SOCKET, SO_REUSEADDR, &yes, sizeof(yes));
        // Non-blocking listener: the accept loop polls before accepting,
        // mirroring SOCK_NONBLOCK on POSIX.
        u_long nb = 1;
        (void)::ioctlsocket(fd.get(), FIONBIO, &nb);

        if (::bind(fd.get(), rp->ai_addr, static_cast<int>(rp->ai_addrlen)) != 0) {
            last_err = plat::sock_errno();
            continue;
        }
        if (::listen(fd.get(), SOMAXCONN) != 0) {
            last_err = plat::sock_errno();
            continue;
        }
        return fd;
    }
    return make_error(ErrorCode::IoError,
                      std::string("Failed to bind/listen on ") + host_str + ":" + port_str +
                          " (winsock error " + std::to_string(last_err) + ")");
}

bool configure_client_socket(plat::sock_t fd, int recv_timeout_sec, int send_timeout_sec) noexcept {
    const int nodelay = 1;
    (void)::setsockopt(fd, IPPROTO_TCP, TCP_NODELAY,
                       reinterpret_cast<const char*>(&nodelay), sizeof(nodelay));
    const DWORD rto = static_cast<DWORD>(recv_timeout_sec) * 1000;
    const DWORD sto = static_cast<DWORD>(send_timeout_sec) * 1000;
    const int r1 = ::setsockopt(fd, SOL_SOCKET, SO_RCVTIMEO,
                                reinterpret_cast<const char*>(&rto), sizeof(rto));
    const int r2 = ::setsockopt(fd, SOL_SOCKET, SO_SNDTIMEO,
                                reinterpret_cast<const char*>(&sto), sizeof(sto));
    return r1 == 0 && r2 == 0;
}

Result<size_t> recv_some_timeout(plat::sock_t fd, std::span<uint8_t> buf, int timeout_ms) {
    while (true) {
        plat::PollFd pfd{};
        pfd.fd = fd;
        pfd.want_read = true;
        const int pr = plat::poll_sockets(std::span<plat::PollFd>(&pfd, 1), timeout_ms);
        if (pr == 0) {
            return make_error(ErrorCode::Timeout, "Socket read timed out");
        }
        if (pr < 0) {
            if (plat::sock_errno() == EINTR) continue;
            return make_error(ErrorCode::IoError, "WSAPoll failed");
        }
        const int n = ::recv(fd, reinterpret_cast<char*>(buf.data()),
                             static_cast<int>(buf.size()), 0);
        if (n > 0) {
            return static_cast<size_t>(n);
        }
        if (n == 0) {
            return size_t{0};
        }
        const int err = plat::sock_errno();
        if (err == EINTR) continue;
        if (err == EWOULDBLOCK) {
            return make_error(ErrorCode::Timeout, "Socket recv timed out");
        }
        return make_error(ErrorCode::IoError,
                          std::string("recv failed (winsock error ") +
                              std::to_string(::WSAGetLastError()) + ")");
    }
}

Result<void> send_all(plat::sock_t fd, std::span<const uint8_t> data) {
    size_t sent = 0;
    while (sent < data.size()) {
        const int n = ::send(fd, reinterpret_cast<const char*>(data.data() + sent),
                             static_cast<int>(data.size() - sent), 0);
        if (n > 0) {
            sent += static_cast<size_t>(n);
        } else {
            const int err = plat::sock_errno();
            if (err == EINTR) continue;
            if (err == EWOULDBLOCK) {
                return make_error(ErrorCode::Timeout, "Socket send timed out");
            }
            return make_error(ErrorCode::IoError,
                              std::string("send failed (winsock error ") +
                                  std::to_string(::WSAGetLastError()) + ")");
        }
    }
    return {};
}

Result<void> send_all_str(plat::sock_t fd, std::string_view text) {
    return send_all(fd, std::span<const uint8_t>(
                            reinterpret_cast<const uint8_t*>(text.data()), text.size()));
}

}  // namespace aegislan
