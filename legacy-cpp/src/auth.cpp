#include "auth.hpp"

#include <algorithm>
#include <array>
#include <cstdio>
#include <utility>

namespace aegislan {

std::function<bool(std::span<uint8_t>)> AuthManager::csprng_for_test_{};

void AuthManager::set_csprng_for_test(std::function<bool(std::span<uint8_t>)> fn) {
    csprng_for_test_ = std::move(fn);
}

bool AuthManager::csprng_fill(std::span<uint8_t> out) noexcept {
    if (csprng_for_test_) {
        return csprng_for_test_(out);
    }
    return csprng_bytes(out);
}

AuthManager::AuthManager(SecurityMode mode, std::optional<std::string> custom_pin) : mode_(mode) {
    // Startup CSPRNG self-test: one 32-byte draw. Fail closed — if entropy is
    // unavailable, entropy_ok_ stays false, no usable PIN/secret exists, and
    // main.cpp refuses to start.
    std::array<uint8_t, 32> self_test{};
    if (!csprng_fill(self_test)) {
        entropy_ok_ = false;
    }
    // In-memory-only secret keying the pairing-ticket hashes (contract §1).
    if (!csprng_fill(server_secret_)) {
        entropy_ok_ = false;
    }
    if (custom_pin.has_value()) {
        pin_ = std::move(*custom_pin);
    } else if (std::optional<std::string> generated = generate_random_pin()) {
        pin_ = std::move(*generated);
    } else {
        // PIN generation failed: pin_ stays empty and authenticate() will
        // always fail with internal_error while entropy_ok() is false.
        pin_.clear();
        entropy_ok_ = false;
    }
}

std::optional<std::string> AuthManager::generate_random_pin() {
    // Rejection sampling from 32-bit CSPRNG to avoid modulo bias on 000000..999999.
    // Only an in-range rejection-sampled value may be returned; after 32 failed
    // attempts this fails closed with nullopt (no fallback value of any kind).
    constexpr uint32_t kRange = 1000000U;
    constexpr uint32_t kLimit = (0xFFFFFFFFU / kRange) * kRange;
    for (int attempt = 0; attempt < 32; ++attempt) {
        std::array<uint8_t, 4> buf{};
        if (!csprng_fill(buf)) {
            continue;
        }
        const uint32_t val = (static_cast<uint32_t>(buf[0]) << 24U) |
                             (static_cast<uint32_t>(buf[1]) << 16U) |
                             (static_cast<uint32_t>(buf[2]) << 8U) |
                             static_cast<uint32_t>(buf[3]);
        if (val < kLimit) {
            std::array<char, 8> out{};
            std::snprintf(out.data(), out.size(), "%06u", val % kRange);
            return std::string(out.data());
        }
    }
    return std::nullopt;
}

std::optional<std::string> AuthManager::generate_session_token() {
    // Fail closed: on CSPRNG failure there is NO token. (The previous
    // steady_clock-derived fallback has been deleted entirely.)
    std::array<uint8_t, 32> raw{};
    if (!csprng_fill(raw)) {
        return std::nullopt;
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
    for (auto it = tickets_.begin(); it != tickets_.end();) {
        if (it->second.expires_at <= now) {
            it = tickets_.erase(it);
        } else {
            ++it;
        }
    }
    // Seat 2 finding N1: never evict a rate-limit entry whose lockout is
    // still active (blocked_until > now) — that would silently lift the
    // lockout. Only non-blocked stale entries are evicted; if the map is
    // still over cap afterwards, it stays over cap.
    const auto prune_rate_limits = [now](std::unordered_map<std::string, FailState>& map) {
        if (map.size() <= kMaxTrackedIps) {
            return;
        }
        for (auto it = map.begin(); it != map.end();) {
            if (it->second.blocked_until <= now &&
                (now - it->second.window_start) > kWindowDuration) {
                it = map.erase(it);
            } else {
                ++it;
            }
        }
    };
    prune_rate_limits(rate_limits_);
    prune_rate_limits(ticket_rate_limits_);
}

AuthResult AuthManager::issue_session_locked(const std::string& client_ip,
                                             std::chrono::steady_clock::time_point now) {
    if (sessions_.size() >= kMaxSessions) {
        // Evict earliest-expiring session
        auto oldest = std::min_element(
            sessions_.begin(), sessions_.end(),
            [](const auto& a, const auto& b) { return a.second.expires_at < b.second.expires_at; });
        if (oldest != sessions_.end()) {
            sessions_.erase(oldest);
        }
    }

    std::optional<std::string> token = generate_session_token();
    if (!token.has_value()) {
        // CSPRNG failure: store NO session; the router maps this to
        // 503 AUTH_UNAVAILABLE.
        return AuthResult{.ok = false, .internal_error = true, .token = {}, .expires_in_sec = 0};
    }
    // Sessions are hash-keyed: only SHA-256(token) is stored.
    const std::string key = sha256_hex(*token);
    const auto [it, inserted] = sessions_.emplace(
        key, Session{.expires_at = now + kSessionTtl, .client_ip = client_ip});
    if (!inserted) {
        return AuthResult{.ok = false, .internal_error = true, .token = {}, .expires_in_sec = 0};
    }
    return AuthResult{
        .ok = true,
        .rate_limited = false,
        .token = std::move(*token),
        .expires_in_sec = std::chrono::duration_cast<std::chrono::seconds>(kSessionTtl).count()};
}

AuthResult AuthManager::authenticate(std::string_view client_ip, std::string_view submitted_pin) {
    const auto now = std::chrono::steady_clock::now();
    std::lock_guard lock(mutex_);
    prune_expired_locked(now);

    if (!entropy_ok_) {
        return AuthResult{.ok = false, .internal_error = true, .token = {}, .expires_in_sec = 0};
    }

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

    return issue_session_locked(ip_key, now);
}

bool AuthManager::validate_token(std::string_view token) {
    if (token.size() != 64U) {
        return false;
    }
    const auto now = std::chrono::steady_clock::now();
    std::lock_guard lock(mutex_);
    prune_expired_locked(now);

    // Hash the presented token, then scan all session keys in constant time
    // per comparison (full scan, no early break).
    const std::string key = sha256_hex(token);
    bool matched = false;
    for (const auto& [stored_key, sess] : sessions_) {
        if (ct_equal(key, stored_key) && sess.expires_at > now) {
            matched = true;
        }
    }
    return matched;
}

void AuthManager::revoke_token(std::string_view token) {
    if (token.empty()) return;
    const std::string key = sha256_hex(token);
    std::lock_guard lock(mutex_);
    for (auto it = sessions_.begin(); it != sessions_.end(); ++it) {
        if (ct_equal(key, it->first)) {
            sessions_.erase(it);
            return;
        }
    }
}

std::optional<std::string> AuthManager::mint_pairing_ticket() {
    const auto now = std::chrono::steady_clock::now();
    std::lock_guard lock(mutex_);
    prune_expired_locked(now);

    if (!entropy_ok_) {
        return std::nullopt;
    }

    std::array<uint8_t, 16> raw{};
    if (!csprng_fill(raw)) {
        return std::nullopt;
    }
    // 16 CSPRNG bytes -> 22-char base64url (no padding).
    std::string ticket = base64url_encode(raw);

    // Store only SHA-256(server_secret_ || ticket); the raw ticket is never
    // stored and never logged.
    std::string material;
    material.reserve(server_secret_.size() + ticket.size());
    material.append(reinterpret_cast<const char*>(server_secret_.data()), server_secret_.size());
    material.append(ticket);
    const std::string key = sha256_hex(material);

    // Max 4 live tickets: minting beyond the cap evicts the oldest.
    while (tickets_.size() >= kMaxLiveTickets) {
        auto oldest = std::min_element(
            tickets_.begin(), tickets_.end(),
            [](const auto& a, const auto& b) { return a.second.sequence < b.second.sequence; });
        if (oldest == tickets_.end()) {
            break;
        }
        tickets_.erase(oldest);
    }

    const auto [it, inserted] = tickets_.emplace(
        key, PairingTicket{.expires_at = now + kTicketTtl, .sequence = next_ticket_sequence_});
    if (!inserted) {
        return std::nullopt;
    }
    ++next_ticket_sequence_;
    return ticket;
}

AuthResult AuthManager::redeem_pairing_ticket(std::string_view client_ip, std::string_view ticket) {
    const auto now = std::chrono::steady_clock::now();
    std::lock_guard lock(mutex_);
    prune_expired_locked(now);

    if (!entropy_ok_) {
        return AuthResult{.ok = false, .internal_error = true, .token = {}, .expires_in_sec = 0};
    }

    const std::string ip_key(client_ip);
    // Dedicated ticket rate limiter, independent of the PIN limiter
    // (same constants: 5 fails / 60 s -> 60 s lockout).
    auto& rl = ticket_rate_limits_[ip_key];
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

    const auto record_failure = [&]() {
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
        // Unknown/expired/consumed tickets are indistinguishable.
        return AuthResult{.ok = false, .rate_limited = false, .retry_after_sec = 0, .token = {}, .expires_in_sec = 0};
    };

    // Hash the presented ticket and compare against stored keys with a
    // constant-time full scan (no early break). Neither the ticket nor its
    // hash is ever logged.
    std::string material;
    material.reserve(server_secret_.size() + ticket.size());
    material.append(reinterpret_cast<const char*>(server_secret_.data()), server_secret_.size());
    material.append(ticket);
    const std::string key = sha256_hex(material);

    auto matched = tickets_.end();
    for (auto it = tickets_.begin(); it != tickets_.end(); ++it) {
        if (ct_equal(key, it->first)) {
            matched = it;
        }
    }

    if (matched == tickets_.end()) {
        return record_failure();
    }

    // Single-use: the first redemption attempt that matches a live ticket
    // consumes it (erase before issuing, whatever happens next). An expired
    // match is likewise erased and fails generically.
    const bool live = matched->second.expires_at > now;
    tickets_.erase(matched);
    if (!live) {
        return record_failure();
    }

    // Successful redemption resets the ticket failure counter for this IP.
    rl.attempts = 0;
    rl.blocked_until = {};

    return issue_session_locked(ip_key, now);
}

}  // namespace aegislan
