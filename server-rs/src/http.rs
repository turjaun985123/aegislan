//! Port of the C++ `http_parser.cpp` + `http_server.cpp`: a hand-rolled
//! HTTP/1.x parser (no chunked encoding, no pipelining) and a poll-based
//! accept loop feeding a fixed worker pool, mirroring the C++ design.

use crate::config::{ServerConfig, APP_NAME, APP_VERSION};
use crate::logger::Logger;
use crate::netutil;
use crate::router::Router;
use crate::util::{http_date_now, to_lower_ascii, trim_ascii};
use crate::vfs::{ErrorCode, VfsError};
use std::collections::{HashMap, VecDeque};
use std::io::Read;
use std::os::unix::io::RawFd;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

pub const MAX_HEADER_BYTES: usize = 16384;
pub const MAX_REQUEST_LINE_BYTES: usize = 4096;
pub const MAX_HEADERS: usize = 48;
const MAX_QUEUE: usize = 256;
const MAX_REQUESTS_PER_CONNECTION: usize = 100;

// ---------------------------------------------------------------------------
// Types (http_types.hpp)
// ---------------------------------------------------------------------------

#[derive(Default)]
pub struct HttpRequest {
    pub method: String,
    pub raw_target: String,
    pub path: String,
    pub query: String,
    pub version: String,
    pub headers: HashMap<String, String>,
    pub content_length: u64,
    pub has_content_length: bool,
    pub keep_alive: bool,
    pub body_consumed: bool,
    pub leftover_body: Vec<u8>,
}

impl HttpRequest {
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers.get(name).map(|s| s.as_str())
    }

    /// Bearer-token extraction (Authorization first, then the cookie).
    pub fn extract_auth_token(&self) -> String {
        if let Some(auth) = self.header("authorization") {
            if auth.len() > 7 && auth.as_bytes()[..7].eq_ignore_ascii_case(b"bearer ") {
                let token = trim_ascii(&auth[7..]);
                if !token.is_empty() {
                    return token.to_string();
                }
            }
        }
        if let Some(cookie) = self.header("cookie") {
            for item in cookie.split(';') {
                let item = trim_ascii(item);
                if let Some(rest) = item.strip_prefix("aegislan_token=") {
                    return rest.to_string();
                }
            }
        }
        String::new()
    }
}

pub struct HttpResponse {
    pub status: u16,
    pub content_type: String,
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
    pub is_file: bool,
    pub file_fd: RawFd,
    pub file_offset: u64,
    pub file_length: u64,
    pub head_only: bool,
    pub close: bool,
    pub omit_content_length: bool,
    pub user_content: bool,
    pub log_detail: String,
}

impl Default for HttpResponse {
    fn default() -> Self {
        HttpResponse {
            status: 200,
            content_type: "application/json; charset=utf-8".to_string(),
            headers: Vec::new(),
            body: Vec::new(),
            is_file: false,
            file_fd: -1,
            file_offset: 0,
            file_length: 0,
            head_only: false,
            close: false,
            omit_content_length: false,
            user_content: false,
            log_detail: String::new(),
        }
    }
}

impl HttpResponse {
    pub fn set_header(&mut self, name: &str, value: &str) {
        for h in self.headers.iter_mut() {
            if h.0 == name {
                h.1 = value.to_string();
                return;
            }
        }
        self.headers.push((name.to_string(), value.to_string()));
    }
    pub fn has_header(&self, name: &str) -> bool {
        self.headers.iter().any(|h| h.0 == name)
    }
}

pub fn http_reason_phrase(status: u16) -> &'static str {
    match status {
        200 => "OK",
        201 => "Created",
        204 => "No Content",
        206 => "Partial Content",
        304 => "Not Modified",
        400 => "Bad Request",
        401 => "Unauthorized",
        403 => "Forbidden",
        404 => "Not Found",
        405 => "Method Not Allowed",
        408 => "Request Timeout",
        409 => "Conflict",
        411 => "Length Required",
        412 => "Precondition Failed",
        413 => "Payload Too Large",
        415 => "Unsupported Media Type",
        416 => "Range Not Satisfiable",
        421 => "Misdirected Request",
        422 => "Unprocessable Content",
        429 => "Too Many Requests",
        431 => "Request Header Fields Too Large",
        500 => "Internal Server Error",
        501 => "Not Implemented",
        503 => "Service Unavailable",
        505 => "HTTP Version Not Supported",
        _ => "Unknown",
    }
}

#[derive(Default)]
pub struct ServerStats {
    pub requests: AtomicU64,
    pub bytes_out: AtomicU64,
    pub bytes_in: AtomicU64,
    pub uploads: AtomicU64,
    pub downloads: AtomicU64,
    pub errors: AtomicU64,
    pub auth_failures: AtomicU64,
    pub blocked: AtomicU64,
    pub started_at: std::sync::OnceLock<Instant>,
}

impl ServerStats {
    pub fn new() -> ServerStats {
        let s = ServerStats::default();
        let _ = s.started_at.set(Instant::now());
        s
    }
    pub fn started(&self) -> Instant {
        *self.started_at.get().unwrap()
    }
    pub fn uptime_sec(&self) -> u64 {
        self.started().elapsed().as_secs()
    }
}

// ---------------------------------------------------------------------------
// Socket helpers (net_utils siblings)
// ---------------------------------------------------------------------------

