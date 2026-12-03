#include "auth.hpp"
#include "config.hpp"
#include "discovery.hpp"
#include "http_server.hpp"
#include "logger.hpp"
#include "net_utils.hpp"
#include "plat_compat.hpp"
#include "qr.hpp"
#include "safe_vfs.hpp"

#include <algorithm>
#include <array>
#include <atomic>
#include <chrono>
#include <csignal>
#include <cstdint>
#include <cstdio>
#include <cstdlib>
#include <cstring>
#if !defined(_WIN32)
#include <fcntl.h>
#endif
#include <iostream>
#include <memory>
#include <optional>
#if !defined(_WIN32)
#include <pthread.h>
#endif
#include <sstream>
#include <string>
#include <thread>
#if defined(_WIN32)
// No signalfd and no POSIX signal mask on Windows: shutdown arrives via a
// console control handler (below) that pokes the server's wake channel.
#elif defined(__APPLE__)
#include <thread>  // macOS: sigwait thread + pipe stands in for signalfd
#else
#include <sys/signalfd.h>
#endif
#if !defined(_WIN32)
#include <unistd.h>
#endif
#include <vector>

namespace {

using namespace aegislan;

struct Paint {
    bool enabled{false};

    [[nodiscard]] std::string operator()(std::string_view code, std::string_view text) const {
        if (!enabled) return std::string(text);
        std::string out;
        out.reserve(code.size() + text.size() + 4);
        out.append(code);
        out.append(text);
        out.append("\x1b[0m");
        return out;
    }

