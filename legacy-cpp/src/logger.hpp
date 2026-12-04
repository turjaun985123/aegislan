#pragma once

#include "config.hpp"
#include "safe_types.hpp"

#include <chrono>
#include <cstdint>
#include <deque>
#include <mutex>
#include <string>
#include <string_view>
#include <vector>

namespace aegislan {

struct AuditEntry {
    uint64_t id{0};
    int64_t timestamp_ms{0};
    std::string timestamp_iso;
    LogLevel level{LogLevel::Info};
    std::string category;
    std::string client_ip;
    std::string method;
    uint16_t status{0};
    std::string path;
    std::string detail;
    double latency_ms{0.0};
    uint64_t bytes{0};
};

class Logger {
public:
    Logger(LogLevel min_level, bool json_mode, bool use_color, bool quiet);

    void log(LogLevel level,
             std::string_view category,
             std::string_view message);

    void log_http(LogLevel level,
                  std::string_view client_ip,
                  std::string_view method,
                  uint16_t status,
                  std::string_view path,
                  uint64_t bytes,
                  double latency_ms,
                  std::string_view detail = "");

    void log_security(std::string_view category,
                      std::string_view client_ip,
                      std::string_view path,
                      std::string_view detail);

    [[nodiscard]] std::vector<AuditEntry> recent_audit(size_t max_items = 100) const;

    [[nodiscard]] bool color_enabled() const noexcept { return use_color_; }

private:
    static constexpr size_t kMaxAuditEntries = 200;

    void emit_locked(const AuditEntry& entry);
    [[nodiscard]] static std::string_view level_label(LogLevel lvl) noexcept;

    mutable std::mutex mutex_;
    LogLevel min_level_;
    bool json_mode_;
    bool use_color_;
    bool quiet_;
    uint64_t next_id_{1};
    std::deque<AuditEntry> audit_ring_;
};

}  // namespace aegislan