fn errno() -> i32 {
    std::io::Error::last_os_error().raw_os_error().unwrap_or(0)
}

/// MSG_NOSIGNAL where the platform spells it; elsewhere 0 — SIGPIPE is
/// blocked process-wide before any thread spawns (see main), which is
/// the same protection the C++ macOS build relied on.
#[cfg(any(target_os = "linux", target_os = "android"))]
const SEND_FLAGS: libc::c_int = libc::MSG_NOSIGNAL;
#[cfg(not(any(target_os = "linux", target_os = "android")))]
const SEND_FLAGS: libc::c_int = 0;

/// accept(2) with close-on-exec on the new socket: accept4 on
/// Linux/Android, accept + fcntl on macOS (which has no accept4).
fn accept_cloexec(listener: RawFd) -> RawFd {
    #[cfg(any(target_os = "linux", target_os = "android"))]
    unsafe {
        libc::accept4(
            listener,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            libc::SOCK_CLOEXEC,
        )
    }
    #[cfg(not(any(target_os = "linux", target_os = "android")))]
    unsafe {
        let fd = libc::accept(listener, std::ptr::null_mut(), std::ptr::null_mut());
        if fd >= 0 {
            libc::fcntl(fd, libc::F_SETFD, libc::FD_CLOEXEC);
        }
        fd
    }
}

/// pipe2(O_NONBLOCK|O_CLOEXEC) on Linux/Android; pipe + fcntl on macOS.
fn make_wake_pipe(fds: &mut [RawFd; 2]) -> i32 {
    #[cfg(any(target_os = "linux", target_os = "android"))]
    unsafe {
        libc::pipe2(fds.as_mut_ptr(), libc::O_NONBLOCK | libc::O_CLOEXEC)
    }
    #[cfg(not(any(target_os = "linux", target_os = "android")))]
    unsafe {
        let rc = libc::pipe(fds.as_mut_ptr());
        if rc == 0 {
            for &fd in fds.iter() {
                libc::fcntl(fd, libc::F_SETFD, libc::FD_CLOEXEC);
                let fl = libc::fcntl(fd, libc::F_GETFL);
                if fl >= 0 {
                    libc::fcntl(fd, libc::F_SETFL, fl | libc::O_NONBLOCK);
                }
            }
        }
        rc
    }
}

/// sendfile(2) with the platform's argument order. Linux/Android:
/// sendfile(out=socket, in=file, &offset, count). macOS reverses the
/// fds and reports the byte count through an in/out length parameter;
/// bytes moved alongside an error still count as progress, as on Linux.
fn send_file_range(socket: RawFd, file: RawFd, offset: &mut u64, count: usize) -> i64 {
    #[cfg(any(target_os = "linux", target_os = "android"))]
    unsafe {
        libc::sendfile(socket, file, offset as *mut u64 as *mut libc::off_t, count) as i64
    }
    #[cfg(target_os = "macos")]
    unsafe {
        let mut len = count as libc::off_t;
        let rc = libc::sendfile(
            file,
            socket,
            *offset as libc::off_t,
            &mut len,
            std::ptr::null_mut(),
            0,
        );
        if len > 0 {
            *offset += len as u64;
            len as i64
        } else if rc != 0 {
            -1
        } else {
            0
        }
    }
    #[cfg(not(any(target_os = "linux", target_os = "android", target_os = "macos")))]
    {
        let _ = (socket, file, offset, count);
        -1
    }
}

/// poll(POLLIN, timeout) then a single recv.
/// Ok(n) with n==0 = clean EOF; Err(Timeout) on poll timeout / EAGAIN.
pub fn recv_some_timeout(fd: RawFd, buf: &mut [u8], timeout_ms: i32) -> Result<usize, VfsError> {
    loop {
        let mut pfd = libc::pollfd {
            fd,
            events: libc::POLLIN,
            revents: 0,
        };
        let rc = unsafe { libc::poll(&mut pfd, 1, timeout_ms) };
        if rc < 0 {
            if errno() == libc::EINTR {
                continue;
            }
            return Err(VfsError {
                code: ErrorCode::IoError,
                message: "poll failed".to_string(),
            });
        }
        if rc == 0 {
            return Err(VfsError {
                code: ErrorCode::Timeout,
                message: "recv timed out".to_string(),
            });
        }
        let n = unsafe {
            libc::recv(
                fd,
                buf.as_mut_ptr() as *mut libc::c_void,
                buf.len(),
                0,
            )
        };
        if n > 0 {
            return Ok(n as usize);
        }
        if n == 0 {
            return Ok(0);
        }
        let e = errno();
        if e == libc::EINTR {
            continue;
        }
        if e == libc::EAGAIN || e == libc::EWOULDBLOCK {
            return Err(VfsError {
                code: ErrorCode::Timeout,
                message: "recv would block".to_string(),
            });
        }
        return Err(VfsError {
            code: ErrorCode::IoError,
            message: "recv failed".to_string(),
        });
    }
}

