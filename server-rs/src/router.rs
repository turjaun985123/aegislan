//! Port of the C++ `router.cpp`: the global request pipeline (Host gate →
//! global rate limit → CSRF gate → routing), every /api endpoint, the
//! background vault census, static asset serving, and the pairing-payload
//! builder shared by /api/pair/ticket, /api/qr.svg and the terminal QR.

use crate::assets::{self, Asset};
use crate::auth::{AuthError, AuthManager, PairError};
use crate::config::{format_bytes, security_mode_name, SecurityMode, ServerConfig, APP_VERSION};
use crate::http::{
    parse_flat_json_object, parse_query_string, parse_single_byte_range, read_bounded_body,
    recv_some_timeout, HttpRequest, HttpResponse, ServerStats,
};
use crate::logger::{level_name, Logger};
use crate::netutil::{primary_lan_interface, LanInterface};
use crate::qr::QrCode;
use crate::util::{
    bytes_to_hex, csprng_bytes, http_date, json_str, parse_http_date, to_lower_ascii, trim_ascii,
};
use crate::vfs::{ErrorCode, FileEntry, SafeVfs, VfsError};
use std::collections::{HashMap, VecDeque};
use std::os::unix::io::RawFd;
use std::sync::atomic::Ordering;
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

const MAX_LIST_ENTRIES: usize = 10000;
const MAX_SEARCH_RESULTS: usize = 200;
const MAX_SEARCH_VISITED: usize = 8000;
const MAX_SEARCH_DEPTH: i32 = 8;
const MAX_PREVIEW_BYTES: u64 = 256 * 1024;
const MAX_UPLOAD_CHUNK: usize = 64 * 1024;
const MIN_UPLOAD_BYTES_PER_SEC: u64 = 16 * 1024;
const MIN_UPLOAD_DEADLINE_SEC: i64 = 60;
const MAX_PAIR_PAYLOAD_BYTES: usize = 130;
const PAIR_TICKET_TTL_SEC: u64 = 300;

fn pct_encode(input: &str) -> String {
    const HEX: &[u8; 16] = b"0123456789ABCDEF";
    let mut out = String::with_capacity(input.len());
    for &c in input.as_bytes() {
        let unreserved = c.is_ascii_alphanumeric() || matches!(c, b'-' | b'.' | b'_' | b'~');
        if unreserved {
            out.push(c as char);
        } else {
            out.push('%');
            out.push(HEX[(c >> 4) as usize] as char);
            out.push(HEX[(c & 0x0f) as usize] as char);
        }
    }
    out
}

fn fnv1a(data: &[u8]) -> u64 {
    let mut hash: u64 = 1469598103934665603;
    for &c in data {
        hash ^= c as u64;
        hash = hash.wrapping_mul(1099511628211);
    }
    hash
}

fn is_active_content(mime: &str) -> bool {
    mime.starts_with("text/html")
        || mime.starts_with("image/svg")
        || mime.starts_with("application/xml")
        || mime.starts_with("text/xml")
        || mime.starts_with("application/javascript")
        || mime.starts_with("text/javascript")
        || mime.starts_with("text/css")
}

fn is_textual_mime(mime: &str) -> bool {
    mime.starts_with("text/")
        || mime.starts_with("application/json")
        || mime.starts_with("application/xml")
        || mime.starts_with("application/javascript")
        || mime == "image/svg+xml"
}