    [[nodiscard]] std::string cyan(std::string_view s) const { return (*this)("\x1b[38;5;51m", s); }
    [[nodiscard]] std::string teal(std::string_view s) const { return (*this)("\x1b[38;5;43m", s); }
    [[nodiscard]] std::string violet(std::string_view s) const { return (*this)("\x1b[38;5;141m", s); }
    [[nodiscard]] std::string dim(std::string_view s) const { return (*this)("\x1b[38;5;244m", s); }
    [[nodiscard]] std::string white(std::string_view s) const { return (*this)("\x1b[97m", s); }
    [[nodiscard]] std::string green(std::string_view s) const { return (*this)("\x1b[38;5;84m", s); }
    [[nodiscard]] std::string yellow(std::string_view s) const { return (*this)("\x1b[38;5;220m", s); }
    [[nodiscard]] std::string red(std::string_view s) const { return (*this)("\x1b[1;38;5;203m", s); }
};

[[nodiscard]] size_t utf8_width(std::string_view text) {
    size_t width = 0;
    for (const unsigned char c : text) {
        if ((c & 0xC0U) != 0x80U) ++width;
    }
    return width;
}

[[nodiscard]] std::string truncate_text(std::string_view text, size_t max_width) {
    if (utf8_width(text) <= max_width) return std::string(text);
    if (max_width <= 3) return std::string(max_width, '.');
    std::string out;
    size_t width = 0;
    for (size_t i = 0; i < text.size();) {
        const unsigned char c = static_cast<unsigned char>(text[i]);
        size_t len = 1;
        if ((c & 0xE0U) == 0xC0U) len = 2;
        else if ((c & 0xF0U) == 0xE0U) len = 3;
        else if ((c & 0xF8U) == 0xF0U) len = 4;
        if (i + len > text.size()) len = 1;
        if (width + 1 > max_width - 3) break;
        out.append(text.substr(i, len));
        ++width;
        i += len;
    }
    out.append("...");
    return out;
}

[[nodiscard]] std::string repeat(std::string_view unit, size_t count) {
    std::string out;
    out.reserve(unit.size() * count);
    for (size_t i = 0; i < count; ++i) out.append(unit);
    return out;
}

void print_banner(const Paint& paint) {
    static constexpr std::array<std::string_view, 6> kLogo = {
        "   █████╗ ███████╗ ██████╗ ██╗███████╗██╗      █████╗ ███╗   ██╗",
        "  ██╔══██╗██╔════╝██╔════╝ ██║██╔════╝██║     ██╔══██╗████╗  ██║",
        "  ███████║█████╗  ██║  ███╗██║███████╗██║     ███████║██╔██╗ ██║",
        "  ██╔══██║██╔══╝  ██║   ██║██║╚════██║██║     ██╔══██║██║╚██╗██║",
        "  ██║  ██║███████╗╚██████╔╝██║███████║███████╗██║  ██║██║ ╚████║",
        "  ╚═╝  ╚═╝╚══════╝ ╚═════╝ ╚═╝╚══════╝╚══════╝╚═╝  ╚═╝╚═╝  ╚═══╝",
    };
    static constexpr std::array<std::string_view, 6> kColors = {
        "\x1b[38;5;45m", "\x1b[38;5;51m", "\x1b[38;5;87m",
        "\x1b[38;5;111m", "\x1b[38;5;141m", "\x1b[38;5;135m"};

    std::cout << '\n';
    for (size_t i = 0; i < kLogo.size(); ++i) {
        std::cout << paint(kColors[i], kLogo[i]) << '\n';
    }
    std::cout << "  " << paint.dim("Private file vault for your local network")
              << "   " << paint.teal("v" + std::string(kAppVersion)) << "\n\n";
}

void print_help(const Paint& paint) {
    std::cout << paint.white("AegisLAN") << " " << paint.dim(std::string(kAppVersion))
              << " — a single-binary, PIN-protected LAN file vault\n\n";
    std::cout << paint.cyan("USAGE") << '\n';
    std::cout << "  cd /the/folder/you/want/to/share\n";
    std::cout << "  aegislan [options]\n\n";
    std::cout << paint.dim("  By design there is no positional path: the binary only ever serves\n"
                           "  the directory it was started in. Symlinks and dotfiles are blocked.\n\n");

    auto section = [&](std::string_view title) {
        std::cout << paint.cyan(title) << '\n';
    };
    auto flag = [&](std::string_view names, std::string_view desc) {
        std::cout << "  " << paint.teal(names) << '\n'
                  << "      " << paint.dim(desc) << '\n';
    };

    section("SERVER");
    flag("-p, --port <1..65535>", "HTTP port (default 8080)");
    flag("-H, --host <address>", "Bind address (default 0.0.0.0 — all interfaces)");
    flag("--threads <1..64>", "Worker threads (default 8)");
    flag("--max-upload <size>", "Per-file upload cap, e.g. 256M or 2G (default 512M)");
    flag("--allow-host <host>", "Extra Host header value (repeatable; for reverse proxies)");
    flag("--no-discovery", "Disable UDP LAN discovery on port 53539");
    flag("--no-scan", "Skip the background startup scans (vault summary + staging sweep)");
    flag("--show-hidden", "Allow dotfiles and dot-directories");
    std::cout << '\n';

    section("SECURITY");
    flag("--pin <4..32 chars>", "Use a fixed pairing PIN instead of a random one");
    flag("--read-only, --ro", "Browsing only; every write endpoint is disabled");
    flag("--lock", "Require the PIN for browsing and downloads too");
    flag("--open-rw", "No PIN at all. Only for a fully trusted private network");
    std::cout << '\n';

    section("INTERFACE");
    flag("--no-banner", "Hide the ASCII banner");
    flag("--no-qr", "Hide the terminal QR code");
    flag("--no-color", "Disable ANSI color (also honours NO_COLOR)");
    flag("-q, --quiet", "No banner, card or live logs; print only the URL");
    std::cout << '\n';

    section("LOGGING");
    flag("--log-level <level>", "trace, debug, info, warn, error or security");
    flag("--json-logs", "Machine-readable JSON log lines");

    section("EXAMPLES");
    std::cout << "  " << paint.green("aegislan") << "                         "
              << paint.dim("share this folder on the LAN") << '\n';
    std::cout << "  " << paint.green("aegislan --lock --port 9000") << "    "
              << paint.dim("everything behind a PIN") << '\n';
    std::cout << "  " << paint.green("aegislan --read-only") << "             "
              << paint.dim("safe viewing for guests") << '\n';
    std::cout << "  " << paint.green("aegislan --open-rw") << "                "
              << paint.dim("trusted LAN, no pairing") << "\n\n";
    std::cout << paint.dim("  Docs: https://github.com/jerinshop7-maker/aegislan") << "\n\n";
}

[[nodiscard]] std::string mode_description(SecurityMode mode) {
    switch (mode) {
        case SecurityMode::Balanced: return "browse open · writes need PIN";
        case SecurityMode::ReadOnly: return "browse only · writes disabled";
        case SecurityMode::Locked: return "browse and writes need PIN";
        case SecurityMode::OpenRW: return "trusted LAN · writes open";
    }
    return "";
}

[[nodiscard]] std::string pretty_pin(std::string_view pin) {
    if (pin.size() == 6 &&
        std::all_of(pin.begin(), pin.end(), [](char c) { return c >= '0' && c <= '9'; })) {
        return std::string(pin.substr(0, 3)) + " " + std::string(pin.substr(3));
    }
    return std::string(pin);
}

struct CardWriter {
    const Paint& paint;
    size_t inner_width{64};