pub fn send_all(fd: RawFd, data: &[u8]) -> Result<(), VfsError> {
    let mut offset = 0usize;
    while offset < data.len() {
        let n = unsafe {
            libc::send(
                fd,
                data[offset..].as_ptr() as *const libc::c_void,
                data.len() - offset,
                SEND_FLAGS,
            )
        };
        if n > 0 {
            offset += n as usize;
        } else if n < 0 && errno() == libc::EINTR {
            continue;
        } else if n < 0 && (errno() == libc::EAGAIN || errno() == libc::EWOULDBLOCK) {
            return Err(VfsError {
                code: ErrorCode::Timeout,
                message: "send timed out".to_string(),
            });
        } else {
            return Err(VfsError {
                code: ErrorCode::IoError,
                message: "send failed".to_string(),
            });
        }
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// Parser (http_parser.cpp)
// ---------------------------------------------------------------------------

fn parse_u64_strict(s: &str) -> Result<u64, VfsError> {
    let bad = |msg: &str| VfsError {
        code: ErrorCode::BadRequest,
        message: msg.to_string(),
    };
    if s.is_empty() {
        return Err(bad("Empty integer header"));
    }
    let mut val: u64 = 0;
    for &b in s.as_bytes() {
        if !b.is_ascii_digit() {
            return Err(bad("Invalid integer character"));
        }
        let d = (b - b'0') as u64;
        if val > (u64::MAX - d) / 10 {
            return Err(bad("Integer overflow"));
        }
        val = val * 10 + d;
    }
    Ok(val)
}

fn find_subslice(haystack: &[u8], needle: &[u8], from: usize) -> Option<usize> {
    if haystack.len() < needle.len() || from > haystack.len() - needle.len() {
        // Still need to check the tail position itself.
        if haystack.len() >= needle.len() && from <= haystack.len() - needle.len() {
            // unreachable
        } else if haystack.len() < needle.len() {
            return None;
        }
    }
    let start = from.min(haystack.len().saturating_sub(needle.len()));
    if haystack.len() < needle.len() {
        return None;
    }
    (start..=haystack.len() - needle.len()).find(|&i| &haystack[i..i + needle.len()] == needle)
}

/// Read one request head. Ok(None) = clean close; Err = failure.
pub fn read_http_request_head(fd: RawFd, header_timeout_ms: i64) -> Result<Option<HttpRequest>, VfsError> {
    let deadline = Instant::now() + Duration::from_millis(header_timeout_ms.max(0) as u64);
    let mut buf: Vec<u8> = Vec::with_capacity(4096);
    let header_end: usize;
    loop {
        if let Some(pos) = find_subslice(&buf, b"\r\n\r\n", 0) {
            if pos > MAX_HEADER_BYTES {
                return Err(VfsError {
                    code: ErrorCode::BadRequest,
                    message: "HTTP headers exceed size limit".to_string(),
                });
            }
            header_end = pos;
            break;
        }
        if buf.len() > MAX_HEADER_BYTES {
            return Err(VfsError {
                code: ErrorCode::BadRequest,
                message: "HTTP headers exceed size limit".to_string(),
            });
        }
        let remaining = deadline.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            if buf.is_empty() {
                return Ok(None);
            }
            return Err(VfsError {
                code: ErrorCode::Timeout,
                message: "HTTP header deadline exceeded".to_string(),
            });
        }
        let remaining_ms = remaining.as_millis().max(1) as i32;
        let mut chunk = [0u8; 4096];
        match recv_some_timeout(fd, &mut chunk, remaining_ms) {
            Ok(0) => {
                if buf.is_empty() {
                    return Ok(None);
                }
                return Err(VfsError {
                    code: ErrorCode::BadRequest,
                    message: "Unexpected EOF while reading headers".to_string(),
                });
            }
            Ok(n) => buf.extend_from_slice(&chunk[..n]),
            Err(e) => {
                if e.code == ErrorCode::Timeout && buf.is_empty() {
                    return Ok(None);
                }
                return Err(e);
            }
        }
    }

    let head = &buf[..header_end];
    let leftover = buf[header_end + 4..].to_vec();
    let head_str = String::from_utf8_lossy(head).into_owned();
    let mut lines = head_str.split("\r\n");
    let request_line = lines.next().unwrap_or("");
    if request_line.is_empty() || request_line.len() > MAX_REQUEST_LINE_BYTES {
        return Err(VfsError {
            code: ErrorCode::BadRequest,
            message: "Invalid request line length".to_string(),
        });
    }
    let parts: Vec<&str> = request_line.split(' ').collect();
    if parts.len() != 3 {
        return Err(VfsError {
            code: ErrorCode::BadRequest,
            message: "Malformed HTTP request line".to_string(),
        });
    }
    let (method, raw_target, version) = (parts[0], parts[1], parts[2]);
    if version != "HTTP/1.1" && version != "HTTP/1.0" {
        return Err(VfsError {
            code: ErrorCode::BadRequest,
            message: "Unsupported HTTP version".to_string(),
        });
    }
    if raw_target.is_empty() || !raw_target.starts_with('/') {
        return Err(VfsError {
            code: ErrorCode::BadRequest,
            message: "Request target must start with '/'".to_string(),
        });
    }
    let (path, query) = match raw_target.find('?') {
        Some(i) => (
            raw_target[..i].to_string(),
            raw_target[i + 1..].to_string(),
        ),
        None => (raw_target.to_string(), String::new()),
    };

    let mut req = HttpRequest {
        method: method.to_string(),
        raw_target: raw_target.to_string(),
        path,
        query,
        version: version.to_string(),
        keep_alive: version == "HTTP/1.1",
        leftover_body: leftover,
        ..Default::default()
    };

    let mut count = 0usize;
    let mut seen_content_length: Option<u64> = None;
    for line in lines {
        if line.is_empty() {
            continue;
        }
        count += 1;
        if count > MAX_HEADERS {
            return Err(VfsError {
                code: ErrorCode::BadRequest,
                message: "Too many HTTP headers".to_string(),
            });
        }
        let colon = match line.find(':') {
            Some(0) | None => {
                return Err(VfsError {
                    code: ErrorCode::BadRequest,
                    message: "Malformed HTTP header line".to_string(),
                })
            }
            Some(i) => i,
        };
        let name = to_lower_ascii(&line[..colon]);
        let value = trim_ascii(&line[colon + 1..]).to_string();
        if name == "transfer-encoding" {
            return Err(VfsError {
                code: ErrorCode::BadRequest,
                message: "Transfer-Encoding not supported".to_string(),
            });
        }
        if name == "content-length" {
            let v = parse_u64_strict(&value)?;
            if let Some(prev) = seen_content_length {
                if prev != v {
                    return Err(VfsError {
                        code: ErrorCode::BadRequest,
                        message: "Conflicting Content-Length headers".to_string(),
                    });
                }
            } else {
                seen_content_length = Some(v);
                req.headers.insert(name, value);
            }
            req.has_content_length = true;
            req.content_length = v;
            continue;
        }
        match req.headers.get_mut(&name) {
            Some(existing) => {
                existing.push_str(", ");
                existing.push_str(&value);
            }
            None => {
                req.headers.insert(name, value);
            }
        }
    }

    if let Some(conn) = req.header("connection") {
        let lower = to_lower_ascii(conn);
        if lower.contains("close") {
            req.keep_alive = false;
        } else if lower.contains("keep-alive") {
            req.keep_alive = true;
        }
    }
    Ok(Some(req))
}

/// read_bounded_body: exact content_length bytes, leftover first.
pub fn read_bounded_body(
    fd: RawFd,
    req: &mut HttpRequest,
    max_bytes: u64,
    read_timeout_ms: i64,
) -> Result<Vec<u8>, VfsError> {
    if !req.has_content_length || req.content_length == 0 {
        req.body_consumed = true;
        return Ok(Vec::new());
    }
    if req.content_length > max_bytes {
        return Err(VfsError {
            code: ErrorCode::PayloadTooLarge,
            message: "Request body exceeds maximum allowed size".to_string(),
        });
    }
    let total = req.content_length as usize;
    let mut out = Vec::with_capacity(total);
    let take = total.min(req.leftover_body.len());
    out.extend_from_slice(&req.leftover_body[..take]);
    let deadline = Instant::now() + Duration::from_millis(read_timeout_ms.max(0) as u64);
    let mut chunk = [0u8; 8192];
    while out.len() < total {
        let remaining = deadline.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            return Err(VfsError {
                code: ErrorCode::Timeout,
                message: "Request body read timed out".to_string(),
            });
        }
        let want = (total - out.len()).min(chunk.len());
        match recv_some_timeout(fd, &mut chunk[..want], remaining.as_millis().max(1) as i32) {
            Ok(0) => {
                return Err(VfsError {
                    code: ErrorCode::BadRequest,
                    message: "Client closed connection mid-body".to_string(),
                })
            }
            Ok(n) => out.extend_from_slice(&chunk[..n]),
            Err(e) => return Err(e),
        }
    }
    req.body_consumed = true;
    Ok(out)
}

