#pragma once

#include "safe_types.hpp"

#include <cstdint>
#include <cstdlib>
#include <filesystem>
#include <limits>
#include <optional>
#include <string>
#include <string_view>
#include <vector>

namespace aegislan {

inline constexpr std::string_view kAppName = "AegisLAN";
inline constexpr std::string_view kAppVersion = "2.2.1";
inline constexpr uint16_t kDefaultHttpPort = 8080;
inline constexpr uint16_t kDiscoveryPort = 53539;
inline constexpr uint64_t kDefaultMaxUploadBytes = 512ULL * 1024ULL * 1024ULL;  // 512 MiB

enum class SecurityMode {
    Balanced,  // Browse/download on LAN; write actions require 6-digit Pairing PIN
    ReadOnly,  // Strictly read-only; write endpoints disabled
    Locked,    // All access (browse, download, upload) requires PIN authentication
    OpenRW     // Browse/download/write allowed without PIN (trusted private LAN only)
};

enum class LogLevel {
    Trace = 0,
    Debug = 1,
    Info = 2,
    Warn = 3,
    Error = 4,
    Security = 5
};

struct ServerConfig {
    std::string bind_host{"0.0.0.0"};
    uint16_t port{kDefaultHttpPort};
    std::filesystem::path root_dir{};
    SecurityMode security_mode{SecurityMode::Balanced};
    std::optional<std::string> custom_pin{};
    bool show_hidden{false};
    bool enable_discovery{true};
    bool json_logs{false};
    bool quiet{false};
    bool no_color{false};
    bool show_help{false};
    bool show_version{false};
    bool no_qr{false};
    bool no_banner{false};
    bool no_scan{false};
    LogLevel log_level{LogLevel::Info};
    uint64_t max_upload_bytes{kDefaultMaxUploadBytes};
    size_t worker_threads{8};
    uint16_t discovery_port{kDiscoveryPort};
    std::vector<std::string> extra_allowed_hosts{};
};

[[nodiscard]] inline std::string_view security_mode_name(SecurityMode m) noexcept {
    switch (m) {
        case SecurityMode::Balanced: return "balanced";
        case SecurityMode::ReadOnly: return "read-only";
        case SecurityMode::Locked: return "locked";
        case SecurityMode::OpenRW: return "open-rw";
    }
    return "balanced";
}

[[nodiscard]] inline Result<uint64_t> parse_size_arg(std::string_view text) {
    if (text.empty()) {
        return make_error(ErrorCode::InvalidArgument, "Empty size argument");
    }
    uint64_t multiplier = 1;
    std::string_view num_part = text;
    const char last = text.back();
    if (last == 'K' || last == 'k') {
        multiplier = 1024ULL;
        num_part.remove_suffix(1);
    } else if (last == 'M' || last == 'm') {
        multiplier = 1024ULL * 1024ULL;
        num_part.remove_suffix(1);
    } else if (last == 'G' || last == 'g') {
        multiplier = 1024ULL * 1024ULL * 1024ULL;
        num_part.remove_suffix(1);
    }
    if (num_part.empty()) {
        return make_error(ErrorCode::InvalidArgument, "Missing numeric prefix in size");
    }
    uint64_t value = 0;
    for (const char ch : num_part) {
        if (ch < '0' || ch > '9') {
            return make_error(ErrorCode::InvalidArgument, "Invalid numeric character in size");
        }
        const uint64_t digit = static_cast<uint64_t>(ch - '0');
        if (value > (std::numeric_limits<uint64_t>::max() - digit) / 10ULL) {
            return make_error(ErrorCode::InvalidArgument, "Size overflow");
        }
        value = value * 10ULL + digit;
    }
    if (value > std::numeric_limits<uint64_t>::max() / multiplier) {
        return make_error(ErrorCode::InvalidArgument, "Size multiplier overflow");
    }
    return value * multiplier;
}

[[nodiscard]] inline Result<uint16_t> parse_u16_arg(std::string_view text) {
    if (text.empty()) {
        return make_error(ErrorCode::InvalidArgument, "Empty numeric argument");
    }
    uint32_t value = 0;
    for (const char ch : text) {
        if (ch < '0' || ch > '9') {
            return make_error(ErrorCode::InvalidArgument, "Expected unsigned integer");
        }
        value = value * 10U + static_cast<uint32_t>(ch - '0');
        if (value > 65535U) {
            return make_error(ErrorCode::InvalidArgument, "Port out of range (1..65535)");
        }
    }
    return static_cast<uint16_t>(value);
}

[[nodiscard]] inline Result<ServerConfig> parse_cli_args(int argc, const char* const* argv) {
    ServerConfig cfg;
    std::error_code ec;
    cfg.root_dir = std::filesystem::current_path(ec);
    if (ec) {
        return make_error(ErrorCode::IoError, "Unable to determine current working directory");
    }
    if (std::getenv("NO_COLOR") != nullptr) {
        cfg.no_color = true;
    }

    auto require_value = [&](int& idx, std::string_view flag) -> Result<std::string_view> {
        if (idx + 1 >= argc) {
            return make_error(ErrorCode::InvalidArgument,
                              std::string("Missing value after flag ") + std::string(flag));
        }
        ++idx;
        return std::string_view(argv[idx]);
    };

    for (int i = 1; i < argc; ++i) {
        const std::string_view arg(argv[i]);
        if (arg == "-h" || arg == "--help") {
            cfg.show_help = true;
            return cfg;
        }
        if (arg == "-v" || arg == "--version") {
            cfg.show_version = true;
            return cfg;
        }
        if (arg == "-p" || arg == "--port") {
            auto val = require_value(i, arg);
            if (!val) return std::unexpected(val.error());
            auto port = parse_u16_arg(*val);
            if (!port) return std::unexpected(port.error());
            if (*port == 0) {
                return make_error(ErrorCode::InvalidArgument, "Port must be between 1 and 65535");
            }
            cfg.port = *port;
        } else if (arg == "-H" || arg == "--host") {
            auto val = require_value(i, arg);
            if (!val) return std::unexpected(val.error());
            cfg.bind_host = std::string(*val);
        } else if (arg == "--pin") {
            auto val = require_value(i, arg);
            if (!val) return std::unexpected(val.error());
            if (val->size() < 4 || val->size() > 32) {
                return make_error(ErrorCode::InvalidArgument, "PIN must be 4..32 characters");
            }
            cfg.custom_pin = std::string(*val);
        } else if (arg == "--read-only" || arg == "--ro") {
            cfg.security_mode = SecurityMode::ReadOnly;
        } else if (arg == "--lock") {
            cfg.security_mode = SecurityMode::Locked;
        } else if (arg == "--open-rw") {
            cfg.security_mode = SecurityMode::OpenRW;
        } else if (arg == "--show-hidden") {
            cfg.show_hidden = true;
        } else if (arg == "--no-discovery") {
            cfg.enable_discovery = false;
        } else if (arg == "--no-qr") {
            cfg.no_qr = true;
        } else if (arg == "--no-banner") {
            cfg.no_banner = true;
        } else if (arg == "--no-scan") {
            cfg.no_scan = true;
        } else if (arg == "--allow-host") {
            auto val = require_value(i, arg);
            if (!val) return std::unexpected(val.error());
            if (val->empty() || val->size() > 255) {
                return make_error(ErrorCode::InvalidArgument, "Host allow-list entry must be 1..255 bytes");
            }
            cfg.extra_allowed_hosts.emplace_back(*val);
        } else if (arg == "--json-logs") {
            cfg.json_logs = true;
        } else if (arg == "--no-color") {
            cfg.no_color = true;
        } else if (arg == "-q" || arg == "--quiet") {
            cfg.quiet = true;
        } else if (arg == "--max-upload") {
            auto val = require_value(i, arg);
            if (!val) return std::unexpected(val.error());
            auto sz = parse_size_arg(*val);
            if (!sz) return std::unexpected(sz.error());
            cfg.max_upload_bytes = *sz;
        } else if (arg == "--threads") {
            auto val = require_value(i, arg);
            if (!val) return std::unexpected(val.error());
            auto t = parse_u16_arg(*val);
            if (!t) return std::unexpected(t.error());
            if (*t == 0 || *t > 64) {
                return make_error(ErrorCode::InvalidArgument, "Threads must be 1..64");
            }
            cfg.worker_threads = static_cast<size_t>(*t);
        } else if (arg == "--log-level") {
            auto val = require_value(i, arg);
            if (!val) return std::unexpected(val.error());
            const std::string lower = to_lower_ascii(*val);
            if (lower == "trace") cfg.log_level = LogLevel::Trace;
            else if (lower == "debug") cfg.log_level = LogLevel::Debug;
            else if (lower == "info") cfg.log_level = LogLevel::Info;
            else if (lower == "warn") cfg.log_level = LogLevel::Warn;
            else if (lower == "error") cfg.log_level = LogLevel::Error;
            else if (lower == "sec" || lower == "security") cfg.log_level = LogLevel::Security;
            else return make_error(ErrorCode::InvalidArgument, "Unknown log level");
        } else if (!arg.empty() && arg.front() == '-') {
            return make_error(ErrorCode::InvalidArgument, std::string("Unknown flag: ") + std::string(arg));
        } else {
            return make_error(
                ErrorCode::InvalidArgument,
                "Unexpected positional argument. By security design, start the binary inside the folder you want to host.");
        }
    }
    return cfg;
}

}  // namespace aegislan
