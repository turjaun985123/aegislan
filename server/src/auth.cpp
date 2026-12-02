#include "auth.hpp"

#include <algorithm>
#include <array>
#include <cstdio>

namespace aegislan {

AuthManager::AuthManager(SecurityMode mode, std::optional<std::string> custom_pin)
    : mode_(mode),
      pin_(custom_pin.has_value() ? std::move(*custom_pin) : generate_random_pin()) {}

std::string AuthManager::generate_random_pin() {
    // Rejection sampling from 32-bit CSPRNG to avoid modulo bias on 000000..999999.
    constexpr uint32_t kRange = 1000000U;
    constexpr uint32_t kLimit = (0xFFFFFFFFU / kRange) * kRange;
    uint32_t val = 0;
    for (int attempt = 0; attempt < 32; ++attempt) {
        std::array<uint8_t, 4> buf{};
        if (csprng_bytes(buf)) {
            val = (static_cast<uint32_t>(buf[0]) << 24U) |
                  (static_cast<uint32_t>(buf[1]) << 16U) |
                  (static_cast<uint32_t>(buf[2]) << 8U) |
                  static_cast<uint32_t>(buf[3]);
            if (val < kLimit) {
                val %= kRange;
                break;
            }
        }
        val %= kRange;
    }
    std::array<char, 8> out{};
    std::snprintf(out.data(), out.size(), "%06u", val);
    return std::string(out.data());
}

std::string AuthManager::generate_session_token() {
    std::array<uint8_t, 32> raw{};
    if (!csprng_bytes(raw)) {
        // Should never happen on Linux; fill monotonically with steady_clock entropy if CSPRNG fails.
        const auto now_ns = std::chrono::steady_clock::now().time_since_epoch().count();
        for (size_t i = 0; i < raw.size(); ++i) {
            raw[i] = static_cast<uint8_t>((now_ns >> ((i % 8U) * 8U)) ^ (i * 131U));
        }
    }
    return bytes_to_hex(raw);
}

void AuthManager::prune_expired_locked(std::chrono::steady_clock::time_point now) {
    for (auto it = sessions_.begin(); it != sessions_.end();) {
        if (it->second.expires_at <= now) {
            it = sessions_.erase(it);
        } else {
            ++it;
        }
    }
    if (rate_limits_.size() > kMaxTrackedIps) {
        for (auto it = rate_limits_.begin(); it != rate_limits_.end();) {
            if (it->second.blocked_until <= now &&
                (now - it->second.window_start) > kWindowDuration) {
                it = rate_limits_.erase(it);
            } else {
                ++it;
            }
        }
        while (rate_limits_.size() > kMaxTrackedIps) {
            rate_limits_.erase(rate_limits_.begin());
        }
    }
}

AuthResult AuthManager::authenticate(std::string_view client_ip, std::string_view submitted_pin) {
    const auto now = std::chrono::steady_clock::now();
    std::lock_guard lock(mutex_);
    prune_expired_locked(now);

    const std::string ip_key(client_ip);
    auto& rl = rate_limits_[ip_key];
    if (rl.blocked_until > now) {
        const auto rem = std::chrono::duration_cast<std::chrono::seconds>(rl.blocked_until - now).count();
        return AuthResult{
            .ok = false,
            .rate_limited = true,
            .retry_after_sec = static_cast<int>(std::max<int64_t>(1, rem)),
            .token = {},
            .expires_in_sec = 0};
    }

    if (rl.window_start == std::chrono::steady_clock::time_point{} ||
        (now - rl.window_start) > kWindowDuration) {
        rl.window_start = now;
        rl.attempts = 0;
    }

    if (!ct_equal(submitted_pin, pin_)) {
        ++rl.attempts;
        if (rl.attempts >= kMaxAttemptsPerWindow) {
            rl.blocked_until = now + kLockoutDuration;
            return AuthResult{
                .ok = false,
                .rate_limited = true,
                .retry_after_sec = static_cast<int>(kLockoutDuration.count()),
                .token = {},
                .expires_in_sec = 0};
        }
        return AuthResult{.ok = false, .rate_limited = false, .retry_after_sec = 0, .token = {}, .expires_in_sec = 0};
    }

    // Successful authentication resets failure counter for this IP
    rl.attempts = 0;
    rl.blocked_until = {};

    if (sessions_.size() >= kMaxSessions) {
        // Evict earliest-expiring session
        auto oldest = std::min_element(
            sessions_.begin(), sessions_.end(),
            [](const auto& a, const auto& b) { return a.second.expires_at < b.second.expires_at; });
        if (oldest != sessions_.end()) {
            sessions_.erase(oldest);
        }
    }

    std::string token = generate_session_token();
    sessions_.emplace(token, Session{
                                 .token = token,
                                 .expires_at = now + kSessionTtl,
                                 .client_ip = ip_key});
    return AuthResult{
        .ok = true,
        .rate_limited = false,
        .retry_after_sec = 0,
        .token = std::move(token),
        .expires_in_sec = std::chrono::duration_cast<std::chrono::seconds>(kSessionTtl).count()};
}

bool AuthManager::validate_token(std::string_view token) {
    if (token.size() != 64U) {
        return false;
    }
    const auto now = std::chrono::steady_clock::now();
    std::lock_guard lock(mutex_);
    prune_expired_locked(now);

    // Scan all sessions in constant time per token comparison
    bool matched = false;
    for (const auto& [key, sess] : sessions_) {
        if (ct_equal(token, key) && sess.expires_at > now) {
            matched = true;
        }
    }
    return matched;
}

void AuthManager::revoke_token(std::string_view token) {
    if (token.empty()) return;
    std::lock_guard lock(mutex_);
    for (auto it = sessions_.begin(); it != sessions_.end(); ++it) {
        if (ct_equal(token, it->first)) {
            sessions_.erase(it);
            return;
        }
    }
}

}  // namespace aegislan