pub fn parse_query_string(query: &str) -> HashMap<String, String> {
    let mut params = HashMap::new();
    for pair in query.split('&') {
        if pair.is_empty() {
            continue;
        }
        let (k, v) = match pair.find('=') {
            Some(i) => (&pair[..i], &pair[i + 1..]),
            None => (pair, ""),
        };
        let decode = |s: &str| -> String {
            let replaced: Vec<u8> = s.bytes().map(|b| if b == b'+' { b' ' } else { b }).collect();
            match crate::vfs::SafeVfs::percent_decode_strict(&replaced) {
                Ok(bytes) => String::from_utf8_lossy(&bytes).into_owned(),
                Err(_) => String::new(),
            }
        };
        let key = decode(k);
        if key.is_empty() {
            continue;
        }
        let value = decode(v);
        params.insert(key, value);
    }
    params
}

/// Returns Some((start, end_inclusive)) for a usable single range.
pub fn parse_single_byte_range(header_val: &str, file_size: u64) -> Option<(u64, u64)> {
    if file_size == 0 {
        return None;
    }
    let trimmed = trim_ascii(header_val);
    let lower = to_lower_ascii(trimmed);
    if !lower.starts_with("bytes=") {
        return None;
    }
    let spec = &trimmed[6..];
    if spec.contains(',') {
        return None;
    }
    let dash = spec.find('-')?;
    let (first, last) = (&spec[..dash], &spec[dash + 1..]);
    if first.is_empty() && last.is_empty() {
        return None;
    }
    if first.is_empty() {
        let n = parse_u64_strict(last).ok()?;
        if n == 0 {
            return None;
        }
        let count = n.min(file_size);
        return Some((file_size - count, file_size - 1));
    }
    let start = parse_u64_strict(first).ok()?;
    if start >= file_size {
        return None;
    }
    if last.is_empty() {
        return Some((start, file_size - 1));
    }
    let end = parse_u64_strict(last).ok()?;
    if end < start {
        return None;
    }
    Some((start, end.min(file_size - 1)))
}

