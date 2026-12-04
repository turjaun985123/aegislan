#pragma once

#include "auth.hpp"
#include "config.hpp"
#include "http_parser.hpp"
#include "http_types.hpp"
#include "logger.hpp"
#include "net_utils.hpp"
#include "safe_vfs.hpp"

#include <chrono>
#include <condition_variable>
#include <mutex>
#include <optional>
#include <thread>
#include <string>
#include <string_view>
#include <unordered_map>
#include <vector>

namespace aegislan {

class Router {
public:
    Router(const ServerConfig& cfg,
           const SafeVfs& vfs,
           AuthManager& auth,
           Logger& logger,
           ServerStats& stats,
           std::vector<LanInterface> interfaces,
           std::string hostname);
    ~Router();

    // Blocking census for the startup housekeeping thread: computes (or
    // waits for the in-flight background computation) off the request path.
    void warm_summary() const;

    // client_fd is required only for streaming uploads.
    [[nodiscard]] HttpResponse handle(const HttpRequest& req,
                                      plat::sock_t client_fd,
                                      std::string_view client_ip);

    [[nodiscard]] bool host_allowed(std::string_view host_header) const;
    [[nodiscard]] std::string primary_url() const;
    // Pairing payload v1 (W1 contracts §1): mints a fresh single-use ticket
    // via auth_ and builds
    //   aegislan://pair?v=1&url=<pct-enc primary_url>&t=<ticket>&sid=<sid>
    // plus "&n=<pct-enc hostname>" only while the total stays within the
    // QR budget (kMaxPairPayloadBytes). If the v1 payload still exceeds the
    // budget (e.g. a long IPv6 URL), returns the legacy primary_url()
    // string instead (documented fallback — QR stays URL-only + PIN).
    // Returns nullopt only when minting fails (CSPRNG, fail-closed §2).
    [[nodiscard]] std::optional<std::string> build_pair_payload() const;
    // Server identity (W1 contracts §1): 16 CSPRNG bytes, hex (32 chars),
    // generated at construction. Empty iff the CSPRNG failed; the startup
    // path must refuse to start in that case (fail-closed, §2).
    [[nodiscard]] const std::string& instance_id() const noexcept { return instance_id_; }
    [[nodiscard]] std::string sid() const {
        return instance_id_.size() >= 8 ? instance_id_.substr(0, 8) : std::string{};
    }
    [[nodiscard]] bool identity_ok() const noexcept { return !instance_id_.empty(); }
    [[nodiscard]] const std::vector<std::string>& allowed_hosts() const noexcept {
        return allowed_hosts_;
    }

private:
    struct RequestContext {
        std::string token;
        bool authenticated{false};
        bool read_allowed{false};
        bool write_allowed{false};
    };

    [[nodiscard]] RequestContext make_context(const HttpRequest& req) const;
    [[nodiscard]] bool csrf_ok(const HttpRequest& req) const;
    [[nodiscard]] bool rate_limit_ok(std::string_view client_ip);

    [[nodiscard]] HttpResponse route(const HttpRequest& req,
                                     plat::sock_t client_fd,
                                     std::string_view client_ip,
                                     const RequestContext& ctx);

