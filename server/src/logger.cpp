#include "logger.hpp"

#include "plat_compat.hpp"

#include <cstdio>
#include <ctime>
#include <iomanip>
#include <iostream>
#include <sstream>

namespace aegislan {

namespace {

struct TimeParts {
    int64_t epoch_ms{0};
    std::string local_hms_ms;
    std::string utc_iso;
};

[[nodiscard]] TimeParts current_time_parts() {
    const auto now = std::chrono::system_clock::now();
    const auto ms_since_epoch =
        std::chrono::duration_cast<std::chrono::milliseconds>(now.time_since_epoch()).count();
    const std::time_t secs = static_cast<std::time_t>(ms_since_epoch / 1000);
    const int ms = static_cast<int>(ms_since_epoch % 1000);

    std::tm local_tm{};
    std::tm utc_tm{};
    (void)plat::localtime_safe(secs, local_tm);
    (void)plat::gmtime_safe(secs, utc_tm);

    std::array<char, 32> hms_buf{};
    std::snprintf(hms_buf.data(), hms_buf.size(), "%02d:%02d:%02d.%03d",
                  local_tm.tm_hour, local_tm.tm_min, local_tm.tm_sec, ms);

    std::array<char, 96> iso_buf{};
    std::snprintf(iso_buf.data(), iso_buf.size(), "%04d-%02d-%02dT%02d:%02d:%02d.%03dZ",
                  utc_tm.tm_year + 1900, utc_tm.tm_mon + 1, utc_tm.tm_mday,
                  utc_tm.tm_hour, utc_tm.tm_min, utc_tm.tm_sec, ms);

    return TimeParts{ms_since_epoch, std::string(hms_buf.data()), std::string(iso_buf.data())};
}

[[nodiscard]] std::string_view level_ansi_color(LogLevel lvl) noexcept {
    switch (lvl) {
        case LogLevel::Trace: return "\x1b[38;5;244m";
        case LogLevel::Debug: return "\x1b[38;5;110m";
        case LogLevel::Info: return "\x1b[38;5;45m";
        case LogLevel::Warn: return "\x1b[38;5;220m";
        case LogLevel::Error: return "\x1b[1;38;5;203m";
        case LogLevel::Security: return "\x1b[1;38;5;208m";
    }
    return "\x1b[0m";
}

[[nodiscard]] std::string_view status_ansi_color(uint16_t status) noexcept {
    if (status >= 500) return "\x1b[1;38;5;203m";
    if (status >= 400) return "\x1b[38;5;214m";
    if (status >= 300) return "\x1b[38;5;141m";
    if (status >= 200) return "\x1b[38;5;84m";
    return "\x1b[38;5;250m";
}

[[nodiscard]] std::string_view method_ansi_color(std::string_view method) noexcept {
    if (method == "GET") return "\x1b[38;5;75m";
    if (method == "POST") return "\x1b[38;5;114m";
    if (method == "DELETE") return "\x1b[38;5;203m";
    if (method == "HEAD") return "\x1b[38;5;147m";
    return "\x1b[38;5;250m";
}

}  // namespace

Logger::Logger(LogLevel min_level, bool json_mode, bool use_color, bool quiet)
    : min_level_(min_level), json_mode_(json_mode), use_color_(use_color), quiet_(quiet) {}

std::string_view Logger::level_label(LogLevel lvl) noexcept {
    switch (lvl) {
        case LogLevel::Trace: return "TRACE";
        case LogLevel::Debug: return "DEBUG";
        case LogLevel::Info: return "INFO ";
        case LogLevel::Warn: return "WARN ";
        case LogLevel::Error: return "ERROR";
        case LogLevel::Security: return "SEC  ";
    }
    return "INFO ";
}

void Logger::log(LogLevel level, std::string_view category, std::string_view message) {
    const auto tp = current_time_parts();
    std::lock_guard lock(mutex_);
    AuditEntry entry;
    entry.id = next_id_++;
    entry.timestamp_ms = tp.epoch_ms;
    entry.timestamp_iso = tp.utc_iso;
    entry.level = level;
    entry.category = sanitize_log_text(category, 24);
    entry.detail = sanitize_log_text(message, 400);

    if (static_cast<int>(level) >= static_cast<int>(min_level_) && !quiet_) {
        if (json_mode_) {
            emit_locked(entry);
        } else {
            std::ostringstream oss;
            if (use_color_) {
                oss << "\x1b[38;5;242m" << tp.local_hms_ms << "\x1b[0m "
                    << level_ansi_color(level) << '[' << level_label(level) << "]\x1b[0m "
                    << "\x1b[38;5;147m[" << std::left << std::setw(4) << entry.category << "]\x1b[0m "
                    << entry.detail << '\n';
            } else {
                oss << tp.local_hms_ms << " [" << level_label(level) << "] ["
                    << std::left << std::setw(4) << entry.category << "] "
                    << entry.detail << '\n';
            }
            std::cout << oss.str() << std::flush;
        }
    }

    audit_ring_.push_back(std::move(entry));
    while (audit_ring_.size() > kMaxAuditEntries) {
        audit_ring_.pop_front();
    }
}

void Logger::log_http(LogLevel level,
                      std::string_view client_ip,
                      std::string_view method,
                      uint16_t status,
                      std::string_view path,
                      uint64_t bytes,
                      double latency_ms,
                      std::string_view detail) {
    const auto tp = current_time_parts();
    std::lock_guard lock(mutex_);
    AuditEntry entry;
    entry.id = next_id_++;
    entry.timestamp_ms = tp.epoch_ms;
    entry.timestamp_iso = tp.utc_iso;
    entry.level = level;
    entry.category = "HTTP";
    entry.client_ip = sanitize_log_text(client_ip, 64);
    entry.method = sanitize_log_text(method, 16);
    entry.status = status;
    entry.path = sanitize_log_text(path, 220);
    entry.detail = sanitize_log_text(detail, 180);
    entry.latency_ms = latency_ms;
    entry.bytes = bytes;

    if (static_cast<int>(level) >= static_cast<int>(min_level_) && !quiet_) {
        if (json_mode_) {
            emit_locked(entry);
        } else {
            std::ostringstream lat_ss;
            lat_ss << std::fixed << std::setprecision(latency_ms < 10.0 ? 2 : 1) << latency_ms << "ms";
            const std::string size_str = format_bytes(bytes);

            std::ostringstream oss;
            if (use_color_) {
                oss << "\x1b[38;5;242m" << tp.local_hms_ms << "\x1b[0m "
                    << level_ansi_color(level) << '[' << level_label(level) << "]\x1b[0m "
                    << "\x1b[38;5;245m" << std::left << std::setw(15) << entry.client_ip << "\x1b[0m "
                    << method_ansi_color(entry.method) << std::left << std::setw(6) << entry.method << "\x1b[0m "
                    << status_ansi_color(status) << std::setw(3) << status << "\x1b[0m  "
                    << entry.path << "  \x1b[38;5;244m(" << size_str << " · " << lat_ss.str() << ")\x1b[0m";
                if (!entry.detail.empty()) {
                    oss << "  \x1b[38;5;214m" << entry.detail << "\x1b[0m";
                }
                oss << '\n';
            } else {
                oss << tp.local_hms_ms << " [" << level_label(level) << "] "
                    << std::left << std::setw(15) << entry.client_ip << ' '
                    << std::left << std::setw(6) << entry.method << ' '
                    << std::setw(3) << status << "  "
                    << entry.path << "  (" << size_str << " | " << lat_ss.str() << ')';
                if (!entry.detail.empty()) {
                    oss << "  [" << entry.detail << ']';
                }
                oss << '\n';
            }
            std::cout << oss.str() << std::flush;
        }
    }

    audit_ring_.push_back(std::move(entry));
    while (audit_ring_.size() > kMaxAuditEntries) {
        audit_ring_.pop_front();
    }
}

void Logger::log_security(std::string_view category,
                          std::string_view client_ip,
                          std::string_view path,
                          std::string_view detail) {
    const auto tp = current_time_parts();
    std::lock_guard lock(mutex_);
    AuditEntry entry;
    entry.id = next_id_++;
    entry.timestamp_ms = tp.epoch_ms;
    entry.timestamp_iso = tp.utc_iso;
    entry.level = LogLevel::Security;
    entry.category = sanitize_log_text(category, 24);
    entry.client_ip = sanitize_log_text(client_ip, 64);
    entry.path = sanitize_log_text(path, 220);
    entry.detail = sanitize_log_text(detail, 260);

    if (!quiet_) {
        if (json_mode_) {
            emit_locked(entry);
        } else {
            std::ostringstream oss;
            if (use_color_) {
                oss << "\x1b[38;5;242m" << tp.local_hms_ms << "\x1b[0m "
                    << "\x1b[1;38;5;208m[SEC  ]\x1b[0m "
                    << "\x1b[38;5;208m[" << std::left << std::setw(4) << entry.category << "]\x1b[0m "
                    << "\x1b[38;5;245m" << std::left << std::setw(15) << entry.client_ip << "\x1b[0m "
                    << entry.detail;
                if (!entry.path.empty()) {
                    oss << "  \x1b[38;5;244mpath=" << entry.path << "\x1b[0m";
                }
                oss << '\n';
            } else {
                oss << tp.local_hms_ms << " [SEC  ] [" << std::left << std::setw(4) << entry.category
                    << "] " << std::left << std::setw(15) << entry.client_ip << ' ' << entry.detail;
                if (!entry.path.empty()) {
                    oss << " path=" << entry.path;
                }
                oss << '\n';
            }
            std::cout << oss.str() << std::flush;
        }
    }

    audit_ring_.push_back(std::move(entry));
    while (audit_ring_.size() > kMaxAuditEntries) {
        audit_ring_.pop_front();
    }
}

std::vector<AuditEntry> Logger::recent_audit(size_t max_items) const {
    std::lock_guard lock(mutex_);
    const size_t count = std::min(max_items, audit_ring_.size());
    std::vector<AuditEntry> out;
    out.reserve(count);
    const size_t start = audit_ring_.size() - count;
    for (size_t i = start; i < audit_ring_.size(); ++i) {
        out.push_back(audit_ring_[i]);
    }
    return out;
}

void Logger::emit_locked(const AuditEntry& entry) {
    std::ostringstream oss;
    oss << "{\"id\":" << entry.id
        << ",\"ts\":\"" << json_escape(entry.timestamp_iso) << '"'
        << ",\"level\":\"" << json_escape(level_label(entry.level)) << '"'
        << ",\"category\":\"" << json_escape(entry.category) << '"';
    if (!entry.client_ip.empty()) {
        oss << ",\"ip\":\"" << json_escape(entry.client_ip) << '"';
    }
    if (!entry.method.empty()) {
        oss << ",\"method\":\"" << json_escape(entry.method) << '"';
    }
    if (entry.status != 0) {
        oss << ",\"status\":" << entry.status;
    }
    if (!entry.path.empty()) {
        oss << ",\"path\":\"" << json_escape(entry.path) << '"';
    }
    if (entry.bytes > 0) {
        oss << ",\"bytes\":" << entry.bytes;
    }
    if (entry.latency_ms > 0.0) {
        oss << ",\"latency_ms\":" << std::fixed << std::setprecision(2) << entry.latency_ms;
    }
    if (!entry.detail.empty()) {
        oss << ",\"detail\":\"" << json_escape(entry.detail) << '"';
    }
    oss << "}\n";
    std::cout << oss.str() << std::flush;
}

}  // namespace aegislan