/// Minimal strict flat-JSON-object parser (string keys; string or verbatim
/// primitive values). Trailing content after '}' is not checked.
pub fn parse_flat_json_object(body: &[u8]) -> Result<HashMap<String, String>, VfsError> {
    let bad = |msg: &str| VfsError {
        code: ErrorCode::BadRequest,
        message: msg.to_string(),
    };
    let s = body;
    let mut i = 0usize;
    let skip_ws = |i: &mut usize| {
        while *i < s.len() && matches!(s[*i], b' ' | b'\t' | b'\n' | b'\r') {
            *i += 1;
        }
    };
    skip_ws(&mut i);
    if i >= s.len() || s[i] != b'{' {
        return Err(bad("Expected JSON object"));
    }
    i += 1;
    let mut out = HashMap::new();
    skip_ws(&mut i);
    if i < s.len() && s[i] == b'}' {
        return Ok(out);
    }
    let parse_string = |i: &mut usize| -> Result<String, VfsError> {
        if *i >= s.len() || s[*i] != b'"' {
            return Err(bad("Expected JSON string"));
        }
        *i += 1;
        let mut out = Vec::new();
        loop {
            if *i >= s.len() {
                return Err(bad("Unterminated JSON string"));
            }
            let c = s[*i];
            *i += 1;
            match c {
                b'"' => break,
                b'\\' => {
                    if *i >= s.len() {
                        return Err(bad("Truncated JSON escape"));
                    }
                    let e = s[*i];
                    *i += 1;
                    match e {
                        b'"' => out.push(b'"'),
                        b'\\' => out.push(b'\\'),
                        b'/' => out.push(b'/'),
                        b'b' => out.push(0x08),
                        b'f' => out.push(0x0c),
                        b'n' => out.push(b'\n'),
                        b'r' => out.push(b'\r'),
                        b't' => out.push(b'\t'),
                        _ => return Err(bad("Unsupported JSON escape")),
                    }
                }
                0x00..=0x1f => return Err(bad("Control char in JSON string")),
                _ => out.push(c),
            }
        }
        Ok(String::from_utf8_lossy(&out).into_owned())
    };
    loop {
        skip_ws(&mut i);
        let key = parse_string(&mut i)?;
        skip_ws(&mut i);
        if i >= s.len() || s[i] != b':' {
            return Err(bad("Expected ':' in JSON object"));
        }
        i += 1;
        skip_ws(&mut i);
        let value = if i < s.len() && s[i] == b'"' {
            parse_string(&mut i)?
        } else {
            let start = i;
            while i < s.len() && !matches!(s[i], b',' | b'}' | b' ' | b'\t' | b'\n' | b'\r') {
                i += 1;
            }
            if i == start {
                return Err(bad("Empty JSON value"));
            }
            String::from_utf8_lossy(&s[start..i]).into_owned()
        };
        out.insert(key, value);
        skip_ws(&mut i);
        if i >= s.len() {
            return Err(bad("Unterminated JSON object"));
        }
        match s[i] {
            b',' => {
                i += 1;
            }
            b'}' => return Ok(out),
            _ => return Err(bad("Malformed JSON separator")),
        }
    }
}

pub fn extract_multipart_boundary(content_type: &str) -> Option<String> {
    let lower = to_lower_ascii(content_type);
    if !lower.contains("multipart/form-data") || !lower.contains("boundary=") {
        return None;
    }
    let idx = lower.find("boundary=")? + "boundary=".len();
    let rest = &content_type[idx..];
    let rest = trim_ascii(rest);
    let value = if let Some(stripped) = rest.strip_prefix('"') {
        let end = stripped.find('"')?;
        stripped[..end].to_string()
    } else {
        let end = rest.find(';').unwrap_or(rest.len());
        trim_ascii(&rest[..end]).to_string()
    };
    if value.is_empty() || value.len() > 128 {
        return None;
    }
    Some(value)
}

pub fn extract_disposition_filename(disposition: &str) -> Option<String> {
    let lower = to_lower_ascii(disposition);
    if let Some(idx) = lower.find("filename=\"") {
        let start = idx + "filename=\"".len();
        let rest = &disposition[start..];
        let end = rest.find('"')?;
        let v = &rest[..end];
        if !v.is_empty() {
            return Some(v.to_string());
        }
        return None;
    }
    if let Some(idx) = lower.find("filename=") {
        let start = idx + "filename=".len();
        let rest = trim_ascii(&disposition[start..]);
        let end = rest.find(';').unwrap_or(rest.len());
        let v = trim_ascii(&rest[..end]);
        if !v.is_empty() {
            return Some(v.to_string());
        }
    }
    None
}

// ---------------------------------------------------------------------------
// Server core (http_server.cpp)
// ---------------------------------------------------------------------------

struct PendingClient {
    fd: RawFd,
    ip: String,
}

struct Queue {
    items: VecDeque<PendingClient>,
    stopping: bool,
}

