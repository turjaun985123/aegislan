#pragma once

#include "config.hpp"
#include "safe_types.hpp"

#include <array>
#include <chrono>
#include <cstdint>
#include <functional>
#include <mutex>
#include <optional>
#include <string>
#include <string_view>
#include <unordered_map>

namespace aegislan {

struct AuthResult {
    bool ok{false};
    bool rate_limited{false};
    bool internal_error{false};
    int retry_after_sec{0};
    std::string token;
    // Must match AuthManager::session_ttl_sec() (24h) — AuthResult is defined
    // before AuthManager in this header, so it cannot call the accessor here.
    // AuthManager::session_ttl_sec() is the authoritative single source.
    int64_t expires_in_sec{86400};
};

class AuthManager {
public:
    AuthManager(SecurityMode mode, std::optional<std::string> custom_pin);

    [[nodiscard]] SecurityMode mode() const noexcept { return mode_; }
    [[nodiscard]] const std::string& pin() const noexcept { return pin_; }
    // Authoritative session TTL (single source): derived from kSessionTtl.
    [[nodiscard]] static constexpr int64_t session_ttl_sec() noexcept {
        return std::chrono::duration_cast<std::chrono::seconds>(kSessionTtl).count();
    }
    // False when startup entropy acquisition failed (CSPRNG self-test, server
    // secret, or PIN generation). main.cpp must refuse to start in that case;
    // authenticate()/redeem_pairing_ticket() fail closed with internal_error.
    [[nodiscard]] bool entropy_ok() const noexcept { return entropy_ok_; }
    [[nodiscard]] bool requires_read_auth() const noexcept { return mode_ == SecurityMode::Locked; }
    [[nodiscard]] bool write_allowed_by_mode() const noexcept { return mode_ != SecurityMode::ReadOnly; }
    [[nodiscard]] bool requires_write_auth() const noexcept {
        return mode_ == SecurityMode::Balanced || mode_ == SecurityMode::Locked;
    }

    [[nodiscard]] AuthResult authenticate(std::string_view client_ip, std::string_view submitted_pin);
    [[nodiscard]] bool validate_token(std::string_view token);
    void revoke_token(std::string_view token);

    // Pairing tickets (contract §1): single-use, 300 s TTL, max 4 live.
    // Returns nullopt on CSPRNG failure. Only the server itself mints tickets
    // (terminal QR / authenticated "pair a device" surface) — never an
    // unauthenticated HTTP request.
    [[nodiscard]] std::optional<std::string> mint_pairing_ticket();
    // Consumes a live ticket on the first matching redemption attempt
    // (success or failure) before issuing a session. Unknown/expired/consumed
    // tickets are indistinguishable: ok=false with no internal_error.
    [[nodiscard]] AuthResult redeem_pairing_ticket(std::string_view client_ip, std::string_view ticket);

    // TEST-ONLY seam: when set, every CSPRNG call in auth.cpp routes through
    // the supplied function instead of csprng_bytes (pass nullptr to restore).
    // Exists so tests can force entropy failure; never use in production.
    static void set_csprng_for_test(std::function<bool(std::span<uint8_t>)> fn);

private:
    struct Session {
        std::chrono::steady_clock::time_point expires_at;
        std::string client_ip;
    };

    struct PairingTicket {
        std::chrono::steady_clock::time_point expires_at;
        uint64_t sequence{0};  // mint order, for oldest-first eviction
    };

    struct FailState {
        int attempts{0};
        std::chrono::steady_clock::time_point window_start{};
        std::chrono::steady_clock::time_point blocked_until{};
    };

    static constexpr size_t kMaxSessions = 64;
    static constexpr size_t kMaxTrackedIps = 1024;
    static constexpr size_t kMaxLiveTickets = 4;
    static constexpr int kMaxAttemptsPerWindow = 5;
    static constexpr auto kWindowDuration = std::chrono::seconds(60);
    static constexpr auto kLockoutDuration = std::chrono::seconds(60);
    static constexpr auto kSessionTtl = std::chrono::hours(24);
    static constexpr auto kTicketTtl = std::chrono::seconds(300);

    // Single CSPRNG entry point for auth.cpp; routes through the test seam.
    [[nodiscard]] static bool csprng_fill(std::span<uint8_t> out) noexcept;
    [[nodiscard]] static std::optional<std::string> generate_random_pin();
    [[nodiscard]] static std::optional<std::string> generate_session_token();
    // Shared session issuance for authenticate() and redeem_pairing_ticket().
    // Caller must hold mutex_. On token-generation failure returns
    // internal_error and stores NO session.
    [[nodiscard]] AuthResult issue_session_locked(const std::string& client_ip,
                                                  std::chrono::steady_clock::time_point now);
    void prune_expired_locked(std::chrono::steady_clock::time_point now);

    static std::function<bool(std::span<uint8_t>)> csprng_for_test_;

    SecurityMode mode_;
    std::string pin_;
    bool entropy_ok_{true};
    std::array<uint8_t, 32> server_secret_{};
    uint64_t next_ticket_sequence_{0};
    mutable std::mutex mutex_;
    // Sessions are keyed by SHA-256 hex of the raw token; the raw token is
    // never stored server-side.
    std::unordered_map<std::string, Session> sessions_;
    // Tickets are keyed by SHA-256 hex of (server_secret_ || ticket string);
    // the raw ticket is never stored or logged.
    std::unordered_map<std::string, PairingTicket> tickets_;
    std::unordered_map<std::string, FailState> rate_limits_;
    std::unordered_map<std::string, FailState> ticket_rate_limits_;
};

}  // namespace aegislan
