#pragma once

#include "config.hpp"
#include "safe_types.hpp"

#include <chrono>
#include <cstdint>
#include <mutex>
#include <optional>
#include <string>
#include <string_view>
#include <unordered_map>

namespace aegislan {

struct AuthResult {
    bool ok{false};
    bool rate_limited{false};
    int retry_after_sec{0};
    std::string token;
    int64_t expires_in_sec{86400};
};

class AuthManager {
public:
    AuthManager(SecurityMode mode, std::optional<std::string> custom_pin);

    [[nodiscard]] SecurityMode mode() const noexcept { return mode_; }
    [[nodiscard]] const std::string& pin() const noexcept { return pin_; }
    [[nodiscard]] bool requires_read_auth() const noexcept { return mode_ == SecurityMode::Locked; }
    [[nodiscard]] bool write_allowed_by_mode() const noexcept { return mode_ != SecurityMode::ReadOnly; }
    [[nodiscard]] bool requires_write_auth() const noexcept {
        return mode_ == SecurityMode::Balanced || mode_ == SecurityMode::Locked;
    }

    [[nodiscard]] AuthResult authenticate(std::string_view client_ip, std::string_view submitted_pin);
    [[nodiscard]] bool validate_token(std::string_view token);
    void revoke_token(std::string_view token);

private:
    struct Session {
        std::string token;
        std::chrono::steady_clock::time_point expires_at;
        std::string client_ip;
    };

    struct FailState {
        int attempts{0};
        std::chrono::steady_clock::time_point window_start{};
        std::chrono::steady_clock::time_point blocked_until{};
    };

    static constexpr size_t kMaxSessions = 64;
    static constexpr size_t kMaxTrackedIps = 1024;
    static constexpr int kMaxAttemptsPerWindow = 5;
    static constexpr auto kWindowDuration = std::chrono::seconds(60);
    static constexpr auto kLockoutDuration = std::chrono::seconds(60);
    static constexpr auto kSessionTtl = std::chrono::hours(24);

    [[nodiscard]] static std::string generate_random_pin();
    [[nodiscard]] static std::string generate_session_token();
    void prune_expired_locked(std::chrono::steady_clock::time_point now);

    SecurityMode mode_;
    std::string pin_;
    mutable std::mutex mutex_;
    std::unordered_map<std::string, Session> sessions_;
    std::unordered_map<std::string, FailState> rate_limits_;
};

}  // namespace aegislan