pub struct HttpServer {
    cfg: ServerConfig,
    router: Arc<Router>,
    logger: Arc<Logger>,
    stats: Arc<ServerStats>,
    listener_fd: RawFd,
    running: Arc<AtomicBool>,
    queue: Arc<(Mutex<Queue>, Condvar)>,
    wake_read: RawFd,
    wake_write: RawFd,
    workers: Vec<std::thread::JoinHandle<()>>,
}

fn sanitize_header_value(v: &str) -> String {
    v.chars()
        .map(|c| if c == '\r' || c == '\n' { ' ' } else { c })
        .collect()
}

impl HttpServer {
    pub fn new(
        cfg: ServerConfig,
        router: Arc<Router>,
        logger: Arc<Logger>,
        stats: Arc<ServerStats>,
    ) -> HttpServer {
        HttpServer {
            cfg,
            router,
            logger,
            stats,
            listener_fd: -1,
            running: Arc::new(AtomicBool::new(false)),
            queue: Arc::new((
                Mutex::new(Queue {
                    items: VecDeque::new(),
                    stopping: false,
                }),
                Condvar::new(),
            )),
            wake_read: -1,
            wake_write: -1,
            workers: Vec::new(),
        }
    }

    pub fn router(&self) -> &Router {
        &self.router
    }

    pub fn stats(&self) -> &ServerStats {
        &self.stats
    }

    pub fn start(&mut self) -> Result<(), VfsError> {
        if self.running.load(Ordering::Acquire) {
            return Err(VfsError {
                code: ErrorCode::AlreadyExists,
                message: "Server is already running".to_string(),
            });
        }
        let listener = netutil::create_tcp_listener(&self.cfg.bind_host, self.cfg.port)?;
        let mut fds = [0 as RawFd; 2];
        if make_wake_pipe(&mut fds) != 0 {
            unsafe { libc::close(listener) };
            return Err(VfsError {
                code: ErrorCode::IoError,
                message: "Unable to create the stop wake channel".to_string(),
            });
        }
        self.listener_fd = listener;
        self.wake_read = fds[0];
        self.wake_write = fds[1];
        self.running.store(true, Ordering::Release);
        let n_workers = self.cfg.worker_threads;
        for _ in 0..n_workers {
            let queue = self.queue.clone();
            let running = self.running.clone();
            let router = self.router.clone();
            let logger = self.logger.clone();
            let stats = self.stats.clone();
            self.workers.push(std::thread::spawn(move || {
                worker_loop(queue, running, router, logger, stats);
            }));
        }
        Ok(())
    }

    pub fn stop(&self) {
        self.running.store(false, Ordering::Release);
        if self.wake_write >= 0 {
            let b = [1u8; 1];
            unsafe { libc::write(self.wake_write, b.as_ptr() as *const libc::c_void, 1) };
        }
    }

    /// A clonable stop handle: lets an owner thread run() the server while
    /// another thread (e.g. a test) requests shutdown.
    pub fn stop_handle(&self) -> ServerStopHandle {
        ServerStopHandle {
            running: self.running.clone(),
            wake_write: self.wake_write,
        }
    }

    pub fn run(&mut self, signal_fd: RawFd) {
        if !self.running.load(Ordering::Acquire) {
            return;
        }
        self.accept_loop(signal_fd);
        self.running.store(false, Ordering::Release);
        self.shutdown_workers();
    }

    fn shutdown_workers(&mut self) {
        {
            let (lock, cv) = &*self.queue;
            let mut q = lock.lock().unwrap();
            q.stopping = true;
            cv.notify_all();
            // Close still-queued sockets without serving them.
            while let Some(p) = q.items.pop_front() {
                unsafe { libc::close(p.fd) };
            }
        }
        for w in self.workers.drain(..) {
            let _ = w.join();
        }
        if self.listener_fd >= 0 {
            unsafe { libc::close(self.listener_fd) };
            self.listener_fd = -1;
        }
        if self.wake_read >= 0 {
            unsafe { libc::close(self.wake_read) };
            self.wake_read = -1;
        }
        if self.wake_write >= 0 {
            unsafe { libc::close(self.wake_write) };
            self.wake_write = -1;
        }
    }

