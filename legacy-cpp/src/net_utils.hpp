#pragma once

#include "plat_compat.hpp"
#include "safe_types.hpp"

#include <cstdint>
#include <optional>
#include <span>
#include <string>
#include <string_view>
#include <vector>

namespace aegislan {

struct LanInterface {
    std::string if_name;
    std::string ip;
    std::string broadcast;
};

[[nodiscard]] std::vector<LanInterface> discover_lan_interfaces();
[[nodiscard]] std::optional<LanInterface> primary_lan_interface(
    const std::vector<LanInterface>& interfaces);
[[nodiscard]] std::string local_hostname();

[[nodiscard]] Result<plat::SocketHandle> create_tcp_listener(std::string_view bind_host,
                                                             uint16_t port);
[[nodiscard]] bool configure_client_socket(plat::sock_t fd, int recv_timeout_sec,
                                           int send_timeout_sec) noexcept;

// Waits up to timeout_ms for readable data, then reads once into buf.
// Returns 0 on clean EOF, >0 bytes read, or Error (Timeout / IoError).
[[nodiscard]] Result<size_t> recv_some_timeout(plat::sock_t fd, std::span<uint8_t> buf,
                                               int timeout_ms);
[[nodiscard]] Result<void> send_all(plat::sock_t fd, std::span<const uint8_t> data);
[[nodiscard]] Result<void> send_all_str(plat::sock_t fd, std::string_view text);

}  // namespace aegislan
