#pragma once

#include "config.hpp"
#include "plat_compat.hpp"
#include "logger.hpp"

#include <atomic>
#include <cstdint>
#include <string>
#include <thread>

namespace aegislan {

class DiscoveryService {
public:
    DiscoveryService(uint16_t discovery_port,
                     uint16_t http_port,
                     std::string server_ip,
                     std::string hostname,
                     std::string root_name,
                     SecurityMode security_mode,
                     std::string sid,
                     Logger& logger);
    ~DiscoveryService();

    DiscoveryService(const DiscoveryService&) = delete;
    DiscoveryService& operator=(const DiscoveryService&) = delete;

    [[nodiscard]] bool start();
    void stop();

private:
    void run_loop();

    plat::SocketHandle socket_;
    uint16_t discovery_port_;
    uint16_t http_port_;
    std::string server_ip_;
    std::string hostname_;
    std::string root_name_;
    SecurityMode security_mode_;
    std::string sid_;
    Logger& logger_;
    std::atomic<bool> running_{false};
    std::thread thread_;
};

}  // namespace aegislan