    void top(std::string_view title) const {
        const std::string head = "╭─ " + std::string(title) + " ";
        const size_t used = utf8_width(head);
        std::cout << paint.dim(head + repeat("─", inner_width + 2 - used) + "╮") << '\n';
    }

    void line(std::string_view label, std::string_view value, std::string_view color = "") const {
        std::string label_field(label);
        if (label_field.size() < 10) label_field.append(10 - label_field.size(), ' ');
        const size_t max_value = inner_width - 14;
        const std::string fitted = truncate_text(value, max_value);
        std::string plain = "  " + label_field + "  " + fitted;
        const size_t width = utf8_width(plain);
        const size_t pad = width < inner_width ? inner_width - width : 0;

        std::cout << paint.dim("│");
        std::cout << "  " << paint.cyan(label_field) << "  ";
        if (color.empty()) {
            std::cout << paint.white(fitted);
        } else {
            std::cout << paint(color, fitted);
        }
        std::cout << std::string(pad, ' ') << paint.dim("│") << '\n';
    }

    void separator() const {
        std::cout << paint.dim("├" + repeat("─", inner_width + 2) + "┤") << '\n';
    }

    void bottom() const {
        std::cout << paint.dim("╰" + repeat("─", inner_width + 2) + "╯") << '\n';
    }
};

void print_startup_card(const Paint& paint,
                        const ServerConfig& cfg,
                        const SafeVfs& vfs,
                        const AuthManager& auth,
                        const Router& router,
                        const std::vector<LanInterface>& interfaces,
                        const DiscoveryService* discovery,
                        double startup_ms) {
    CardWriter card{paint};
    card.top("AEGISLAN  //  ONLINE");
    card.line("ROOT", vfs.root_path());
    card.line("MODE", std::string(security_mode_name(cfg.security_mode)) + "  ·  " +
                           mode_description(cfg.security_mode),
              cfg.security_mode == SecurityMode::OpenRW ? "\x1b[38;5;220m" : "");

    std::vector<std::string> urls;
    if (cfg.bind_host == "0.0.0.0" || cfg.bind_host == "::") {
        for (const auto& iface : interfaces) {
            std::ostringstream oss;
            oss << "http://" << iface.ip << ':' << cfg.port;
            if (std::find(urls.begin(), urls.end(), oss.str()) == urls.end()) {
                urls.push_back(oss.str());
            }
        }
    }
    if (urls.empty()) urls.push_back(router.primary_url());

    card.line("ADDRESS", urls.front());
    for (size_t i = 1; i < urls.size(); ++i) card.line("", urls[i]);
    card.line("DISCOVERY",
              discovery != nullptr ? ("UDP " + std::to_string(cfg.discovery_port) + " · LAN auto-find")
                                   : "disabled");
    card.line("PAIRING PIN",
              (auth.requires_read_auth() || auth.requires_write_auth())
                  ? pretty_pin(auth.pin())
                  : "not required",
              (auth.requires_read_auth() || auth.requires_write_auth()) ? "\x1b[1;38;5;87m" : "");
    card.line("UPLOAD LIMIT", format_bytes(cfg.max_upload_bytes) + " per file");
    card.line("WORKERS", std::to_string(cfg.worker_threads) + " threads");
    card.separator();
    card.line("READY", "listening in " + std::to_string(static_cast<int>(startup_ms)) + " ms",
              "\x1b[38;5;84m");
    card.bottom();

    if (cfg.security_mode == SecurityMode::OpenRW) {
        std::cout << "  " << paint.yellow("! Open-RW mode: anyone on this network can modify files.") << '\n';
    }
    if (auth.requires_write_auth()) {
        std::cout << "  " << paint.dim("Share the PIN only with people you trust. Writes are rate-limited.")
                  << '\n';
    }
}

#if defined(_WIN32)
// The console control handler runs on its own thread; it only touches an
// atomic pointer and HttpServer::stop() (an atomic store + a non-blocking
// wake-channel send), which is safe from that context.
std::atomic<HttpServer*> g_ctrl_server{nullptr};

BOOL WINAPI console_ctrl_handler(DWORD type) {
    if (type == CTRL_C_EVENT || type == CTRL_BREAK_EVENT || type == CTRL_CLOSE_EVENT) {
        if (auto* server = g_ctrl_server.load(std::memory_order_acquire)) {
            server->stop();
        }
        return TRUE;
    }
    return FALSE;
}
#endif

}  // namespace