    fn accept_loop(&self, signal_fd: RawFd) {
        let mut queue_full_reports: u64 = 0;
        while self.running.load(Ordering::Acquire) {
            let mut pfds = [
                libc::pollfd {
                    fd: self.listener_fd,
                    events: libc::POLLIN,
                    revents: 0,
                },
                libc::pollfd {
                    fd: self.wake_read,
                    events: libc::POLLIN,
                    revents: 0,
                },
                libc::pollfd {
                    fd: signal_fd,
                    events: libc::POLLIN,
                    revents: 0,
                },
            ];
            let nfds = if signal_fd >= 0 { 3 } else { 2 };
            let rc = unsafe { libc::poll(pfds.as_mut_ptr(), nfds, 1000) };
            if rc < 0 {
                if errno() == libc::EINTR {
                    continue;
                }
                self.logger
                    .log(crate::config::LogLevel::Error, "NET", "poll failed");
                break;
            }
            if rc == 0 {
                continue;
            }
            if signal_fd >= 0 && pfds[2].revents & libc::POLLIN != 0 {
                let mut buf = [0u8; 8];
                unsafe {
                    libc::read(
                        signal_fd,
                        buf.as_mut_ptr() as *mut libc::c_void,
                        8,
                    )
                };
                self.logger.log(
                    crate::config::LogLevel::Info,
                    "LIFE",
                    "shutdown signal received",
                );
                break;
            }
            if pfds[1].revents & libc::POLLIN != 0 {
                let mut buf = [0u8; 64];
                unsafe {
                    libc::read(self.wake_read, buf.as_mut_ptr() as *mut libc::c_void, 64)
                };
                break;
            }
            if pfds[0].revents & (libc::POLLERR | libc::POLLHUP) != 0 {
                self.logger.log(
                    crate::config::LogLevel::Error,
                    "NET",
                    "listener became unavailable",
                );
                break;
            }
            if pfds[0].revents & libc::POLLIN != 0 {
                for _ in 0..32 {
                    let client = accept_cloexec(self.listener_fd);
                    if client < 0 {
                        let e = errno();
                        if e == libc::EINTR {
                            continue;
                        }
                        if e == libc::EMFILE || e == libc::ENFILE {
                            queue_full_reports += 1;
                            if queue_full_reports % 100 == 1 {
                                self.logger.log(
                                    crate::config::LogLevel::Warn,
                                    "NET",
                                    "file descriptor limit reached; refusing connections",
                                );
                            }
                        } else if e != libc::EAGAIN && e != libc::EWOULDBLOCK {
                            self.logger
                                .log(crate::config::LogLevel::Warn, "NET", "accept failed");
                        }
                        break;
                    }
                    netutil::configure_client_socket(client, 30, 30);
                    let ip = netutil::peer_ip(client);
                    self.enqueue(client, ip);
                }
            }
        }
    }

    fn enqueue(&self, fd: RawFd, ip: String) {
        let (lock, cv) = &*self.queue;
        let mut q = lock.lock().unwrap();
        if q.items.len() >= MAX_QUEUE {
            drop(q);
            self.stats.blocked.fetch_add(1, Ordering::Relaxed);
            let body = "{\"ok\":false,\"error\":\"Server busy, retry shortly\",\"code\":\"QUEUE_FULL\"}";
            let response = format!(
                "HTTP/1.1 503 Service Unavailable\r\nContent-Type: application/json; charset=utf-8\r\nRetry-After: 1\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                body.len(),
                body
            );
            let _ = send_all(fd, response.as_bytes());
            unsafe { libc::close(fd) };
            return;
        }
        q.items.push_back(PendingClient { fd, ip });
        cv.notify_one();
    }
}

#[derive(Clone)]
pub struct ServerStopHandle {
    running: Arc<AtomicBool>,
    wake_write: RawFd,
}

impl ServerStopHandle {
    pub fn stop(&self) {
        self.running.store(false, Ordering::Release);
        if self.wake_write >= 0 {
            let b = [1u8; 1];
            unsafe { libc::write(self.wake_write, b.as_ptr() as *const libc::c_void, 1) };
        }
    }
}

fn worker_loop(
    queue: Arc<(Mutex<Queue>, Condvar)>,
    running: Arc<AtomicBool>,
    router: Arc<Router>,
    logger: Arc<Logger>,
    stats: Arc<ServerStats>,
) {
    loop {
        let pending = {
            let (lock, cv) = &*queue;
            let mut q = lock.lock().unwrap();
            loop {
                if let Some(p) = q.items.pop_front() {
                    break Some(p);
                }
                if q.stopping {
                    break None;
                }
                q = cv.wait(q).unwrap();
            }
        };
        let pending = match pending {
            Some(p) => p,
            None => return,
        };
        handle_connection(pending.fd, &pending.ip, &running, &router, &logger, &stats);
        unsafe { libc::close(pending.fd) };
    }
}

fn handle_connection(
    fd: RawFd,
    client_ip: &str,
    running: &AtomicBool,
    router: &Router,
    logger: &Logger,
    stats: &ServerStats,
) {
    let mut served = 0usize;
    while running.load(Ordering::Acquire) && served < MAX_REQUESTS_PER_CONNECTION {
        let mut req = match read_http_request_head(fd, 5000) {
            Ok(Some(r)) => r,
            Ok(None) => break,
            Err(e) => {
                if e.code == ErrorCode::BadRequest || e.code == ErrorCode::PayloadTooLarge {
                    let status = if e.code == ErrorCode::PayloadTooLarge {
                        413
                    } else {
                        400
                    };
                    let mut res = HttpResponse {
                        status,
                        content_type: "text/plain; charset=utf-8".to_string(),
                        body: b"Bad request\n".to_vec(),
                        close: true,
                        ..Default::default()
                    };
                    write_response(fd, &mut res, false, stats);
                }
                break;
            }
        };
        let pipelined_extra = (!req.has_content_length && !req.leftover_body.is_empty())
            || (req.has_content_length
                && req.leftover_body.len() as u64 > req.content_length);
        let started = Instant::now();
        let mut res = router.handle(&mut req, fd, client_ip);
        res.head_only = req.method == "HEAD";
        let keep_alive = req.keep_alive && !res.close && !pipelined_extra;
        let sent = write_response(fd, &mut res, keep_alive, stats);
        let latency_ms = started.elapsed().as_secs_f64() * 1000.0;
        let bytes = if res.is_file { res.file_length } else { res.body.len() as u64 };
        let level = if res.status >= 500 {
            crate::config::LogLevel::Error
        } else if res.status >= 400 {
            crate::config::LogLevel::Warn
        } else {
            crate::config::LogLevel::Info
        };
        logger.log_http(
            level,
            client_ip,
            &req.method,
            res.status,
            &req.path,
            bytes,
            latency_ms,
            &res.log_detail.clone(),
        );
        if res.is_file && res.file_fd >= 0 {
            unsafe { libc::close(res.file_fd) };
            res.file_fd = -1;
        }
        if !sent || !keep_alive {
            break;
        }
        if req.content_length > 0 && !req.body_consumed && !discard_request_body(fd, &req) {
            break;
        }
        served += 1;
    }
}

