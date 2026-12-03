// AegisLAN auth unit tests — W2 Seat B, against the frozen W1 contracts
// (W1-CONTRACTS-FROZEN.md §1 pairing protocol v1, §2 fail-closed CSPRNG).
// No test framework: same hand-rolled CHECK harness and summary format as
// tests/test_core.cpp. Build: make test (builds and runs build/test_auth
// after build/aegislan_tests).
//
// API coded against (Seat A, parallel): AuthResult.internal_error,
// AuthManager::entropy_ok(), mint_pairing_ticket() -> std::optional<std::string>
// (22-char base64url), redeem_pairing_ticket(ip, ticket) -> AuthResult,
// hash-keyed sessions, and the static test seam
// AuthManager::set_csprng_for_test(std::function<bool(std::span<uint8_t>)>)
// consulted on every CSPRNG call inside auth.cpp (nullptr restores the real
// CSPRNG). The seam must be static: the fail-closed construction test sets it
// BEFORE any AuthManager exists.
//
// Ticket TTL expiry (300 s) is deliberately NOT tested here: no test may
// sleep 300 s. The live-ticket cap is covered behaviourally instead via the
// max-4-live eviction rule (minting a 5th ticket evicts the oldest).
// Session hash-keying is internal storage, so it is covered only through
// observable validate/revoke behaviour.

#include "auth.hpp"
#include "config.hpp"
#include "safe_types.hpp"

#include <algorithm>
#include <atomic>
#include <cstdint>
#include <functional>
#include <iostream>
#include <optional>
#include <span>
#include <string>
#include <thread>
#include <vector>