int main(int argc, char** argv) {
    // W8 (Seat 1 High): a client disconnecting mid-send must never kill the
    // process via SIGPIPE. Ignore it at the very top of main — before any
    // socket exists — and also block it in the signal mask set up below
    // (belt and braces). send()/write() then fail with EPIPE instead.
#if !defined(_WIN32)
    std::signal(SIGPIPE, SIG_IGN);
#endif
#if defined(_WIN32)
    // Winsock must be up before any socket (or CSPRNG-adjacent networking
    // helper) runs; failure here is fatal, like a missing CSPRNG.
    if (!plat::net_init()) {
        std::cerr << "error: Winsock initialisation failed\n";
        return 1;
    }
    ::SetConsoleCtrlHandler(&console_ctrl_handler, TRUE);
#endif

    auto parsed = parse_cli_args(argc, argv);
    if (!parsed) {
        const bool color = plat::stdout_is_tty() && std::getenv("NO_COLOR") == nullptr;
        const Paint paint{color};
        std::cerr << paint.red("error: ") << parsed.error().message << "\n\n";
        std::cerr << "Try " << paint.teal("aegislan --help") << " for usage.\n";
        return 2;
    }

    ServerConfig cfg = std::move(*parsed);
    if (cfg.show_help) {
        const bool color = plat::stdout_is_tty() && std::getenv("NO_COLOR") == nullptr;
        print_help(Paint{color});
        return 0;
    }
    if (cfg.show_version) {
        std::cout << kAppName << ' ' << kAppVersion << '\n';
        return 0;
    }

    const bool color = plat::stdout_is_tty() && !cfg.no_color;
    const Paint paint{color};

    // W8: block SIGINT/SIGTERM/SIGPIPE in the main thread BEFORE the
    // HttpServer (and therefore its worker threads) is constructed and
    // started, so every worker inherits the blocked mask and termination is
    // delivered only through the signalfd created from this same mask just
    // before server.run(). (Previously the mask was set after start(), so
    // workers ran with these signals unblocked.)
#if !defined(_WIN32)
    sigset_t mask;
    sigemptyset(&mask);
    sigaddset(&mask, SIGINT);
    sigaddset(&mask, SIGTERM);
    sigaddset(&mask, SIGPIPE);
    if (::pthread_sigmask(SIG_BLOCK, &mask, nullptr) != 0) {
        std::cerr << paint.red("error: ") << "unable to block termination signals\n";
        return 1;
    }
#endif

    // Fail-closed CSPRNG startup self-test (W1 contracts §2): before the
    // banner, PIN, QR or any server socket — no entropy, no start.
    {
        std::array<uint8_t, 32> entropy_probe{};
        if (!csprng_bytes(entropy_probe)) {
            std::cerr << paint.red("error: ")
                      << "CSPRNG unavailable; refusing to start\n";
            return 1;
        }
    }

    if (!cfg.quiet && !cfg.json_logs && !cfg.no_banner) {
        print_banner(paint);
    }

    auto vfs_res = SafeVfs::create(cfg.root_dir, cfg.show_hidden);
    if (!vfs_res) {
        std::cerr << paint.red("error: ") << vfs_res.error().message << '\n';
        return 1;
    }
    SafeVfs vfs = std::move(*vfs_res);

    Logger logger(cfg.log_level, cfg.json_logs, color, cfg.quiet);
    AuthManager auth(cfg.security_mode, cfg.custom_pin);
    if (!auth.entropy_ok()) {
        std::cerr << paint.red("error: ") << "CSPRNG unavailable; refusing to start\n";
        return 1;
    }
    const std::string hostname = local_hostname();
    std::vector<LanInterface> interfaces = discover_lan_interfaces();

    HttpServer server(cfg, vfs, auth, logger, interfaces, hostname);
    if (!server.router().identity_ok()) {
        // Router could not mint its instance_id (CSPRNG failure, §1/§2).
        std::cerr << paint.red("error: ") << "CSPRNG unavailable; refusing to start\n";
        return 1;
    }
    const auto startup_started = std::chrono::steady_clock::now();
    auto start_res = server.start();
    if (!start_res) {
        std::cerr << paint.red("error: ") << start_res.error().message << '\n';
        return 1;
    }
    const double startup_ms =
        std::chrono::duration_cast<std::chrono::duration<double, std::milli>>(
            std::chrono::steady_clock::now() - startup_started)
            .count();

    // Startup housekeeping (v2.2.2): the vault census and the orphaned-
    // staging sweep both walk the whole vault and used to sit on the boot /
    // first-request path, which made large vaults on slow storage take
    // "very long" to start (field report, PC + Termux alike). The listener
    // is already up at this point; both walks now happen here, on this
    // background thread, while the server answers requests. --no-scan
    // opts out (the census then still happens lazily, in the background,
    // on the first /api/info).
    std::thread housekeeping;
    if (!cfg.no_scan) {
        housekeeping = std::thread([&vfs, &server, &logger]() {
            server.router().warm_summary();
            const size_t swept = vfs.sweep_staging();
            if (swept > 0) {
                logger.log(LogLevel::Info, "LIFE",
                           "swept " + std::to_string(swept) +
                               " orphaned staging file(s) left by a previous run");
            }
        });
    }
#if defined(_WIN32)
    g_ctrl_server.store(&server, std::memory_order_release);
#endif

    std::optional<LanInterface> primary = primary_lan_interface(interfaces);
    const std::string primary_ip = primary.has_value() ? primary->ip : "127.0.0.1";

    std::unique_ptr<DiscoveryService> discovery;
    if (cfg.enable_discovery) {
        discovery = std::make_unique<DiscoveryService>(cfg.discovery_port, cfg.port, primary_ip,
                                                       hostname, vfs.root_name(),
                                                       cfg.security_mode, server.router().sid(),
                                                       logger);
        if (!discovery->start()) {
            discovery.reset();
        }
    }

    // Terminal pairing-QR rotation (v2.2.2): the ticket inside the QR
    // expires after 300 s and is single-use, so a code printed once at
    // boot is dead by the time most people pick up their phone — the field
    // report "QR scan does not log in" was exactly this. While the server
    // runs, a fresh code is printed every 240 s (see the thread below).
    std::atomic<bool> qr_stop{false};
    std::thread qr_thread;

    if (!cfg.quiet && !cfg.json_logs) {
        print_startup_card(paint, cfg, vfs, auth, server.router(), interfaces,
                           discovery.get(), startup_ms);
        const bool pin_required = auth.requires_read_auth() || auth.requires_write_auth();
        if (pin_required) {
            std::cout << '\n'
                      << "  " << paint.dim("Pairing PIN") << "  "
                      << paint.white(pretty_pin(auth.pin())) << '\n';
        }
        if (!cfg.no_qr && color) {
            // Pairing payload v1 (W1 contracts §1): the terminal QR carries a
            // fresh single-use ticket so scanning pairs automatically. The
            // Router already exists inside HttpServer at this point (same
            // pattern as primary_url() above), so minting here is safe. On
            // CSPRNG failure (nullopt) or the over-budget legacy fallback,
            // the QR stays the plain URL exactly as before.
            auto pair_payload = server.router().build_pair_payload();
            const bool auto_pair = pair_payload.has_value() &&
                                   pair_payload->starts_with("aegislan://pair?");
            const std::string qr_text = auto_pair ? *pair_payload
                                        : pair_payload.has_value()
                                            ? *pair_payload
                                            : server.router().primary_url();
            if (auto qr = QrCode::encode_text(qr_text)) {
                std::cout << '\n'
                          << "  " << paint.dim("SCAN TO CONNECT") << '\n';
                if (auto_pair) {
                    std::cout << "  "
                              << paint.dim("Scan to pair automatically (code valid 5 "
                                           "minutes, single use; a fresh code is printed "
                                           "every 4 minutes) — or type the PIN")
                              << '\n';
                }
                std::cout << qr->to_terminal_utf8(true, 2);
                if (auto_pair) {
                    qr_thread = std::thread([&server, &paint, &qr_stop]() {
                        auto wait_cycle = [&qr_stop]() {
                            for (int waited = 0; waited < 240 && !qr_stop.load(); ++waited) {
                                std::this_thread::sleep_for(std::chrono::seconds(1));
                            }
                        };
                        wait_cycle();
                        while (!qr_stop.load()) {
                            auto payload = server.router().build_pair_payload();
                            if (payload && payload->starts_with("aegislan://pair?")) {
                                if (auto fresh = QrCode::encode_text(*payload)) {
                                    // One stream insertion for the whole block
                                    // so live log lines cannot land mid-QR.
                                    std::cout << "\n  " +
                                                     paint.dim("SCAN TO CONNECT — fresh code "
                                                               "(the one above has expired)") +
                                                     "\n" + fresh->to_terminal_utf8(true, 2) +
                                                     "\n"
                                              << std::flush;
                                }
                            }
                            wait_cycle();
                        }
                    });
                }
            }
        } else if (!cfg.no_qr && !color) {
            std::cout << "  " << paint.dim("QR hidden in no-color mode; open the address above.") << '\n';
        }
        std::cout << '\n'
                  << "  " << paint.green("●") << ' ' << paint.white("Ready")
                  << paint.dim("  ·  press Ctrl+C to stop") << "\n\n";
        // The startup card carries the run's only PIN display: push it out
        // now, even when stdout is a pipe (block-buffered), so the user —
        // and anything supervising the process — sees the PIN immediately
        // instead of after the buffer happens to fill.
        std::cout << std::flush;
    } else if (cfg.quiet) {
        std::cout << server.router().primary_url() << '\n' << std::flush;
    } else {
        logger.log(LogLevel::Info, "LIFE",
                   "listening on " + server.router().primary_url() +
                       " mode=" + std::string(security_mode_name(cfg.security_mode)));
    }

    // The signal mask itself was installed near the top of main (before the
    // server was constructed); here we only create the signal fd from it.
#if defined(_WIN32)
    // Shutdown arrives through the console control handler -> stop() ->
    // wake channel; there is no signal fd to hand the accept loop.
    server.run(-1);
#else
    int signal_fd = -1;
    int sig_pipe_write = -1;  // macOS only: write end of the signal pipe
#if defined(__APPLE__)
    // macOS has no signalfd: a sigwait thread writes one uint64 token into
    // a pipe, which is exactly what HttpServer::accept_loop reads from its
    // signal fd. The mask is blocked in every thread, so sigwait is the
    // only delivery path — same semantics as signalfd on Linux.
    {
        int sig_pipe[2] = {-1, -1};
        if (::pipe(sig_pipe) != 0) {
            std::cerr << paint.red("error: ") << "unable to create signal pipe\n";
            return 1;
        }
        signal_fd = sig_pipe[0];
        sig_pipe_write = sig_pipe[1];
        std::thread([write_end = sig_pipe_write, mask]() mutable {
            int sig = 0;
            if (::sigwait(&mask, &sig) == 0) {
                const uint64_t token = 1;
                [[maybe_unused]] const ssize_t n = ::write(write_end, &token, sizeof(token));
            }
        }).detach();
    }
#else
    signal_fd = ::signalfd(-1, &mask, SFD_CLOEXEC);
    if (signal_fd < 0) {
        std::cerr << paint.red("error: ") << "unable to create signalfd\n";
        return 1;
    }
#endif

    server.run(signal_fd);
    ::close(signal_fd);
    if (sig_pipe_write >= 0) ::close(sig_pipe_write);
#endif
    if (discovery) discovery->stop();
    qr_stop.store(true);
    if (qr_thread.joinable()) qr_thread.join();
    if (housekeeping.joinable()) housekeeping.join();

    const auto uptime = std::chrono::duration_cast<std::chrono::seconds>(
        std::chrono::steady_clock::now() - server.stats().started_at);
    if (!cfg.quiet && !cfg.json_logs) {
        std::cout << '\n'
                  << "  " << paint.dim("stopped") << "  ·  "
                  << paint.white(std::to_string(uptime.count()) + "s") << "  ·  "
                  << paint.white(std::to_string(server.stats().requests.load()) + " requests") << "  ·  "
                  << paint.white(format_bytes(server.stats().bytes_out.load())) << " served" << "  ·  "
                  << paint.white(std::to_string(server.stats().uploads.load()) + " uploads") << "  ·  "
                  << paint.white(std::to_string(server.stats().errors.load()) + " errors") << "\n\n";
    } else if (cfg.json_logs) {
        logger.log(LogLevel::Info, "LIFE",
                   "stopped after " + std::to_string(uptime.count()) + "s");
    }
    return 0;
}