fn discard_request_body(fd: RawFd, req: &HttpRequest) -> bool {
    if !req.has_content_length || req.content_length == 0 {
        return true;
    }
    if req.content_length > 1024 * 1024 {
        return false;
    }
    if req.leftover_body.len() as u64 > req.content_length {
        return false;
    }
    let mut remaining = req.content_length - req.leftover_body.len() as u64;
    let mut chunk = [0u8; 8192];
    while remaining > 0 {
        let want = remaining.min(chunk.len() as u64) as usize;
        match recv_some_timeout(fd, &mut chunk[..want], 5000) {
            Ok(0) => return false,
            Ok(n) => remaining -= n as u64,
            Err(_) => return false,
        }
    }
    true
}

fn write_response(fd: RawFd, res: &mut HttpResponse, keep_alive: bool, stats: &ServerStats) -> bool {
    let mut header = String::with_capacity(1024);
    header.push_str(&format!(
        "HTTP/1.1 {} {}\r\n",
        res.status,
        http_reason_phrase(res.status)
    ));
    header.push_str(&format!("Date: {}\r\n", http_date_now()));
    header.push_str(&format!("Server: {APP_NAME}/{APP_VERSION}\r\n"));
    let defaults: [(&str, &str); 8] = [
        ("X-Content-Type-Options", "nosniff"),
        ("X-Frame-Options", "SAMEORIGIN"),
        ("Referrer-Policy", "no-referrer"),
        (
            "Permissions-Policy",
            "camera=(), microphone=(), geolocation=(), usb=()",
        ),
        ("Cross-Origin-Resource-Policy", "same-origin"),
        ("Cross-Origin-Opener-Policy", "same-origin"),
        (
            "Content-Security-Policy",
            if res.user_content {
                "default-src 'none'; style-src 'none'; script-src 'none'; sandbox; frame-ancestors 'self'"
            } else {
                "default-src 'self'; img-src 'self' data: blob:; media-src 'self' blob:; style-src 'self'; script-src 'self'; font-src 'self'; connect-src 'self'; object-src 'none'; base-uri 'none'; frame-ancestors 'self'; form-action 'self'"
            },
        ),
        ("X-AegisLAN-Version", APP_VERSION),
    ];
    for (name, value) in defaults {
        if !res.has_header(name) {
            header.push_str(&format!("{name}: {}\r\n", sanitize_header_value(value)));
        }
    }
    if res.status != 204 && res.status != 304 && !res.content_type.is_empty() {
        header.push_str(&format!(
            "Content-Type: {}\r\n",
            sanitize_header_value(&res.content_type)
        ));
    }
    if !res.omit_content_length && res.status != 204 && res.status != 304 {
        let len = if res.is_file { res.file_length } else { res.body.len() as u64 };
        header.push_str(&format!("Content-Length: {len}\r\n"));
    }
    if !res.has_header("Cache-Control") {
        header.push_str("Cache-Control: no-store\r\n");
    }
    for (name, value) in &res.headers {
        header.push_str(&format!("{name}: {}\r\n", sanitize_header_value(value)));
    }
    header.push_str(if keep_alive {
        "Connection: keep-alive\r\n"
    } else {
        "Connection: close\r\n"
    });
    header.push_str("\r\n");

    if send_all(fd, header.as_bytes()).is_err() {
        return false;
    }
    if res.head_only || res.status == 204 || res.status == 304 {
        stats.bytes_out.fetch_add(header.len() as u64, Ordering::Relaxed);
        return true;
    }
    if res.is_file {
        if res.file_fd < 0 {
            return false;
        }
        let deadline_sec = ((res.file_length + 32767) / 32768).max(120);
        let started = Instant::now();
        let mut offset = res.file_offset;
        let mut remaining = res.file_length;
        let mut sent_bytes: u64 = 0;
        while remaining > 0 {
            if started.elapsed().as_secs() > deadline_sec {
                return false;
            }
            let chunk = remaining.min(1u64 << 30);
            let n = send_file_range(fd, res.file_fd, &mut offset, chunk as usize);
            if n > 0 {
                remaining -= n as u64;
                sent_bytes += n as u64;
            } else if n < 0 && errno() == libc::EINTR {
                continue;
            } else {
                return false;
            }
        }
        stats
            .bytes_out
            .fetch_add(header.len() as u64 + sent_bytes, Ordering::Relaxed);
        return true;
    }
    if send_all(fd, &res.body).is_err() {
        return false;
    }
    stats
        .bytes_out
        .fetch_add(header.len() as u64 + res.body.len() as u64, Ordering::Relaxed);
    true
}

/// Convenience for tests: a `std::io::Read`-backed shim is not provided;
/// tests drive the parser over a real socketpair.
#[allow(dead_code)]
fn _unused(_: &dyn Read) {}