    [[nodiscard]] HttpResponse handle_info(const HttpRequest& req, const RequestContext& ctx);
    [[nodiscard]] HttpResponse handle_session(const HttpRequest& req, const RequestContext& ctx);
    [[nodiscard]] HttpResponse handle_auth(const HttpRequest& req,
                                           plat::sock_t client_fd,
                                           std::string_view client_ip);
    [[nodiscard]] HttpResponse handle_pair(const HttpRequest& req,
                                           plat::sock_t client_fd,
                                           std::string_view client_ip);
    [[nodiscard]] HttpResponse handle_pair_ticket(const HttpRequest& req,
                                                  std::string_view client_ip,
                                                  const RequestContext& ctx);
    [[nodiscard]] HttpResponse handle_logout(const HttpRequest& req);
    [[nodiscard]] HttpResponse handle_list(const HttpRequest& req, const RequestContext& ctx);
    [[nodiscard]] HttpResponse handle_search(const HttpRequest& req, const RequestContext& ctx);
    [[nodiscard]] HttpResponse handle_file(const HttpRequest& req, const RequestContext& ctx);
    [[nodiscard]] HttpResponse handle_preview(const HttpRequest& req, const RequestContext& ctx);
    [[nodiscard]] HttpResponse handle_upload(const HttpRequest& req,
                                             plat::sock_t client_fd,
                                             std::string_view client_ip,
                                             const RequestContext& ctx);
    [[nodiscard]] HttpResponse handle_mkdir(const HttpRequest& req,
                                            plat::sock_t client_fd,
                                            const RequestContext& ctx);
    [[nodiscard]] HttpResponse handle_rename(const HttpRequest& req,
                                             plat::sock_t client_fd,
                                             const RequestContext& ctx);
    [[nodiscard]] HttpResponse handle_delete(const HttpRequest& req, std::string_view client_ip,
                                             const RequestContext& ctx);
    [[nodiscard]] HttpResponse handle_logs(const HttpRequest& req, const RequestContext& ctx);
    [[nodiscard]] HttpResponse handle_qr(const HttpRequest& req, const RequestContext& ctx);
    [[nodiscard]] HttpResponse handle_asset(std::string_view path, const HttpRequest& req);
    [[nodiscard]] HttpResponse handle_not_found(const HttpRequest& req);

    [[nodiscard]] HttpResponse json_error(uint16_t status,
                                          std::string_view code,
                                          std::string_view message,
                                          bool close = false) const;
    [[nodiscard]] HttpResponse json_ok(std::string body, uint16_t status = 200) const;
    [[nodiscard]] bool require_read(const RequestContext& ctx, HttpResponse& out) const;
    [[nodiscard]] bool require_write(const RequestContext& ctx, HttpResponse& out) const;

    // Caller must hold summary_mutex_. No-op while a census is in flight.
    void start_summary_worker_locked() const;
    [[nodiscard]] std::optional<std::string> query_path(const HttpRequest& req,
                                                        std::string_view fallback) const;
    [[nodiscard]] std::string entry_json(const FileEntry& entry) const;
    [[nodiscard]] static std::string file_kind(const FileEntry& entry);
    // Vault census (v2.2.2): the full-vault walk NEVER runs on a request
    // path any more. cached_summary() returns the last completed census
    // (possibly stale; a background refresh is triggered when it ages out)
    // and reports summary_pending() == true until the first census lands.
    [[nodiscard]] FolderSummary cached_summary() const;
    [[nodiscard]] bool summary_pending() const;
    [[nodiscard]] bool is_allowed_host(std::string_view host) const;
    [[nodiscard]] static std::string content_disposition(std::string_view filename,
                                                         bool attachment);
    [[nodiscard]] static std::string make_etag(uint64_t size, int64_t mtime_ms);
    [[nodiscard]] static std::string http_date(int64_t epoch_ms);
    [[nodiscard]] static std::string url_for(std::string_view ip, uint16_t port);
    void log_vfs_denial(std::string_view client_ip,
                        std::string_view path,
                        const Error& error) const;

    const ServerConfig& cfg_;
    const SafeVfs& vfs_;
    AuthManager& auth_;
    Logger& logger_;
    ServerStats& stats_;
    std::vector<LanInterface> interfaces_;
    std::string hostname_;
    std::vector<std::string> allowed_hosts_;
    std::string primary_url_;
    std::string instance_id_;

    mutable std::mutex summary_mutex_;
    mutable std::condition_variable summary_cv_;
    mutable std::optional<FolderSummary> summary_cache_;
    mutable std::chrono::steady_clock::time_point summary_cached_at_{};
    mutable bool summary_computing_{false};
    mutable std::thread summary_worker_;

    mutable std::mutex rate_mutex_;
    struct RateBucket {
        double tokens{300.0};
        std::chrono::steady_clock::time_point last{std::chrono::steady_clock::now()};
    };
    mutable std::unordered_map<std::string, RateBucket> rate_buckets_;
};

}  // namespace aegislan