fn sanitize_utf8(input: &[u8], max_bytes: usize) -> String {
    let mut out: Vec<u8> = Vec::with_capacity(input.len().min(max_bytes));
    let mut i = 0usize;
    while i < input.len() && out.len() < max_bytes {
        let c = input[i];
        if c < 0x80 {
            if c == b'\n' || c == b'\r' || c == b'\t' || (c >= 0x20 && c != 0x7f) {
                out.push(c);
            } else {
                out.push(b' ');
            }
            i += 1;
            continue;
        }
        let need = if (c & 0xE0) == 0xC0 {
            1
        } else if (c & 0xF0) == 0xE0 {
            2
        } else if (c & 0xF8) == 0xF0 {
            3
        } else {
            0
        };
        let mut valid = need != 0 && i + need < input.len();
        if valid {
            for j in 1..=need {
                if (input[i + j] & 0xC0) != 0x80 {
                    valid = false;
                    break;
                }
            }
        }
        if valid {
            out.extend_from_slice(&input[i..i + need + 1]);
            i += need + 1;
        } else {
            out.extend_from_slice(&[0xEF, 0xBF, 0xBD]);
            i += 1;
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn mime_error_code(code: ErrorCode) -> &'static str {
    match code {
        ErrorCode::Ok => "OK",
        ErrorCode::NotFound => "NOT_FOUND",
        ErrorCode::PermissionDenied => "PERMISSION_DENIED",
        ErrorCode::PathTraversal => "PATH_TRAVERSAL",
        ErrorCode::SymlinkBlocked => "SYMLINK_BLOCKED",
        ErrorCode::HiddenBlocked => "HIDDEN_BLOCKED",
        ErrorCode::Forbidden => "FORBIDDEN",
        ErrorCode::AlreadyExists => "ALREADY_EXISTS",
        ErrorCode::NotDirectory => "NOT_A_DIRECTORY",
        ErrorCode::NotRegularFile => "NOT_A_FILE",
        ErrorCode::PayloadTooLarge => "PAYLOAD_TOO_LARGE",
        ErrorCode::BadRequest => "BAD_REQUEST",
        ErrorCode::Unauthorized => "UNAUTHORIZED",
        ErrorCode::RateLimited => "RATE_LIMITED",
        ErrorCode::Timeout => "TIMEOUT",
        ErrorCode::InvalidArgument => "INVALID_ARGUMENT",
        ErrorCode::IoError => "IO_ERROR",
        ErrorCode::InternalError => "INTERNAL_ERROR",
    }
}

fn status_for_error(code: ErrorCode) -> u16 {
    match code {
        ErrorCode::Ok => 200,
        ErrorCode::NotFound => 404,
        ErrorCode::PermissionDenied => 403,
        ErrorCode::PathTraversal => 403,
        ErrorCode::SymlinkBlocked => 403,
        ErrorCode::HiddenBlocked => 404,
        ErrorCode::Forbidden => 403,
        ErrorCode::AlreadyExists => 409,
        ErrorCode::NotDirectory => 400,
        ErrorCode::NotRegularFile => 400,
        ErrorCode::PayloadTooLarge => 413,
        ErrorCode::BadRequest => 400,
        ErrorCode::Unauthorized => 401,
        ErrorCode::RateLimited => 429,
        ErrorCode::Timeout => 408,
        ErrorCode::InvalidArgument => 400,
        ErrorCode::IoError => 500,
        ErrorCode::InternalError => 500,
    }
}

fn trim_path(raw: &str) -> String {
    let mut out = raw.to_string();
    while out.len() > 1 && out.ends_with('/') {
        out.pop();
    }
    out
}

fn parent_path(path: &str) -> String {
    if path.is_empty() || path == "/" {
        return "/".to_string();
    }
    match path.rfind('/') {
        None => "/".to_string(),
        Some(0) => "/".to_string(),
        Some(i) => path[..i].to_string(),
    }
}

fn trim_sv(s: &str) -> &str {
    s.trim_matches(|c| c == ' ' || c == '\t')
}

fn etag_list_matches(header: &str, etag: &str) -> bool {
    for token in header.split(',') {
        let mut token = trim_sv(token);
        if let Some(stripped) = token.strip_prefix("W/") {
            token = trim_sv(stripped);
        }
        if token == "*" || token == etag {
            return true;
        }
    }
    false
}

fn all_digits(s: &str) -> bool {
    !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit())
}

fn parse_u64_saturating(s: &str) -> u64 {
    let mut value: u64 = 0;
    for c in s.bytes() {
        let digit = (c - b'0') as u64;
        if value > (u64::MAX - digit) / 10 {
            return u64::MAX;
        }
        value = value * 10 + digit;
    }
    value
}

enum RangeDecision {
    Ignore,
    Use(u64, u64),
    Unsatisfiable,
}

fn classify_range(header: &str, file_size: u64) -> RangeDecision {
    let h = trim_sv(header);
    let eq = match h.find('=') {
        Some(i) => i,
        None => return RangeDecision::Ignore,
    };
    if to_lower_ascii(trim_sv(&h[..eq])) != "bytes" {
        return RangeDecision::Ignore;
    }
    let spec = trim_sv(&h[eq + 1..]);
    if spec.contains(',') {
        return RangeDecision::Ignore;
    }
    if let Some((start, end)) = parse_single_byte_range(header, file_size) {
        return RangeDecision::Use(start, end);
    }
    let dash = match spec.find('-') {
        Some(i) => i,
        None => return RangeDecision::Ignore,
    };
    if spec[dash + 1..].contains('-') {
        return RangeDecision::Ignore;
    }
    let first = trim_sv(&spec[..dash]);
    let last = trim_sv(&spec[dash + 1..]);
    if first.is_empty() && last.is_empty() {
        return RangeDecision::Ignore;
    }
    if (!first.is_empty() && !all_digits(first)) || (!last.is_empty() && !all_digits(last)) {
        return RangeDecision::Ignore;
    }
    if first.is_empty() {
        return RangeDecision::Ignore;
    }
    let start = parse_u64_saturating(first);
    if !last.is_empty() && parse_u64_saturating(last) < start {
        return RangeDecision::Ignore;
    }
    if file_size == 0 || start >= file_size {
        return RangeDecision::Unsatisfiable;
    }
    RangeDecision::Ignore
}

struct RateBucket {
    tokens: f64,
    last: Instant,
}

struct SummaryState {
    cache: Option<crate::vfs::FolderSummary>,
    cached_at: Instant,
    computing: bool,
    worker: Option<std::thread::JoinHandle<()>>,
}

pub struct Router {
    cfg: ServerConfig,
    vfs: Arc<SafeVfs>,
    auth: Arc<AuthManager>,
    logger: Arc<Logger>,
    stats: Arc<ServerStats>,
    interfaces: Vec<LanInterface>,
    hostname: String,
    instance_id: String,
    primary_url: String,
    allowed_hosts: Vec<String>,
    assets: Vec<Asset>,
    rate_buckets: Mutex<HashMap<String, RateBucket>>,
    summary: Arc<(Mutex<SummaryState>, Condvar)>,
}

struct RequestContext {
    token: String,
    authenticated: bool,
    read_allowed: bool,
    write_allowed: bool,
}

impl Router {
    pub fn new(
        cfg: ServerConfig,
        vfs: Arc<SafeVfs>,
        auth: Arc<AuthManager>,
        logger: Arc<Logger>,
        stats: Arc<ServerStats>,
        interfaces: Vec<LanInterface>,
        hostname: String,
    ) -> Router {
        let mut id_bytes = [0u8; 16];
        let instance_id = if csprng_bytes(&mut id_bytes) {
            bytes_to_hex(&id_bytes)
        } else {
            String::new()
        };
        let mut allowed_hosts: Vec<String> = Vec::new();
        let add_host = |host: &str, allowed: &mut Vec<String>| {
            let mut h = to_lower_ascii(host);
            while h.ends_with('.') {
                h.pop();
            }
            if h.is_empty() {
                return;
            }
            if !allowed.contains(&h) {
                allowed.push(h);
            }
        };
        add_host("localhost", &mut allowed_hosts);
        add_host("127.0.0.1", &mut allowed_hosts);
        add_host("::1", &mut allowed_hosts);
        add_host(&hostname, &mut allowed_hosts);
        add_host(&format!("{hostname}.local"), &mut allowed_hosts);
        if cfg.bind_host != "0.0.0.0" && cfg.bind_host != "::" && cfg.bind_host != "*" {
            add_host(&cfg.bind_host.clone(), &mut allowed_hosts);
        }
        for iface in &interfaces {
            add_host(&iface.ip.clone(), &mut allowed_hosts);
        }
        for host in &cfg.extra_allowed_hosts {
            add_host(&host.clone(), &mut allowed_hosts);
        }
        let url_ip = if cfg.bind_host != "0.0.0.0" && cfg.bind_host != "::" && cfg.bind_host != "*" {
            cfg.bind_host.clone()
        } else if let Some(primary) = primary_lan_interface(&interfaces) {
            primary.ip
        } else {
            "127.0.0.1".to_string()
        };
        let primary_url = Self::url_for(&url_ip, cfg.port);
        Router {
            cfg,
            vfs,
            auth,
            logger,
            stats,
            interfaces,
            hostname,
            instance_id,
            primary_url,
            allowed_hosts,
            assets: assets::assets(),
            rate_buckets: Mutex::new(HashMap::new()),
            summary: Arc::new((
                Mutex::new(SummaryState {
                    cache: None,
                    cached_at: Instant::now(),
                    computing: false,
                    worker: None,
                }),
                Condvar::new(),
            )),
        }
    }

    pub fn identity_ok(&self) -> bool {
        !self.instance_id.is_empty()
    }

    pub fn sid(&self) -> String {
        if self.instance_id.len() < 8 {
            String::new()
        } else {
            self.instance_id[..8].to_string()
        }
    }

    pub fn url_for(ip: &str, port: u16) -> String {
        if ip.contains(':') {
            format!("http://[{ip}]:{port}")
        } else {
            format!("http://{ip}:{port}")
        }
    }

    pub fn primary_url(&self) -> String {
        self.primary_url.clone()
    }

    pub fn allowed_hosts(&self) -> &[String] {
        &self.allowed_hosts
    }

    pub fn build_pair_payload(&self) -> Option<String> {
        let ticket = self.auth.mint_pairing_ticket()?;
        let mut payload = format!(
            "aegislan://pair?v=1&url={}&t={}&sid={}",
            pct_encode(&self.primary_url),
            ticket,
            self.sid()
        );
        if !self.hostname.is_empty() {
            let name_bytes = self.hostname.as_bytes();
            let truncated = &name_bytes[..name_bytes.len().min(20)];
            let truncated = String::from_utf8_lossy(truncated).into_owned();
            let with_name = format!("{payload}&n={}", pct_encode(&truncated));
            if with_name.len() <= MAX_PAIR_PAYLOAD_BYTES {
                payload = with_name;
            }
        }
        if payload.len() > MAX_PAIR_PAYLOAD_BYTES {
            return Some(self.primary_url());
        }
        Some(payload)
    }

    fn is_allowed_host(&self, host_header: &str) -> bool {
        let mut h = host_header
            .trim_matches(|c| c == ' ' || c == '\t')
            .to_string();
        while h.ends_with('.') {
            h.pop();
        }
        if h.is_empty() {
            return false;
        }
        let name = if let Some(rest) = h.strip_prefix('[') {
            match rest.find(']') {
                Some(i) => rest[..i].to_string(),
                None => return false,
            }
        } else {
            let first = h.find(':');
            let last = h.rfind(':');
            if first.is_some() && first == last {
                h[..first.unwrap()].to_string()
            } else {
                h.clone()
            }
        };
        let name = to_lower_ascii(&name);
        self.allowed_hosts.iter().any(|a| *a == name)
    }

    fn make_context(&self, req: &HttpRequest) -> RequestContext {
        let token = req.extract_auth_token();
        let authenticated = !token.is_empty() && self.auth.validate_token(&token);
        RequestContext {
            read_allowed: !self.auth.requires_read_auth() || authenticated,
            write_allowed: self.auth.write_allowed_by_mode()
                && (!self.auth.requires_write_auth() || authenticated),
            token,
            authenticated,
        }
    }

    fn csrf_ok(&self, req: &HttpRequest) -> bool {
        if req.method == "GET" || req.method == "HEAD" || req.method == "OPTIONS" {
            return true;
        }
        match req.header("x-aegislan") {
            Some(v) if v == "1" => {}
            _ => return false,
        }
        if let Some(origin) = req.header("origin") {
            let lower_origin = to_lower_ascii(origin);
            let scheme_end = match lower_origin.find("://") {
                Some(i) => i,
                None => return false,
            };
            let scheme = &lower_origin[..scheme_end];
            if scheme != "http" && scheme != "https" {
                return false;
            }
            let authority = &lower_origin[scheme_end + 3..];
            let host = match req.header("host") {
                Some(h) => h,
                None => return false,
            };
            let mut expected = to_lower_ascii(host);
            while expected.ends_with('.') {
                expected.pop();
            }
            if authority != expected {
                return false;
            }
        }
        if let Some(site) = req.header("sec-fetch-site") {
            let s = to_lower_ascii(site);
            if s != "same-origin" && s != "none" {
                return false;
            }
        }
        true
    }

    fn rate_limit_ok(&self, client_ip: &str) -> bool {
        let now = Instant::now();
        let mut buckets = self.rate_buckets.lock().unwrap();
        let bucket = buckets
            .entry(client_ip.to_string())
            .or_insert_with(|| RateBucket {
                tokens: 300.0,
                last: now,
            });
        let elapsed = now.duration_since(bucket.last).as_secs_f64();
        bucket.tokens = (bucket.tokens + elapsed * 100.0).min(400.0);
        bucket.last = now;
        if buckets.len() > 4096 {
            buckets.retain(|_, b| now.duration_since(b.last).as_secs() <= 60);
            while buckets.len() > 4096 {
                let key = buckets.keys().next().cloned();
                match key {
                    Some(k) => {
                        buckets.remove(&k);
                    }
                    None => break,
                }
            }
        }
        let bucket = buckets.get_mut(client_ip).unwrap();
        if bucket.tokens < 1.0 {
            self.stats.blocked.fetch_add(1, Ordering::Relaxed);
            return false;
        }
        bucket.tokens -= 1.0;
        true
    }

    fn log_vfs_denial(&self, client_ip: &str, path: &str, error: &VfsError) {
        match error.code {
            ErrorCode::PathTraversal
            | ErrorCode::SymlinkBlocked
            | ErrorCode::Forbidden
            | ErrorCode::PermissionDenied => {
                self.logger
                    .log_security("VFS", client_ip, path, &error.message);
            }
            _ => {}
        }
    }

    fn json_error(status: u16, code: &str, message: &str, close: bool) -> HttpResponse {
        let mut res = HttpResponse {
            status,
            close,
            ..Default::default()
        };
        res.body = format!(
            "{{\"ok\":false,\"error\":{},\"code\":{}}}",
            json_str(message),
            json_str(code)
        )
        .into_bytes();
        res.set_header("Cache-Control", "no-store");
        res
    }

    fn json_ok(body: String, status: u16) -> HttpResponse {
        let mut res = HttpResponse {
            status,
            ..Default::default()
        };
        res.body = body.into_bytes();
        res.set_header("Cache-Control", "no-store");
        res
    }

    fn require_read(&self, ctx: &RequestContext) -> Result<(), HttpResponse> {
        if ctx.read_allowed {
            return Ok(());
        }
        let mut res = Self::json_error(
            401,
            "UNAUTHORIZED",
            "Pairing is required to browse this vault",
            false,
        );
        res.set_header("WWW-Authenticate", "Bearer realm=\"aegislan\"");
        Err(res)
    }

    fn require_write(&self, ctx: &RequestContext) -> Result<(), HttpResponse> {
        if !self.auth.write_allowed_by_mode() {
            return Err(Self::json_error(
                403,
                "READ_ONLY",
                "This server is running in read-only mode",
                false,
            ));
        }
        if !ctx.write_allowed {
            let mut res = Self::json_error(
                401,
                "UNAUTHORIZED",
                "Enter the pairing PIN to make changes",
                false,
            );
            res.set_header("WWW-Authenticate", "Bearer realm=\"aegislan\"");
            return Err(res);
        }
        Ok(())
    }

    fn query_path(req: &HttpRequest, fallback: &str) -> Option<String> {
        let params = parse_query_string(&req.query);
        let path = params
            .get("path")
            .filter(|p| !p.is_empty())
            .cloned()
            .unwrap_or_else(|| fallback.to_string());
        if path.is_empty() || !path.starts_with('/') || path.len() > 2048 {
            return None;
        }
        Some(trim_path(&path))
    }

    // -- census ------------------------------------------------------------

    fn start_summary_worker_locked(&self, state: &mut SummaryState) {
        if state.computing {
            return;
        }
        if let Some(w) = state.worker.take() {
            let _ = w.join();
        }
        state.computing = true;
        let summary = self.summary.clone();
        let vfs = self.vfs.clone();
        state.worker = Some(std::thread::spawn(move || {
            let result = vfs.compute_summary(20000);
            let (lock, cv) = &*summary;
            let mut st = lock.lock().unwrap();
            st.cache = Some(result);
            st.cached_at = Instant::now();
            st.computing = false;
            cv.notify_all();
        }));
    }

    fn cached_summary(&self) -> crate::vfs::FolderSummary {
        let (lock, _) = &*self.summary;
        let mut state = lock.lock().unwrap();
        if let Some(cache) = state.cache {
            if state.cached_at.elapsed() < Duration::from_secs(60) {
                return cache;
            }
        }
        let snapshot = state.cache.unwrap_or_default();
        self.start_summary_worker_locked(&mut state);
        snapshot
    }

    fn summary_pending(&self) -> bool {
        let (lock, _) = &*self.summary;
        let state = lock.lock().unwrap();
        state.cache.is_none()
    }

    pub fn warm_summary(&self) {
        let (lock, cv) = &*self.summary;
        let mut state = lock.lock().unwrap();
        if let Some(_) = state.cache {
            if state.cached_at.elapsed() < Duration::from_secs(60) {
                return;
            }
        }
        self.start_summary_worker_locked(&mut state);
        while state.computing {
            state = cv.wait(state).unwrap();
        }
    }

    // -- pipeline ----------------------------------------------------------

    pub fn handle(&self, req: &mut HttpRequest, client_fd: RawFd, client_ip: &str) -> HttpResponse {
        self.stats.requests.fetch_add(1, Ordering::Relaxed);
        if !self.is_allowed_host(req.header("host").unwrap_or("")) {
            self.stats.errors.fetch_add(1, Ordering::Relaxed);
            return Self::json_error(
                421,
                "BAD_HOST",
                "Unrecognized Host header. Open the server by its LAN address.",
                false,
            );
        }
        if !self.rate_limit_ok(client_ip) {
            let mut res = Self::json_error(429, "RATE_LIMITED", "Too many requests. Slow down.", false);
            res.set_header("Retry-After", "1");
            return res;
        }
        if !self.csrf_ok(req) {
            self.stats.blocked.fetch_add(1, Ordering::Relaxed);
            self.logger.log_security(
                "CSRF",
                client_ip,
                &req.path.clone(),
                "blocked cross-site state-changing request",
            );
            return Self::json_error(403, "CSRF_BLOCKED", "Request origin rejected", false);
        }
        let ctx = self.make_context(req);
        let res = self.route(req, client_fd, client_ip, &ctx);
        if res.status >= 400 {
            self.stats.errors.fetch_add(1, Ordering::Relaxed);
        }
        res
    }

    fn route(
        &self,
        req: &mut HttpRequest,
        client_fd: RawFd,
        client_ip: &str,
        ctx: &RequestContext,
    ) -> HttpResponse {
        let path = req.path.clone();
        let method = req.method.clone();
        if path == "/healthz" {
            return Self::json_ok(
                format!(
                    "{{\"ok\":true,\"service\":\"aegislan\",\"version\":\"{APP_VERSION}\"}}"
                ),
                200,
            );
        }
        if path.starts_with("/api/") {
            let get = method == "GET" || method == "HEAD";
            match path.as_str() {
                "/api/health" => {
                    if !get {
                        return Self::method_not_allowed("Use GET");
                    }
                    return Self::json_ok(
                        format!(
                            "{{\"ok\":true,\"service\":\"aegislan\",\"version\":\"{APP_VERSION}\",\"uptime_sec\":{}}}",
                            self.stats.uptime_sec()
                        ),
                        200,
                    );
                }
                "/api/info" => {
                    if !get {
                        return Self::method_not_allowed("Use GET");
                    }
                    return self.handle_info(ctx);
                }
                "/api/session" => {
                    if !get {
                        return Self::method_not_allowed("Use GET");
                    }
                    return self.handle_session(ctx);
                }
                "/api/auth" => {
                    if method != "POST" {
                        return Self::method_not_allowed("Use POST");
                    }
                    return self.handle_auth(req, client_fd, client_ip);
                }
                "/api/pair" => {
                    if method != "POST" {
                        return Self::method_not_allowed("Use POST");
                    }
                    return self.handle_pair(req, client_fd, client_ip);
                }
                "/api/pair/ticket" => {
                    if method != "POST" {
                        return Self::method_not_allowed("Use POST");
                    }
                    return self.handle_pair_ticket(client_ip, ctx);
                }
                "/api/logout" => {
                    if method != "POST" {
                        return Self::method_not_allowed("Use POST");
                    }
                    return self.handle_logout(req);
                }
                "/api/list" => {
                    if !get {
                        return Self::method_not_allowed("Use GET");
                    }
                    return self.handle_list(req, ctx);
                }
                "/api/search" => {
                    if !get {
                        return Self::method_not_allowed("Use GET");
                    }
                    return self.handle_search(req, ctx);
                }
                "/api/file" => {
                    if method == "PUT" {
                        return self.handle_upload(req, client_fd, client_ip, ctx);
                    }
                    if get {
                        return self.handle_file(req, ctx);
                    }
                    return Self::method_not_allowed("Use GET, HEAD or PUT");
                }
                "/api/preview" => {
                    if !get {
                        return Self::method_not_allowed("Use GET");
                    }
                    return self.handle_preview(req, ctx);
                }
                "/api/logs" => {
                    if !get {
                        return Self::method_not_allowed("Use GET");
                    }
                    return self.handle_logs(req, ctx);
                }
                "/api/mkdir" => {
                    if method != "POST" {
                        return Self::method_not_allowed("Use POST");
                    }
                    return self.handle_mkdir(req, client_fd, ctx);
                }
                "/api/rename" => {
                    if method != "POST" {
                        return Self::method_not_allowed("Use POST");
                    }
                    return self.handle_rename(req, client_fd, ctx);
                }
                "/api/entry" => {
                    if method != "DELETE" {
                        return Self::method_not_allowed("Use DELETE");
                    }
                    return self.handle_delete(req, client_ip, ctx);
                }
                "/api/qr.svg" => {
                    if !get {
                        return Self::method_not_allowed("Use GET");
                    }
                    return self.handle_qr(ctx);
                }
                _ => {
                    return Self::json_error(404, "NOT_FOUND", "Unknown API endpoint", false);
                }
            }
        }
        if method == "GET" || method == "HEAD" {
            let asset_path: Option<&str> = match path.as_str() {
                "/" | "/index.html" => Some("/"),
                "/assets/app.css" => Some("/assets/app.css"),
                "/assets/app.js" => Some("/assets/app.js"),
                "/logo.svg" => Some("/logo.svg"),
                "/favicon.svg" | "/favicon.ico" => Some("/favicon.svg"),
                "/favicon-32.png" => Some("/favicon-32.png"),
                "/apple-touch-icon.png" => Some("/apple-touch-icon.png"),
                "/icon-192.png" => Some("/icon-192.png"),
                "/manifest.webmanifest" => Some("/manifest.webmanifest"),
                _ if path.starts_with("/assets/fonts/") => None,
                _ => {
                    return self.after_assets(req);
                }
            };
            if let Some(p) = asset_path {
                return self.handle_asset(p, req);
            }
            let p = path.clone();
            return self.handle_asset(&p, req);
        }
        self.after_assets(req)
    }

    fn after_assets(&self, req: &HttpRequest) -> HttpResponse {
        if req.method == "OPTIONS" || req.method == "TRACE" || req.method == "CONNECT" {
            return Self::json_error(405, "METHOD_NOT_ALLOWED", "Method not allowed", false);
        }
        self.handle_not_found(req)
    }

    fn method_not_allowed(msg: &str) -> HttpResponse {
        Self::json_error(405, "METHOD_NOT_ALLOWED", msg, false)
    }

    // -- handlers ----------------------------------------------------------

    fn handle_info(&self, ctx: &RequestContext) -> HttpResponse {
        let locked_view = self.auth.requires_read_auth() && !ctx.authenticated;
        let (summary, pending) = if locked_view {
            (crate::vfs::FolderSummary::default(), false)
        } else {
            let s = self.cached_summary();
            (s, self.summary_pending())
        };
        let b = |v: bool| if v { "true" } else { "false" };
        let mut out = String::new();
        out.push_str("{\"ok\":true");
        out.push_str(",\"app\":\"AegisLAN\"");
        out.push_str(&format!(",\"version\":\"{APP_VERSION}\""));
        out.push_str(&format!(",\"instance_id\":{}", json_str(&self.instance_id)));
        out.push_str(&format!(",\"sid\":{}", json_str(&self.sid())));
        out.push_str(&format!(
            ",\"hostname\":{}",
            json_str(if locked_view { "protected" } else { &self.hostname })
        ));
        out.push_str(&format!(
            ",\"root_name\":{}",
            json_str(if locked_view {
                "Protected vault"
            } else {
                self.vfs.root_name()
            })
        ));
        out.push_str(&format!(
            ",\"mode\":\"{}\"",
            security_mode_name(self.cfg.security_mode)
        ));
        out.push_str(&format!(",\"port\":{}", self.cfg.port));
        out.push_str(&format!(
            ",\"read_requires_auth\":{}",
            b(self.auth.requires_read_auth())
        ));
        out.push_str(&format!(
            ",\"write_requires_auth\":{}",
            b(self.auth.requires_write_auth())
        ));
        out.push_str(&format!(
            ",\"writes_enabled\":{}",
            b(self.auth.write_allowed_by_mode())
        ));
        out.push_str(&format!(
            ",\"requires_pin\":{}",
            b(self.auth.requires_read_auth() || self.auth.requires_write_auth())
        ));
        out.push_str(&format!(",\"authenticated\":{}", b(ctx.authenticated)));
        out.push_str(&format!(",\"can_write\":{}", b(ctx.write_allowed)));
        out.push_str(&format!(",\"upload_limit\":{}", self.cfg.max_upload_bytes));
        out.push_str(&format!(
            ",\"session_ttl_sec\":{}",
            AuthManager::session_ttl_sec()
        ));
        out.push_str(&format!(",\"uptime_sec\":{}", self.stats.uptime_sec()));
        out.push_str(&format!(",\"summary_pending\":{}", b(pending)));
        if pending {
            out.push_str(",\"summary\":null");
        } else {
            out.push_str(&format!(
                ",\"summary\":{{\"files\":{},\"dirs\":{},\"bytes\":{},\"truncated\":{}}}",
                summary.files,
                summary.dirs,
                summary.total_bytes,
                b(summary.truncated)
            ));
        }
        out.push_str(",\"urls\":[");
        let mut first = true;
        for iface in &self.interfaces {
            if !first {
                out.push(',');
            }
            out.push_str(&json_str(&Self::url_for(&iface.ip, self.cfg.port)));
            first = false;
        }
        if first {
            out.push_str(&json_str(&self.primary_url));
        }
        out.push_str("]}");
        Self::json_ok(out, 200)
    }

    fn handle_session(&self, ctx: &RequestContext) -> HttpResponse {
        let locked_view = self.auth.requires_read_auth() && !ctx.authenticated;
        let b = |v: bool| if v { "true" } else { "false" };
        let out = format!(
            "{{\"ok\":true,\"authenticated\":{},\"mode\":\"{}\",\"read_requires_auth\":{},\"write_requires_auth\":{},\"writes_enabled\":{},\"requires_pin\":{},\"can_write\":{},\"root_name\":{}}}",
            b(ctx.authenticated),
            security_mode_name(self.cfg.security_mode),
            b(self.auth.requires_read_auth()),
            b(self.auth.requires_write_auth()),
            b(self.auth.write_allowed_by_mode()),
            b(self.auth.requires_read_auth() || self.auth.requires_write_auth()),
            b(ctx.write_allowed),
            json_str(if locked_view {
                "Protected vault"
            } else {
                self.vfs.root_name()
            })
        );
        Self::json_ok(out, 200)
    }

    fn auth_success_response(token: &str) -> HttpResponse {
        let mut res = Self::json_ok(
            format!(
                "{{\"ok\":true,\"token\":{},\"expires_in\":{}}}",
                json_str(token),
                AuthManager::session_ttl_sec()
            ),
            200,
        );
        res.set_header(
            "Set-Cookie",
            &format!(
                "aegislan_token={token}; Path=/; HttpOnly; SameSite=Strict; Max-Age={}",
                AuthManager::session_ttl_sec()
            ),
        );
        res
    }

    fn handle_auth(
        &self,
        req: &mut HttpRequest,
        client_fd: RawFd,
        client_ip: &str,
    ) -> HttpResponse {
        let body = match read_bounded_body(client_fd, req, 4096, 5000) {
            Ok(b) => b,
            Err(_) => {
                return Self::json_error(400, "BAD_BODY", "Unable to read authentication payload", true)
            }
        };
        let parsed = match parse_flat_json_object(&body) {
            Ok(p) => p,
            Err(_) => {
                return Self::json_error(400, "BAD_JSON", "Expected a JSON object with a PIN", false)
            }
        };
        let pin = match parsed.get("pin") {
            Some(p) if !p.is_empty() => p.clone(),
            _ => return Self::json_error(400, "PIN_REQUIRED", "PIN is required", false),
        };
        match self.auth.authenticate(client_ip, &pin) {
            Ok(token) => {
                self.logger
                    .log_security("AUTH", client_ip, "/api/auth", "pairing accepted");
                Self::auth_success_response(&token)
            }
            Err(AuthError::InternalError) => {
                self.stats.auth_failures.fetch_add(1, Ordering::Relaxed);
                self.logger.log_security(
                    "AUTH",
                    client_ip,
                    "/api/auth",
                    "authentication unavailable",
                );
                Self::json_error(
                    503,
                    "AUTH_UNAVAILABLE",
                    "Authentication is temporarily unavailable",
                    false,
                )
            }
            Err(AuthError::RateLimited { retry_after_sec }) => {
                self.stats.auth_failures.fetch_add(1, Ordering::Relaxed);
                self.logger.log_security(
                    "AUTH",
                    client_ip,
                    "/api/auth",
                    "rate limited after repeated failures",
                );
                let mut res = Self::json_error(
                    429,
                    "RATE_LIMITED",
                    "Too many attempts. Try again shortly.",
                    false,
                );
                res.set_header("Retry-After", &retry_after_sec.max(1).to_string());
                res
            }
            Err(AuthError::InvalidCredentials) => {
                self.stats.auth_failures.fetch_add(1, Ordering::Relaxed);
                self.logger
                    .log_security("AUTH", client_ip, "/api/auth", "incorrect PIN");
                Self::json_error(401, "BAD_PIN", "That PIN is not correct", false)
            }
        }
    }

    fn handle_pair(
        &self,
        req: &mut HttpRequest,
        client_fd: RawFd,
        client_ip: &str,
    ) -> HttpResponse {
        let body = match read_bounded_body(client_fd, req, 4096, 5000) {
            Ok(b) => b,
            Err(_) => {
                return Self::json_error(400, "BAD_BODY", "Unable to read pairing payload", true)
            }
        };
        let parsed = match parse_flat_json_object(&body) {
            Ok(p) => p,
            Err(_) => {
                return Self::json_error(
                    400,
                    "BAD_JSON",
                    "Expected a JSON object with a pairing ticket",
                    false,
                )
            }
        };
        match parsed.get("sid") {
            Some(s) if *s == self.sid() => {}
            _ => {
                self.logger
                    .log_security("PAIR", client_ip, "/api/pair", "pairing ticket rejected");
                return Self::json_error(
                    401,
                    "SERVER_MISMATCH",
                    "This pairing code belongs to a different server",
                    false,
                );
            }
        }
        let ticket = match parsed.get("ticket") {
            Some(t) if !t.is_empty() => t.clone(),
            _ => {
                self.logger
                    .log_security("PAIR", client_ip, "/api/pair", "pairing ticket rejected");
                return Self::json_error(
                    401,
                    "PAIR_TICKET_INVALID",
                    "That pairing code is not valid",
                    false,
                );
            }
        };
        match self.auth.redeem_pairing_ticket(client_ip, &ticket) {
            Ok(token) => {
                self.logger
                    .log_security("PAIR", client_ip, "/api/pair", "pairing ticket accepted");
                Self::auth_success_response(&token)
            }
            Err(PairError::InternalError) => {
                self.stats.auth_failures.fetch_add(1, Ordering::Relaxed);
                self.logger
                    .log_security("PAIR", client_ip, "/api/pair", "pairing unavailable");
                Self::json_error(
                    503,
                    "AUTH_UNAVAILABLE",
                    "Pairing is temporarily unavailable",
                    false,
                )
            }
            Err(PairError::RateLimited { retry_after_sec }) => {
                self.stats.auth_failures.fetch_add(1, Ordering::Relaxed);
                self.logger.log_security(
                    "PAIR",
                    client_ip,
                    "/api/pair",
                    "rate limited after repeated failures",
                );
                let mut res = Self::json_error(
                    429,
                    "RATE_LIMITED",
                    "Too many attempts. Try again shortly.",
                    false,
                );
                res.set_header("Retry-After", &retry_after_sec.max(1).to_string());
                res
            }
            Err(PairError::InvalidTicket) => {
                self.stats.auth_failures.fetch_add(1, Ordering::Relaxed);
                self.logger
                    .log_security("PAIR", client_ip, "/api/pair", "pairing ticket rejected");
                Self::json_error(
                    401,
                    "PAIR_TICKET_INVALID",
                    "That pairing code is not valid",
                    false,
                )
            }
        }
    }

    fn handle_pair_ticket(&self, client_ip: &str, ctx: &RequestContext) -> HttpResponse {
        if !ctx.authenticated {
            let mut res = Self::json_error(
                401,
                "UNAUTHORIZED",
                "Unlock the vault to pair a device",
                false,
            );
            res.set_header("WWW-Authenticate", "Bearer realm=\"aegislan\"");
            return res;
        }
        match self.build_pair_payload() {
            None => {
                self.logger
                    .log_security("PAIR", client_ip, "/api/pair/ticket", "pairing unavailable");
                Self::json_error(
                    503,
                    "AUTH_UNAVAILABLE",
                    "Pairing is temporarily unavailable",
                    false,
                )
            }
            Some(payload) => {
                self.logger
                    .log_security("PAIR", client_ip, "/api/pair/ticket", "pairing ticket minted");
                Self::json_ok(
                    format!(
                        "{{\"ok\":true,\"payload\":{},\"expires_in\":{PAIR_TICKET_TTL_SEC}}}",
                        json_str(&payload)
                    ),
                    200,
                )
            }
        }
    }

    fn handle_logout(&self, req: &HttpRequest) -> HttpResponse {
        let token = req.extract_auth_token();
        self.auth.revoke_token(&token);
        let mut res = Self::json_ok("{\"ok\":true}".to_string(), 200);
        res.set_header(
            "Set-Cookie",
            "aegislan_token=; Path=/; HttpOnly; SameSite=Strict; Max-Age=0",
        );
        res
    }

    fn entry_json(entry: &FileEntry) -> String {
        format!(
            "{{\"name\":{},\"path\":{},\"is_dir\":{},\"size\":{},\"modified_ms\":{},\"mime\":{},\"kind\":{},\"previewable\":{}}}",
            json_str(&entry.name),
            json_str(&entry.rel_path),
            entry.is_dir,
            entry.size,
            entry.modified_ms,
            json_str(&entry.mime_type),
            json_str(&Self::file_kind(entry)),
            entry.previewable && !entry.is_dir
        )
    }

    fn file_kind(entry: &FileEntry) -> &'static str {
        if entry.is_dir {
            return "folder";
        }
        let mime = &entry.mime_type;
        if mime.starts_with("image/") {
            return "image";
        }
        if mime.starts_with("video/") {
            return "video";
        }
        if mime.starts_with("audio/") {
            return "audio";
        }
        if mime == "application/pdf" {
            return "pdf";
        }
        if mime == "application/zip" || mime == "application/x-tar" || mime == "application/gzip" {
            return "archive";
        }
        if mime == "application/vnd.android.package-archive" {
            return "apk";
        }
        if mime.starts_with("text/")
            || mime.starts_with("application/json")
            || mime.starts_with("application/xml")
            || mime.starts_with("application/javascript")
        {
            const CODE_EXT: [&str; 18] = [
                ".c", ".cc", ".cpp", ".h", ".hpp", ".kt", ".java", ".py", ".rs", ".go", ".sh",
                ".ts", ".tsx", ".jsx", ".sql", ".toml", ".yaml", ".yml",
            ];
            let lower_name = to_lower_ascii(&entry.name);
            for ext in CODE_EXT {
                if lower_name.ends_with(ext) {
                    return "code";
                }
            }
            return "text";
        }
        "file"
    }

    fn sort_entries(entries: &mut [FileEntry]) {
        entries.sort_by(|a, b| {
            if a.is_dir != b.is_dir {
                return if a.is_dir {
                    std::cmp::Ordering::Less
                } else {
                    std::cmp::Ordering::Greater
                };
            }
            to_lower_ascii(&a.name).cmp(&to_lower_ascii(&b.name))
        });
    }

    fn vfs_error_response(&self, err: &VfsError) -> HttpResponse {
        Self::json_error(status_for_error(err.code), mime_error_code(err.code), &err.message, false)
    }

    fn handle_list(&self, req: &HttpRequest, ctx: &RequestContext) -> HttpResponse {
        if let Err(res) = self.require_read(ctx) {
            return res;
        }
        let path = match Self::query_path(req, "/") {
            Some(p) => p,
            None => return Self::json_error(400, "BAD_PATH", "Path must start with '/'", false),
        };
        let mut entries = match self.vfs.list_directory(&path) {
            Ok(e) => e,
            Err(err) => {
                self.log_vfs_denial("", &path, &err);
                return self.vfs_error_response(&err);
            }
        };
        Self::sort_entries(&mut entries);
        let mut truncated = false;
        if entries.len() > MAX_LIST_ENTRIES {
            entries.truncate(MAX_LIST_ENTRIES);
            truncated = true;
        }
        let mut out = format!(
            "{{\"ok\":true,\"path\":{},\"parent\":{},\"count\":{},\"truncated\":{},\"entries\":[",
            json_str(&path),
            json_str(&parent_path(&path)),
            entries.len(),
            truncated
        );
        for (i, e) in entries.iter().enumerate() {
            if i != 0 {
                out.push(',');
            }
            out.push_str(&Self::entry_json(e));
        }
        out.push_str("]}");
        Self::json_ok(out, 200)
    }

    fn handle_search(&self, req: &HttpRequest, ctx: &RequestContext) -> HttpResponse {
        if let Err(res) = self.require_read(ctx) {
            return res;
        }
        let params = parse_query_string(&req.query);
        let query = match params.get("q") {
            None => {
                return Self::json_error(400, "QUERY_REQUIRED", "Search query is required", false)
            }
            Some(q) => q.clone(),
        };
        if query.is_empty() || query.len() > 128 {
            return Self::json_error(
                400,
                "BAD_QUERY",
                "Search query must be 1..128 bytes",
                false,
            );
        }
        let search_path = match Self::query_path(req, "/") {
            Some(p) => p,
            None => return Self::json_error(400, "BAD_PATH", "Path must start with '/'", false),
        };
        let query_lower = to_lower_ascii(&query);
        let mut queue: VecDeque<(String, i32)> = VecDeque::new();
        queue.push_back((search_path, 0));
        let mut visited = 0usize;
        let mut truncated = false;
        let mut results: Vec<FileEntry> = Vec::new();
        'walk: while let Some((current_path, depth)) = queue.pop_front() {
            let entries = match self.vfs.list_directory(&current_path) {
                Ok(e) => e,
                Err(_) => continue,
            };
            for entry in entries {
                visited += 1;
                if visited > MAX_SEARCH_VISITED {
                    truncated = true;
                    break 'walk;
                }
                if to_lower_ascii(&entry.name).contains(&query_lower) {
                    results.push(entry.clone());
                    if results.len() >= MAX_SEARCH_RESULTS {
                        truncated = true;
                        break 'walk;
                    }
                }
                if entry.is_dir && depth < MAX_SEARCH_DEPTH {
                    queue.push_back((entry.rel_path.clone(), depth + 1));
                }
            }
        }
        Self::sort_entries(&mut results);
        let mut out = format!(
            "{{\"ok\":true,\"query\":{},\"count\":{},\"truncated\":{},\"results\":[",
            json_str(&query),
            results.len(),
            truncated
        );
        for (i, e) in results.iter().enumerate() {
            if i != 0 {
                out.push(',');
            }
            out.push_str(&Self::entry_json(e));
        }
        out.push_str("]}");
        Self::json_ok(out, 200)
    }

    fn make_etag(size: u64, mtime_ms: i64) -> String {
        format!("\"{size:x}-{mtime_ms:x}\"")
    }

    fn content_disposition(filename: &str, attachment: bool) -> String {
        if !attachment {
            return "inline".to_string();
        }
        let mut fallback = String::new();
        for &b in filename.as_bytes() {
            if (0x20..=0x7e).contains(&b) && b != b'"' && b != b'\\' {
                fallback.push(b as char);
            } else {
                fallback.push('_');
            }
        }
        if fallback.is_empty() {
            fallback = "download".to_string();
        }
        format!(
            "attachment; filename=\"{fallback}\"; filename*=UTF-8''{}",
            pct_encode(filename)
        )
    }

    fn handle_file(&self, req: &HttpRequest, ctx: &RequestContext) -> HttpResponse {
        if let Err(res) = self.require_read(ctx) {
            return res;
        }
        let path = match Self::query_path(req, "") {
            Some(p) => p,
            None => return Self::json_error(400, "BAD_PATH", "A file path is required", false),
        };
        let mut file = match self.vfs.open_file_for_read(&path) {
            Ok(f) => f,
            Err(err) => {
                self.log_vfs_denial("", &path, &err);
                return self.vfs_error_response(&err);
            }
        };
        let etag = Self::make_etag(file.size, file.modified_ms);
        let make_not_modified = |etag: &str| -> HttpResponse {
            let mut res = HttpResponse {
                status: 304,
                omit_content_length: true,
                ..Default::default()
            };
            res.set_header("ETag", etag);
            res.set_header("Cache-Control", "private, max-age=0, must-revalidate");
            res
        };
        let inm = req.header("if-none-match");
        if let Some(inm) = inm {
            if etag_list_matches(inm, &etag) {
                return make_not_modified(&etag);
            }
        }
        if inm.is_none() {
            if let Some(ims) = req.header("if-modified-since") {
                if let Some(since) = parse_http_date(ims) {
                    if file.modified_ms / 1000 <= since {
                        return make_not_modified(&etag);
                    }
                }
            }
        }
        let params = parse_query_string(&req.query);
        let download_requested = params.get("download").map(|v| v == "1").unwrap_or(false);
        let attachment = download_requested || is_active_content(&file.mime_type);

        let mut offset = 0u64;
        let mut length = file.size;
        let mut status = 200u16;
        let mut has_range = false;
        if let Some(range_header) = req.header("range") {
            if !range_header.is_empty() {
                let range_allowed = match req.header("if-range") {
                    Some(if_range) => if_range == etag,
                    None => true,
                };
                if range_allowed {
                    match classify_range(range_header, file.size) {
                        RangeDecision::Unsatisfiable => {
                            let mut res = Self::json_error(
                                416,
                                "RANGE_NOT_SATISFIABLE",
                                "Requested range is not satisfiable",
                                false,
                            );
                            res.set_header(
                                "Content-Range",
                                &format!("bytes */{}", file.size),
                            );
                            return res;
                        }
                        RangeDecision::Use(start, end) => {
                            offset = start;
                            length = end - start + 1;
                            status = 206;
                            has_range = true;
                        }
                        RangeDecision::Ignore => {}
                    }
                }
            }
        }

        let mut res = HttpResponse {
            status,
            content_type: file.mime_type.clone(),
            is_file: true,
            file_fd: file.take_fd(),
            file_offset: offset,
            file_length: length,
            user_content: true,
            log_detail: format_bytes(length),
            ..Default::default()
        };
        res.set_header("ETag", &etag);
        res.set_header("Last-Modified", &http_date(file.modified_ms / 1000));
        res.set_header("Accept-Ranges", "bytes");
        res.set_header("Cache-Control", "private, max-age=0, must-revalidate");
        res.set_header(
            "Content-Disposition",
            &Self::content_disposition(&file.name, attachment),
        );
        if has_range {
            res.set_header(
                "Content-Range",
                &format!(
                    "bytes {}-{}/{}",
                    offset,
                    offset + length - 1,
                    file.size
                ),
            );
        }
        self.stats.downloads.fetch_add(1, Ordering::Relaxed);
        res
    }

    fn handle_preview(&self, req: &HttpRequest, ctx: &RequestContext) -> HttpResponse {
        if let Err(res) = self.require_read(ctx) {
            return res;
        }
        let path = match Self::query_path(req, "") {
            Some(p) => p,
            None => return Self::json_error(400, "BAD_PATH", "A file path is required", false),
        };
        let file = match self.vfs.open_file_for_read(&path) {
            Ok(f) => f,
            Err(err) => {
                self.log_vfs_denial("", &path, &err);
                return self.vfs_error_response(&err);
            }
        };
        if !is_textual_mime(&file.mime_type) {
            return Self::json_error(
                415,
                "NOT_TEXT",
                "This file cannot be previewed as text",
                false,
            );
        }
        let want = file.size.min(MAX_PREVIEW_BYTES) as usize;
        let mut raw = vec![0u8; want];
        let mut got = 0usize;
        while got < want {
            match file.read_at(got as u64, &mut raw[got..]) {
                Ok(0) => break,
                Ok(n) => got += n,
                Err(_) => break,
            }
        }
        raw.truncate(got);
        if raw.contains(&0) {
            return Self::json_error(
                415,
                "BINARY_FILE",
                "This file looks like binary data",
                false,
            );
        }
        let text = sanitize_utf8(&raw, MAX_PREVIEW_BYTES as usize);
        let out = format!(
            "{{\"ok\":true,\"path\":{},\"mime\":{},\"size\":{},\"truncated\":{},\"text\":{}}}",
            json_str(&path),
            json_str(&file.mime_type),
            file.size,
            file.size > got as u64,
            json_str(&text)
        );
        Self::json_ok(out, 200)
    }

    fn handle_upload(
        &self,
        req: &mut HttpRequest,
        client_fd: RawFd,
        client_ip: &str,
        ctx: &RequestContext,
    ) -> HttpResponse {
        if let Err(res) = self.require_write(ctx) {
            return res;
        }
        if !req.has_content_length {
            return Self::json_error(
                411,
                "LENGTH_REQUIRED",
                "Content-Length is required for uploads",
                true,
            );
        }
        if req.content_length > self.cfg.max_upload_bytes {
            return Self::json_error(
                413,
                "PAYLOAD_TOO_LARGE",
                &format!(
                    "Upload exceeds the configured limit ({})",
                    format_bytes(self.cfg.max_upload_bytes)
                ),
                true,
            );
        }
        let params = parse_query_string(&req.query);
        let mut dir = params
            .get("path")
            .filter(|p| !p.is_empty())
            .cloned()
            .unwrap_or_else(|| "/".to_string());
        if dir.is_empty() || !dir.starts_with('/') {
            return Self::json_error(
                400,
                "BAD_PATH",
                "Upload directory must start with '/'",
                false,
            );
        }
        dir = trim_path(&dir);
        let filename = match params.get("name") {
            Some(n) if !n.is_empty() => n.clone(),
            _ => {
                return Self::json_error(400, "NAME_REQUIRED", "A filename is required", true)
            }
        };
        let allow_overwrite = params.get("overwrite").map(|v| v == "1").unwrap_or(false);
        let mut upload = match self.vfs.begin_atomic_upload(&dir, &filename, allow_overwrite) {
            Ok(u) => u,
            Err(err) => {
                self.log_vfs_denial(client_ip, &format!("{dir}/{filename}"), &err);
                let mut res = self.vfs_error_response(&err);
                res.close = true;
                return res;
            }
        };
        let upload_started = Instant::now();
        let deadline_sec = ((req.content_length + MIN_UPLOAD_BYTES_PER_SEC - 1)
            / MIN_UPLOAD_BYTES_PER_SEC)
            .max(MIN_UPLOAD_DEADLINE_SEC as u64) as i64;
        let mut remaining = req.content_length;
        let mut extra_leftover = false;
        if !req.leftover_body.is_empty() && remaining > 0 {
            let take = (remaining.min(req.leftover_body.len() as u64)) as usize;
            let leftover = req.leftover_body.clone();
            if upload.write_chunk(&leftover[..take]).is_err() {
                return Self::json_error(500, "WRITE_FAILED", "Unable to store upload", true);
            }
            remaining -= take as u64;
            extra_leftover = req.leftover_body.len() > take;
        } else if !req.leftover_body.is_empty() {
            extra_leftover = true;
        }
        let mut buffer = [0u8; MAX_UPLOAD_CHUNK];
        while remaining > 0 {
            if upload_started.elapsed().as_secs() as i64 > deadline_sec {
                return Self::json_error(
                    408,
                    "UPLOAD_TIMEOUT",
                    "Upload exceeded its time budget",
                    true,
                );
            }
            let want = remaining.min(buffer.len() as u64) as usize;
            match recv_some_timeout(client_fd, &mut buffer[..want], 30000) {
                Ok(0) => {
                    return Self::json_error(
                        400,
                        "UPLOAD_TRUNCATED",
                        "Client closed the connection mid-upload",
                        true,
                    )
                }
                Ok(n) => {
                    if upload.write_chunk(&buffer[..n]).is_err() {
                        return Self::json_error(
                            500,
                            "WRITE_FAILED",
                            "Unable to store upload",
                            true,
                        );
                    }
                    remaining -= n as u64;
                }
                Err(e) => {
                    if e.code == ErrorCode::Timeout {
                        return Self::json_error(
                            408,
                            "UPLOAD_TIMEOUT",
                            "Upload interrupted",
                            true,
                        );
                    }
                    return Self::json_error(400, "UPLOAD_FAILED", "Upload interrupted", true);
                }
            }
        }
        req.body_consumed = true;
        match upload.commit() {
            Ok(()) => {}
            Err(err) => {
                if err.code == ErrorCode::AlreadyExists {
                    return Self::json_error(409, "ALREADY_EXISTS", &err.message, true);
                }
                return Self::json_error(500, "COMMIT_FAILED", &err.message, true);
            }
        }
        self.stats.uploads.fetch_add(1, Ordering::Relaxed);
        self.stats
            .bytes_in
            .fetch_add(req.content_length, Ordering::Relaxed);
        self.logger.log_security(
            "UPLOAD",
            client_ip,
            &format!("{dir}/{filename}"),
            &format!("stored {}", format_bytes(req.content_length)),
        );
        let mut res = Self::json_ok(
            format!(
                "{{\"ok\":true,\"name\":{},\"path\":{},\"size\":{}}}",
                json_str(&filename),
                json_str(&format!("{dir}/{filename}")),
                req.content_length
            ),
            201,
        );
        res.log_detail = format!("upload {}", format_bytes(req.content_length));
        if extra_leftover {
            res.close = true;
        }
        res
    }

    fn handle_mkdir(
        &self,
        req: &mut HttpRequest,
        client_fd: RawFd,
        ctx: &RequestContext,
    ) -> HttpResponse {
        if let Err(res) = self.require_write(ctx) {
            return res;
        }
        let body = match read_bounded_body(client_fd, req, 16384, 5000) {
            Ok(b) => b,
            Err(_) => {
                return Self::json_error(400, "BAD_BODY", "Unable to read request body", true)
            }
        };
        let parsed = match parse_flat_json_object(&body) {
            Ok(p) => p,
            Err(_) => return Self::json_error(400, "BAD_JSON", "Expected a JSON object", false),
        };
        let mut parent = parsed
            .get("path")
            .filter(|p| !p.is_empty())
            .cloned()
            .unwrap_or_else(|| "/".to_string());
        if parent.is_empty() || !parent.starts_with('/') {
            return Self::json_error(
                400,
                "BAD_PATH",
                "Directory path must start with '/'",
                false,
            );
        }
        parent = trim_path(&parent);
        let name = match parsed.get("name") {
            Some(n) if !n.is_empty() => n.clone(),
            _ => return Self::json_error(400, "NAME_REQUIRED", "Folder name is required", false),
        };
        match self.vfs.create_directory(&parent, &name) {
            Ok(()) => {}
            Err(err) => {
                self.log_vfs_denial("", &format!("{parent}/{name}"), &err);
                return self.vfs_error_response(&err);
            }
        }
        let created = if parent == "/" {
            format!("/{name}")
        } else {
            format!("{parent}/{name}")
        };
        Self::json_ok(
            format!("{{\"ok\":true,\"path\":{}}}", json_str(&created)),
            201,
        )
    }

    fn handle_rename(
        &self,
        req: &mut HttpRequest,
        client_fd: RawFd,
        ctx: &RequestContext,
    ) -> HttpResponse {
        if let Err(res) = self.require_write(ctx) {
            return res;
        }
        let body = match read_bounded_body(client_fd, req, 16384, 5000) {
            Ok(b) => b,
            Err(_) => {
                return Self::json_error(400, "BAD_BODY", "Unable to read request body", true)
            }
        };
        let parsed = match parse_flat_json_object(&body) {
            Ok(p) => p,
            Err(_) => return Self::json_error(400, "BAD_JSON", "Expected a JSON object", false),
        };
        let path = match parsed.get("path") {
            Some(p) if !p.is_empty() => p.clone(),
            _ => return Self::json_error(400, "PATH_REQUIRED", "Path is required", false),
        };
        if !path.starts_with('/') {
            return Self::json_error(400, "BAD_PATH", "Path must start with '/'", false);
        }
        let name = match parsed.get("name") {
            Some(n) if !n.is_empty() => n.clone(),
            _ => {
                return Self::json_error(400, "NAME_REQUIRED", "New name is required", false)
            }
        };
        match self.vfs.rename_entry(&path, &name) {
            Ok(()) => {}
            Err(err) => {
                self.log_vfs_denial("", &path, &err);
                return self.vfs_error_response(&err);
            }
        }
        Self::json_ok(
            format!(
                "{{\"ok\":true,\"path\":{},\"name\":{}}}",
                json_str(&path),
                json_str(&name)
            ),
            200,
        )
    }

    fn handle_delete(
        &self,
        req: &HttpRequest,
        client_ip: &str,
        ctx: &RequestContext,
    ) -> HttpResponse {
        if let Err(res) = self.require_write(ctx) {
            return res;
        }
        let path = match Self::query_path(req, "") {
            Some(p) => p,
            None => return Self::json_error(400, "BAD_PATH", "A path is required", false),
        };
        let params = parse_query_string(&req.query);
        match params.get("confirm") {
            Some(c) if c == "1" => {}
            _ => {
                return Self::json_error(
                    400,
                    "CONFIRM_REQUIRED",
                    "Deletion requires confirm=1",
                    false,
                )
            }
        }
        match self.vfs.delete_entry(&path) {
            Ok(()) => {}
            Err(err) => {
                self.log_vfs_denial(client_ip, &path, &err);
                return self.vfs_error_response(&err);
            }
        }
        self.logger
            .log_security("DELETE", client_ip, &path, "entry deleted");
        Self::json_ok(
            format!("{{\"ok\":true,\"path\":{}}}", json_str(&path)),
            200,
        )
    }

    fn handle_logs(&self, req: &HttpRequest, ctx: &RequestContext) -> HttpResponse {
        let can_view = ctx.authenticated || self.cfg.security_mode == SecurityMode::OpenRW;
        if !can_view {
            let mut res = Self::json_error(
                401,
                "UNAUTHORIZED",
                "Unlock the vault to view activity",
                false,
            );
            res.set_header("WWW-Authenticate", "Bearer realm=\"aegislan\"");
            return res;
        }
        let mut limit = 100usize;
        let params = parse_query_string(&req.query);
        if let Some(raw) = params.get("limit") {
            // std::stoi semantics: leading integer prefix, junk tolerated.
            let t = trim_ascii(raw);
            let mut end = 0usize;
            let bytes = t.as_bytes();
            let mut idx = 0usize;
            if idx < bytes.len() && (bytes[idx] == b'+' || bytes[idx] == b'-') {
                idx += 1;
            }
            while idx < bytes.len() && bytes[idx].is_ascii_digit() {
                idx += 1;
                end = idx;
            }
            let has_digits = end > 0 && bytes[..end].iter().any(|b| b.is_ascii_digit());
            if has_digits {
                if let Ok(parsed) = t[..end].parse::<i64>() {
                    if parsed > 0 {
                        limit = (parsed.min(200)) as usize;
                    }
                }
            }
        }
        let entries = self.logger.recent_audit(limit);
        let mut out = String::from("{\"ok\":true,\"entries\":[");
        for (i, e) in entries.iter().enumerate() {
            if i != 0 {
                out.push(',');
            }
            // latency_ms with C++ default ostream formatting (6 sig figs).
            let latency = format!("{}", e.latency_ms);
            out.push_str(&format!(
                "{{\"id\":{},\"ts\":{},\"level\":\"{}\",\"category\":{},\"ip\":{},\"method\":{},\"status\":{},\"path\":{},\"detail\":{},\"latency_ms\":{},\"bytes\":{}}}",
                e.id,
                json_str(&e.timestamp_iso),
                level_name(e.level),
                json_str(&e.category),
                json_str(&e.client_ip),
                json_str(&e.method),
                e.status,
                json_str(&e.path),
                json_str(&e.detail),
                latency,
                e.bytes
            ));
        }
        out.push_str("]}");
        Self::json_ok(out, 200)
    }

    fn handle_qr(&self, ctx: &RequestContext) -> HttpResponse {
        let mut text = self.primary_url();
        if ctx.authenticated {
            if let Some(payload) = self.build_pair_payload() {
                text = payload;
            }
        }
        let qr = match QrCode::encode_text(&text) {
            Some(q) => q,
            None => {
                return Self::json_error(500, "QR_FAILED", "Unable to render QR code", false)
            }
        };
        let mut res = HttpResponse {
            status: 200,
            content_type: "image/svg+xml".to_string(),
            body: qr.to_svg(3).into_bytes(),
            ..Default::default()
        };
        res.set_header("Cache-Control", "no-store");
        res
    }

    fn handle_asset(&self, path: &str, req: &HttpRequest) -> HttpResponse {
        let asset = match assets::find(&self.assets, path) {
            Some(a) => a,
            None => return self.handle_not_found(req),
        };
        let etag = format!("\"{}\"", fnv1a(&asset.body));
        if let Some(inm) = req.header("if-none-match") {
            if inm == etag {
                let mut res = HttpResponse {
                    status: 304,
                    omit_content_length: true,
                    ..Default::default()
                };
                res.set_header("ETag", &etag);
                res.set_header("Cache-Control", "no-cache");
                return res;
            }
        }
        let mut res = HttpResponse {
            status: 200,
            content_type: asset.content_type.to_string(),
            body: asset.body.clone(),
            ..Default::default()
        };
        res.set_header("ETag", &etag);
        res.set_header("Cache-Control", "no-cache");
        res
    }

    fn handle_not_found(&self, req: &HttpRequest) -> HttpResponse {
        if req.path.starts_with("/api/") {
            return Self::json_error(404, "NOT_FOUND", "Not found", false);
        }
        let mut res = HttpResponse {
            status: 404,
            content_type: "text/html; charset=utf-8".to_string(),
            ..Default::default()
        };
        res.body = match assets::find(&self.assets, "/404.html") {
            Some(a) => a.body.clone(),
            None => b"<!doctype html><title>Not found</title><h1>404</h1>".to_vec(),
        };
        res.set_header("Cache-Control", "no-store");
        res
    }
}

impl Drop for Router {
    fn drop(&mut self) {
        let (lock, _) = &*self.summary;
        let mut state = lock.lock().unwrap();
        if let Some(w) = state.worker.take() {
            let _ = w.join();
        }
    }
}