namespace {

int g_failures = 0;
int g_checks = 0;

#define CHECK(cond)                                                                  \
    do {                                                                             \
        ++g_checks;                                                                  \
        if (!(cond)) {                                                               \
            std::cerr << "FAIL " << __FILE__ << ':' << __LINE__ << ": " #cond "\n"; \
            ++g_failures;                                                            \
        }                                                                            \
    } while (0)

using aegislan::AuthManager;
using aegislan::AuthResult;
using aegislan::SecurityMode;

// Resets the CSPRNG test seam on scope exit, whatever the checks above did.
struct CsprngHookGuard {
    ~CsprngHookGuard() { AuthManager::set_csprng_for_test(nullptr); }
};

bool is_64_hex(const std::string& s) {
    if (s.size() != 64U) return false;
    for (const char c : s) {
        const bool digit = c >= '0' && c <= '9';
        const bool lower_hex = c >= 'a' && c <= 'f';
        if (!digit && !lower_hex) return false;
    }
    return true;
}

bool is_22_base64url(const std::string& s) {
    if (s.size() != 22U) return false;
    for (const char c : s) {
        const bool ok = (c >= 'A' && c <= 'Z') || (c >= 'a' && c <= 'z') ||
                        (c >= '0' && c <= '9') || c == '-' || c == '_';
        if (!ok) return false;
    }
    return true;
}

// Same length, guaranteed different content (hex-safe flip).
std::string tampered_token(std::string token) {
    token.back() = (token.back() == '0') ? '1' : '0';
    return token;
}

// Same length, guaranteed different content (base64url-safe flip).
std::string wrong_ticket(std::string ticket) {
    ticket.front() = (ticket.front() == 'A') ? 'B' : 'A';
    return ticket;
}

void test_pin_auth() {
    AuthManager mgr(SecurityMode::Balanced, std::string("123456"));
    const std::string ip = "192.0.2.1";

    auto ok = mgr.authenticate(ip, "123456");
    CHECK(ok.ok);
    CHECK(!ok.rate_limited);
    CHECK(!ok.internal_error);
    CHECK(is_64_hex(ok.token));
    CHECK(mgr.validate_token(ok.token));

    CHECK(!mgr.validate_token(tampered_token(ok.token)));
    CHECK(!mgr.validate_token(std::string(64, '0')));
    CHECK(!mgr.validate_token("not-a-token"));

    auto wrong = mgr.authenticate(ip, "654321");
    CHECK(!wrong.ok);
    CHECK(!wrong.rate_limited);
    CHECK(wrong.token.empty());

    mgr.revoke_token(ok.token);
    CHECK(!mgr.validate_token(ok.token));

    // Re-login after revoke still works and mints a fresh, different token.
    auto again = mgr.authenticate(ip, "123456");
    CHECK(again.ok);
    CHECK(again.token != ok.token);
    CHECK(mgr.validate_token(again.token));
}

void test_rate_limit() {
    AuthManager mgr(SecurityMode::Balanced, std::string("123456"));
    const std::string ip = "192.0.2.2";

    for (int i = 0; i < 5; ++i) {
        auto fail = mgr.authenticate(ip, "000001");
        CHECK(!fail.ok && fail.token.empty());
    }

    // 6th attempt is refused even with the correct PIN.
    auto sixth = mgr.authenticate(ip, "123456");
    CHECK(!sixth.ok);
    CHECK(sixth.rate_limited);
    CHECK(sixth.retry_after_sec > 0);
    CHECK(sixth.token.empty());

    // The limiter is per-IP: a different client is unaffected.
    auto other = mgr.authenticate("192.0.2.99", "123456");
    CHECK(other.ok);
}

void test_entropy_fail_before_construction() {
    CsprngHookGuard guard;
    AuthManager::set_csprng_for_test(
        [](std::span<uint8_t>) { return false; });

    // No custom PIN: construction would have to generate one, and the
    // contract (§2) forbids ever falling back to a time-derived or default
    // PIN such as "000000" — the only honest state is entropy_ok() == false.
    AuthManager mgr(SecurityMode::Balanced, std::nullopt);
    CHECK(!mgr.entropy_ok());

    // And no PIN is usable on such a manager, "000000" included.
    auto res = mgr.authenticate("192.0.2.3", "000000");
    CHECK(!res.ok);
    CHECK(res.token.empty());
}

void test_entropy_fail_at_issuance() {
    CsprngHookGuard guard;
    AuthManager mgr(SecurityMode::Balanced, std::string("123456"));
    CHECK(mgr.entropy_ok());

    // Constructed with a working CSPRNG; the seam is consulted per call, so
    // swapping in a failing hook now must make session issuance fail closed:
    // no token, internal_error set (router maps this to 503 AUTH_UNAVAILABLE).
    AuthManager::set_csprng_for_test(
        [](std::span<uint8_t>) { return false; });
    auto res = mgr.authenticate("192.0.2.4", "123456");
    CHECK(!res.ok);
    CHECK(res.internal_error);
    CHECK(!res.rate_limited);
    CHECK(res.token.empty());

    // Ticket minting fails closed the same way (nullopt, never a weak ticket).
    auto ticket = mgr.mint_pairing_ticket();
    CHECK(!ticket.has_value());

    // Restoring the real CSPRNG makes the same manager fully functional.
    AuthManager::set_csprng_for_test(nullptr);
    auto recovered = mgr.authenticate("192.0.2.4", "123456");
    CHECK(recovered.ok);
    CHECK(mgr.validate_token(recovered.token));
}

void test_entropy_fail_at_redemption() {
    CsprngHookGuard guard;
    AuthManager mgr(SecurityMode::Balanced, std::string("123456"));

    auto ticket = mgr.mint_pairing_ticket();
    CHECK(ticket.has_value());

    // Redemption needs the CSPRNG to issue the session; failure must surface
    // as internal_error with no token (503 AUTH_UNAVAILABLE at the router).
    // Whether the attempt also consumes the ticket is the contract's
    // "success or failure" wording — not asserted either way here.
    AuthManager::set_csprng_for_test(
        [](std::span<uint8_t>) { return false; });
    auto res = mgr.redeem_pairing_ticket("192.0.2.5", *ticket);
    CHECK(!res.ok);
    CHECK(res.internal_error);
    CHECK(res.token.empty());
}

void test_csprng_seam_is_consulted() {
    CsprngHookGuard guard;
    AuthManager mgr(SecurityMode::Balanced, std::string("123456"));

    // Counting hook that delegates to the real CSPRNG: proves the seam is
    // actually routed through on issuance without depending on how many
    // calls construction made.
    std::atomic<int> calls{0};
    AuthManager::set_csprng_for_test([&calls](std::span<uint8_t> out) {
        ++calls;
        return aegislan::csprng_bytes(out);
    });

    auto res = mgr.authenticate("192.0.2.6", "123456");
    CHECK(res.ok);
    CHECK(calls.load() >= 1);

    auto ticket = mgr.mint_pairing_ticket();
    CHECK(ticket.has_value());
    CHECK(calls.load() >= 2);
}

void test_pairing_basic() {
    AuthManager mgr(SecurityMode::Balanced, std::string("123456"));

    auto ticket = mgr.mint_pairing_ticket();
    CHECK(ticket.has_value());
    if (!ticket) return;
    CHECK(ticket->size() == 22U);
    CHECK(is_22_base64url(*ticket));

    auto res = mgr.redeem_pairing_ticket("192.0.2.10", *ticket);
    CHECK(res.ok);
    CHECK(!res.internal_error);
    CHECK(is_64_hex(res.token));
    CHECK(mgr.validate_token(res.token));

    // Single-use: replaying the same ticket fails, even from another IP.
    auto replay = mgr.redeem_pairing_ticket("192.0.2.11", *ticket);
    CHECK(!replay.ok);
    CHECK(replay.token.empty());

    // A well-formed but wrong ticket string fails against a fresh mint.
    auto ticket2 = mgr.mint_pairing_ticket();
    CHECK(ticket2.has_value());
    if (!ticket2) return;
    auto wrong = mgr.redeem_pairing_ticket("192.0.2.12", wrong_ticket(*ticket2));
    CHECK(!wrong.ok);
    CHECK(wrong.token.empty());

    // Malformed tickets fail cleanly rather than crashing or matching.
    auto malformed = mgr.redeem_pairing_ticket("192.0.2.15", "abc");
    CHECK(!malformed.ok);
}

void test_pairing_eviction() {
    AuthManager mgr(SecurityMode::Balanced, std::string("123456"));

    // Max 4 live tickets (§1): minting a 5th evicts the oldest.
    std::vector<std::string> tickets;
    for (int i = 0; i < 5; ++i) {
        auto t = mgr.mint_pairing_ticket();
        CHECK(t.has_value());
        if (t) tickets.push_back(*t);
    }
    CHECK(tickets.size() == 5U);
    if (tickets.size() != 5U) return;

    bool all_22 = true;
    bool all_distinct = true;
    for (size_t i = 0; i < tickets.size(); ++i) {
        if (!is_22_base64url(tickets[i])) all_22 = false;
        for (size_t j = i + 1; j < tickets.size(); ++j) {
            if (tickets[i] == tickets[j]) all_distinct = false;
        }
    }
    CHECK(all_22);
    CHECK(all_distinct);

    // The evicted oldest ticket no longer redeems.
    auto evicted = mgr.redeem_pairing_ticket("192.0.2.13", tickets.front());
    CHECK(!evicted.ok);
    CHECK(evicted.token.empty());

    // The newest ticket survives eviction and still redeems.
    auto newest = mgr.redeem_pairing_ticket("192.0.2.14", tickets.back());
    CHECK(newest.ok);
    CHECK(is_64_hex(newest.token));
    CHECK(mgr.validate_token(newest.token));
}

void test_pairing_concurrent_redemption() {
    AuthManager mgr(SecurityMode::Balanced, std::string("123456"));

    auto ticket = mgr.mint_pairing_ticket();
    CHECK(ticket.has_value());
    if (!ticket) return;

    // 8 threads race to redeem the same single-use ticket: exactly one wins.
    constexpr int kThreads = 8;
    std::vector<AuthResult> results(kThreads);
    std::atomic<int> successes{0};
    std::vector<std::thread> threads;
    threads.reserve(kThreads);
    for (int i = 0; i < kThreads; ++i) {
        threads.emplace_back([&mgr, &ticket, &results, &successes, i] {
            results[i] = mgr.redeem_pairing_ticket("192.0.2.20", *ticket);
            if (results[i].ok) ++successes;
        });
    }
    for (auto& t : threads) t.join();

    CHECK(successes.load() == 1);

    int tokens_issued = 0;
    std::string winning_token;
    for (const auto& r : results) {
        if (!r.token.empty()) {
            ++tokens_issued;
            winning_token = r.token;
        }
    }
    CHECK(tokens_issued == 1);
    CHECK(is_64_hex(winning_token));
    CHECK(mgr.validate_token(winning_token));
}

void test_pin_stable_for_whole_run() {
    // One PIN per run (user field correction, 2026-12-03): the server
    // auto-generates a PIN and it must stay the same until the server is
    // switched off. The PIN is minted exactly once, in the constructor;
    // everything that happens while the server runs — session issuance,
    // pairing-ticket mints and redemptions (the terminal QR reprint
    // re-mints a TICKET every 240 s, never the PIN) — must leave pin()
    // and PIN authentication untouched.
    AuthManager mgr(SecurityMode::Balanced, std::nullopt);
    CHECK(mgr.entropy_ok());
    const std::string boot_pin = mgr.pin();
    CHECK(boot_pin.size() == 6U);
    CHECK(std::all_of(boot_pin.begin(), boot_pin.end(),
                      [](char c) { return c >= '0' && c <= '9'; }));

    auto first = mgr.authenticate("192.0.2.30", boot_pin);
    CHECK(first.ok);
    CHECK(mgr.pin() == boot_pin);

    // Five ticket mints (past the 4-live cap, so eviction runs too) and a
    // redemption — the full machinery of several QR reprint cycles.
    std::optional<std::string> last_ticket;
    for (int i = 0; i < 5; ++i) {
        last_ticket = mgr.mint_pairing_ticket();
        CHECK(last_ticket.has_value());
        CHECK(mgr.pin() == boot_pin);
    }
    auto redeemed = mgr.redeem_pairing_ticket("192.0.2.31", *last_ticket);
    CHECK(redeemed.ok);
    CHECK(mgr.pin() == boot_pin);

    // The boot PIN still authenticates at the end of the run, and a wrong
    // PIN is still rejected.
    auto last = mgr.authenticate("192.0.2.32", boot_pin);
    CHECK(last.ok);
    const std::string wrong = (boot_pin == "000000") ? "111111" : "000000";
    auto bad = mgr.authenticate("192.0.2.33", wrong);
    CHECK(!bad.ok);
    CHECK(!bad.rate_limited);
    CHECK(mgr.pin() == boot_pin);
}

}  // namespace

int main() {
    test_pin_auth();
    test_rate_limit();
    test_entropy_fail_before_construction();
    test_entropy_fail_at_issuance();
    test_entropy_fail_at_redemption();
    test_csprng_seam_is_consulted();
    test_pairing_basic();
    test_pairing_eviction();
    test_pairing_concurrent_redemption();
    test_pin_stable_for_whole_run();

    if (g_failures == 0) {
        std::cout << "aegislan auth tests: " << g_checks << " checks passed\n";
        return 0;
    }
    std::cerr << "aegislan auth tests: " << g_failures << " of " << g_checks << " checks failed\n";
    return 1;
}
