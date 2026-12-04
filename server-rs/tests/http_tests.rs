//! HTTP parser unit tests (over a real socketpair) and full-stack tests
//! driving the whole server over TCP: pipeline gates, pairing flow,
//! Range/ETag, upload collision, census pending→exact, locked mode.

use aegislan_rs::auth::AuthManager;
use aegislan_rs::config::{SecurityMode, ServerConfig};
use aegislan_rs::http::{
    parse_flat_json_object, parse_query_string, parse_single_byte_range, read_http_request_head,
    HttpServer, ServerStats,
};
use aegislan_rs::logger::Logger;
use aegislan_rs::plat::RawFd;
use aegislan_rs::router::Router;
use aegislan_rs::vfs::SafeVfs;
use std::io::{Read, Write};
use std::net::TcpStream;
use std::path::PathBuf;
use std::sync::Arc;

// ---------------------------------------------------------------------------
// Parser tests over a socketpair (Unix) / loopback pair (Windows)
// ---------------------------------------------------------------------------

#[cfg(unix)]
fn socketpair_with(bytes: &[u8]) -> RawFd {
    let mut fds = [0 as RawFd; 2];
    let rc = unsafe { libc::socketpair(libc::AF_UNIX, libc::SOCK_STREAM, 0, fds.as_mut_ptr()) };
    assert_eq!(rc, 0);
    let mut rest = bytes;
    while !rest.is_empty() {
        let n = unsafe {
            libc::send(fds[1], rest.as_ptr() as *const libc::c_void, rest.len(), 0)
        };
        assert!(n > 0);
        rest = &rest[n as usize..];
    }
    unsafe { libc::shutdown(fds[1], libc::SHUT_WR) };
    fds[0]
}

/// Windows has no socketpair: a loopback TCP pair stands in. The
/// writer stream is leaked (not closed) so its raw socket stays open
/// for the life of the test, mirroring the leaked write-end fd on
/// Unix; shutdown(Write) gives the reader its EOF.
#[cfg(windows)]
fn socketpair_with(bytes: &[u8]) -> RawFd {
    use std::io::Write as _;
    use std::net::TcpListener;
    use std::os::windows::io::IntoRawSocket;
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let mut writer = TcpStream::connect(addr).unwrap();
    let (reader, _) = listener.accept().unwrap();
    writer.write_all(bytes).unwrap();
    writer.shutdown(std::net::Shutdown::Write).unwrap();
    std::mem::forget(writer);
    reader.into_raw_socket() as RawFd
}

#[test]
fn parser_basic_request() {
    let fd = socketpair_with(b"GET /api/list?path=%2F HTTP/1.1\r\nHost: 127.0.0.1\r\nX-Test:  a b \r\n\r\n");
    let req = read_http_request_head(fd, 5000).unwrap().expect("request");
    assert_eq!(req.method, "GET");
    assert_eq!(req.path, "/api/list");
    assert_eq!(req.query, "path=%2F");
    assert_eq!(req.version, "HTTP/1.1");
    assert!(req.keep_alive);
    assert_eq!(req.header("x-test"), Some("a b"));
    aegislan_rs::plat::close_socket(fd);
}

#[test]
fn parser_http10_and_connection_close() {
    let fd = socketpair_with(b"GET / HTTP/1.0\r\nHost: x\r\n\r\n");
    let req = read_http_request_head(fd, 5000).unwrap().unwrap();
    assert!(!req.keep_alive);
    aegislan_rs::plat::close_socket(fd);
    let fd = socketpair_with(b"GET / HTTP/1.1\r\nHost: x\r\nConnection: keep-alive, close\r\n\r\n");
    let req = read_http_request_head(fd, 5000).unwrap().unwrap();
    assert!(!req.keep_alive, "close substring wins");
    aegislan_rs::plat::close_socket(fd);
}

#[test]
fn parser_rejects_bad_version_and_target() {
    for raw in [
        &b"GET / HTTP/2.0\r\n\r\n"[..],
        b"GET * HTTP/1.1\r\n\r\n",
        b"GET http://x/ HTTP/1.1\r\n\r\n",
        b"GET  / HTTP/1.1\r\n\r\n",
        b"GET / HTTP/1.1 extra\r\n\r\n",
    ] {
        let fd = socketpair_with(raw);
        let res = read_http_request_head(fd, 5000);
        assert!(res.is_err(), "input {raw:?} must fail");
        aegislan_rs::plat::close_socket(fd);
    }
}

#[test]
fn parser_header_merge_and_content_length_rules() {
    let fd = socketpair_with(
        b"POST /x HTTP/1.1\r\nHost: x\r\nX-M: 1\r\nX-M: 2\r\nContent-Length: 5\r\nContent-Length: 5\r\n\r\n",
    );
    let req = read_http_request_head(fd, 5000).unwrap().unwrap();
    assert_eq!(req.header("x-m"), Some("1, 2"));
    assert_eq!(req.content_length, 5);
    aegislan_rs::plat::close_socket(fd);

    let fd = socketpair_with(
        b"POST /x HTTP/1.1\r\nHost: x\r\nContent-Length: 5\r\nContent-Length: 6\r\n\r\n",
    );
    assert!(read_http_request_head(fd, 5000).is_err());
    aegislan_rs::plat::close_socket(fd);

    let fd = socketpair_with(b"POST /x HTTP/1.1\r\nHost: x\r\nTransfer-Encoding: chunked\r\n\r\n");
    let err = read_http_request_head(fd, 5000).err().unwrap();
    assert_eq!(err.message, "Transfer-Encoding not supported");
    aegislan_rs::plat::close_socket(fd);
}

#[test]
fn parser_leftover_body_captured() {
    let fd = socketpair_with(b"POST /x HTTP/1.1\r\nHost: x\r\nContent-Length: 4\r\n\r\nBODY");
    let req = read_http_request_head(fd, 5000).unwrap().unwrap();
    assert_eq!(req.leftover_body, b"BODY".to_vec());
    aegislan_rs::plat::close_socket(fd);
}

#[test]
fn query_string_rules() {
    let p = parse_query_string("a=1&b=two+words&a=last&c=%41%42&bad=%zz&=drop&noval");
    assert_eq!(p.get("a").unwrap(), "last");
    assert_eq!(p.get("b").unwrap(), "two words");
    assert_eq!(p.get("c").unwrap(), "AB");
    assert_eq!(p.get("bad").unwrap(), "");
    assert_eq!(p.get("noval").unwrap(), "");
    assert!(!p.contains_key(""));
}

#[test]
fn range_parser_rules() {
    assert_eq!(parse_single_byte_range("bytes=0-3", 10), Some((0, 3)));
    assert_eq!(parse_single_byte_range("bytes=4-", 10), Some((4, 9)));
    assert_eq!(parse_single_byte_range("bytes=-3", 10), Some((7, 9)));
    assert_eq!(parse_single_byte_range("bytes=-99", 10), Some((0, 9)));
    assert_eq!(parse_single_byte_range("bytes=0-99", 10), Some((0, 9)));
    assert_eq!(parse_single_byte_range("bytes=-0", 10), None);
    assert_eq!(parse_single_byte_range("bytes=10-", 10), None);
    assert_eq!(parse_single_byte_range("bytes=100-200", 10), None);
    assert_eq!(parse_single_byte_range("bytes=5-2", 10), None);
    assert_eq!(parse_single_byte_range("bytes=0-1,3-4", 10), None);
    assert_eq!(parse_single_byte_range("items=0-1", 10), None);
    assert_eq!(parse_single_byte_range("bytes=0-1", 0), None);
}

#[test]
fn flat_json_rules() {
    let m = parse_flat_json_object(br#"{"pin":"123456","n":42,"ok":true}"#).unwrap();
    assert_eq!(m.get("pin").unwrap(), "123456");
    assert_eq!(m.get("n").unwrap(), "42");
    assert_eq!(m.get("ok").unwrap(), "true");
    let m = parse_flat_json_object(br#"{"a":"x\ny\"z"}"#).unwrap();
    assert_eq!(m.get("a").unwrap(), "x\ny\"z");
    assert!(parse_flat_json_object(br#"{"a":"\u0041"}"#).is_err());
    assert!(parse_flat_json_object(b"not json").is_err());
    assert!(parse_flat_json_object(b"{}").unwrap().is_empty());
    // Trailing content after '}' is not checked.
    assert!(parse_flat_json_object(b"{} garbage").is_ok());
}

// ---------------------------------------------------------------------------
// Full-stack tests
// ---------------------------------------------------------------------------

use aegislan_rs::http::ServerStopHandle;

struct TestServer {
    port: u16,
    stop: ServerStopHandle,
    run_thread: Option<std::thread::JoinHandle<()>>,
    vault: PathBuf,
}

fn free_port() -> u16 {
    let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let p = l.local_addr().unwrap().port();
    drop(l);
    p
}

fn start_server(tag: &str, mode: SecurityMode, files: &[(&str, &[u8])]) -> TestServer {
    let vault = std::env::temp_dir().join(format!(
        "aegislan-rs-http-{}-{}",
        std::process::id(),
        tag
    ));
    let _ = std::fs::remove_dir_all(&vault);
    std::fs::create_dir_all(&vault).unwrap();
    for (name, data) in files {
        let p = vault.join(name);
        if let Some(parent) = p.parent() {
            std::fs::create_dir_all(parent).unwrap();
        }
        std::fs::write(p, data).unwrap();
    }
    let port = free_port();
    let mut cfg = ServerConfig::default();
    cfg.bind_host = "127.0.0.1".to_string();
    cfg.port = port;
    cfg.root_dir = vault.clone();
    cfg.security_mode = mode;
    cfg.custom_pin = Some("123456".to_string());
    cfg.worker_threads = 4;
    cfg.enable_discovery = false;
    let vfs = Arc::new(SafeVfs::create(&vault, false).unwrap());
    let logger = Arc::new(Logger::new(
        aegislan_rs::config::LogLevel::Error,
        false,
        false,
        true,
    ));
    let auth = Arc::new(AuthManager::new(mode, Some("123456".to_string())));
    let stats = Arc::new(ServerStats::new());
    let router = Arc::new(Router::new(
        cfg.clone(),
        vfs,
        auth,
        logger.clone(),
        stats.clone(),
        Vec::new(),
        "test-host".to_string(),
    ));
    let mut server = HttpServer::new(cfg, router, logger, stats);
    server.start().expect("start");
    let stop = server.stop_handle();
    let run_thread = std::thread::spawn(move || {
        let mut server = server;
        server.run(-1);
    });
    for _ in 0..200 {
        if TcpStream::connect(("127.0.0.1", port)).is_ok() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    TestServer {
        port,
        stop,
        run_thread: Some(run_thread),
        vault,
    }
}

impl TestServer {
    fn shutdown(mut self) {
        self.stop.stop();
        if let Some(t) = self.run_thread.take() {
            let _ = t.join();
        }
        let _ = std::fs::remove_dir_all(&self.vault);
    }
}

fn request(port: u16, raw: &str) -> String {
    let mut s = TcpStream::connect(("127.0.0.1", port)).unwrap();
    s.set_read_timeout(Some(std::time::Duration::from_secs(10))).unwrap();
    s.write_all(raw.as_bytes()).unwrap();
    let mut out = Vec::new();
    let mut buf = [0u8; 16384];
    loop {
        match s.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => out.extend_from_slice(&buf[..n]),
            Err(_) => break,
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn status_of(resp: &str) -> u16 {
    resp.split_whitespace()
        .nth(1)
        .unwrap_or("0")
        .parse()
        .unwrap_or(0)
}

fn body_of(resp: &str) -> &str {
    resp.split("\r\n\r\n").nth(1).unwrap_or("")
}

fn get(port: u16, path: &str, extra_headers: &str) -> String {
    request(
        port,
        &format!(
            "GET {path} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nConnection: close\r\n{extra_headers}\r\n"
        ),
    )
}

fn auth_token(port: u16) -> String {
    let resp = request(
        port,
        &format!(
            "POST /api/auth HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nX-AegisLAN: 1\r\nContent-Type: application/json\r\nContent-Length: 16\r\nConnection: close\r\n\r\n{{\"pin\":\"123456\"}}"
        ),
    );
    assert_eq!(status_of(&resp), 200, "auth resp: {resp}");
    let body = body_of(&resp);
    let start = body.find("\"token\":\"").unwrap() + 9;
    body[start..start + 64].to_string()
}

#[test]
fn stack_health_and_host_gate() {
    let srv = start_server("health", SecurityMode::Balanced, &[("hello.txt", b"hello")]);
    let resp = get(srv.port, "/api/health", "");
    assert_eq!(status_of(&resp), 200);
    assert!(body_of(&resp).contains("\"service\":\"aegislan\""));
    // Unknown Host -> 421 BAD_HOST.
    let resp = request(
        srv.port,
        &format!(
            "GET /api/health HTTP/1.1\r\nHost: evil.example\r\nConnection: close\r\n\r\n"
        ),
    );
    assert_eq!(status_of(&resp), 421);
    assert!(body_of(&resp).contains("\"code\":\"BAD_HOST\""));
    srv.shutdown();
}

#[test]
fn stack_csrf_gate() {
    let srv = start_server("csrf", SecurityMode::Balanced, &[]);
    // POST /api/auth without X-AegisLAN -> 403 CSRF_BLOCKED.
    let resp = request(
        srv.port,
        &format!(
            "POST /api/auth HTTP/1.1\r\nHost: 127.0.0.1:{}\r\nContent-Length: 16\r\nConnection: close\r\n\r\n{{\"pin\":\"123456\"}}",
            srv.port
        ),
    );
    assert_eq!(status_of(&resp), 403);
    assert!(body_of(&resp).contains("\"code\":\"CSRF_BLOCKED\""));
    srv.shutdown();
}

#[test]
fn stack_pairing_flow() {
    let srv = start_server("pair", SecurityMode::Balanced, &[("hello.txt", b"hello")]);
    // Mint without a session -> 401.
    let resp = request(
        srv.port,
        &format!(
            "POST /api/pair/ticket HTTP/1.1\r\nHost: 127.0.0.1:{}\r\nX-AegisLAN: 1\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
            srv.port
        ),
    );
    assert_eq!(status_of(&resp), 401);
    // Authenticate, then mint.
    let token = auth_token(srv.port);
    let resp = request(
        srv.port,
        &format!(
            "POST /api/pair/ticket HTTP/1.1\r\nHost: 127.0.0.1:{}\r\nX-AegisLAN: 1\r\nAuthorization: Bearer {token}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
            srv.port
        ),
    );
    assert_eq!(status_of(&resp), 200, "mint resp: {resp}");
    let body = body_of(&resp).to_string();
    let payload_start = body.find("\"payload\":\"").unwrap() + 11;
    let payload_end = body[payload_start..].find('"').unwrap() + payload_start;
    let payload = &body[payload_start..payload_end];
    assert!(payload.starts_with("aegislan://pair?v=1&url="), "payload: {payload}");
    // Extract ticket + sid from the payload.
    let ticket = payload
        .split("&t=")
        .nth(1)
        .unwrap()
        .split('&')
        .next()
        .unwrap()
        .to_string();
    let sid = payload.split("&sid=").nth(1).unwrap().split('&').next().unwrap().to_string();
    // Wrong sid -> SERVER_MISMATCH, ticket NOT consumed.
    let redeem_body = format!("{{\"ticket\":\"{ticket}\",\"sid\":\"deadbeef\"}}");
    let resp = request(
        srv.port,
        &format!(
            "POST /api/pair HTTP/1.1\r\nHost: 127.0.0.1:{}\r\nX-AegisLAN: 1\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
            srv.port,
            redeem_body.len(),
            redeem_body
        ),
    );
    assert_eq!(status_of(&resp), 401);
    assert!(body_of(&resp).contains("\"code\":\"SERVER_MISMATCH\""));
    // Correct redeem works (mismatch did not consume).
    let redeem_body = format!("{{\"ticket\":\"{ticket}\",\"sid\":\"{sid}\"}}");
    let resp = request(
        srv.port,
        &format!(
            "POST /api/pair HTTP/1.1\r\nHost: 127.0.0.1:{}\r\nX-AegisLAN: 1\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
            srv.port,
            redeem_body.len(),
            redeem_body
        ),
    );
    assert_eq!(status_of(&resp), 200, "redeem resp: {resp}");
    // Replay -> 401 PAIR_TICKET_INVALID.
    let resp = request(
        srv.port,
        &format!(
            "POST /api/pair HTTP/1.1\r\nHost: 127.0.0.1:{}\r\nX-AegisLAN: 1\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
            srv.port,
            redeem_body.len(),
            redeem_body
        ),
    );
    assert_eq!(status_of(&resp), 401);
    assert!(body_of(&resp).contains("\"code\":\"PAIR_TICKET_INVALID\""));
    srv.shutdown();
}

#[test]
fn stack_range_and_etag() {
    let srv = start_server(
        "range",
        SecurityMode::Balanced,
        &[("hello.txt", b"hello from aegislan")],
    );
    let resp = get(srv.port, "/api/file?path=/hello.txt", "Range: bytes=0-4\r\n");
    assert_eq!(status_of(&resp), 206);
    assert_eq!(body_of(&resp), "hello");
    assert!(resp.contains("Content-Range: bytes 0-4/19"));
    // Unsatisfiable -> 416.
    let resp = get(srv.port, "/api/file?path=/hello.txt", "Range: bytes=100-200\r\n");
    assert_eq!(status_of(&resp), 416);
    // Garbage range ignored -> 200 full body.
    let resp = get(srv.port, "/api/file?path=/hello.txt", "Range: bananas\r\n");
    assert_eq!(status_of(&resp), 200);
    assert_eq!(body_of(&resp), "hello from aegislan");
    // ETag round-trip -> 304.
    let resp = get(srv.port, "/api/file?path=/hello.txt", "");
    let etag_line = resp
        .lines()
        .find(|l| l.to_lowercase().starts_with("etag:"))
        .unwrap()
        .to_string();
    let etag = etag_line.splitn(2, ':').nth(1).unwrap().trim().to_string();
    let resp = get(
        srv.port,
        "/api/file?path=/hello.txt",
        &format!("If-None-Match: {etag}\r\n"),
    );
    assert_eq!(status_of(&resp), 304);
    srv.shutdown();
}

#[test]
fn stack_upload_collision() {
    let srv = start_server("upload", SecurityMode::Balanced, &[]);
    let token = auth_token(srv.port);
    let put = |port: u16, query: &str, data: &[u8]| -> String {
        let mut raw = format!(
            "PUT /api/file?{query} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nX-AegisLAN: 1\r\nAuthorization: Bearer {token}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
            data.len()
        )
        .into_bytes();
        raw.extend_from_slice(data);
        let mut s = TcpStream::connect(("127.0.0.1", port)).unwrap();
        s.set_read_timeout(Some(std::time::Duration::from_secs(10))).unwrap();
        s.write_all(&raw).unwrap();
        let mut out = Vec::new();
        let mut buf = [0u8; 8192];
        loop {
            match s.read(&mut buf) {
                Ok(0) => break,
                Ok(n) => out.extend_from_slice(&buf[..n]),
                Err(_) => break,
            }
        }
        String::from_utf8_lossy(&out).into_owned()
    };
    let resp = put(srv.port, "path=/&name=a.txt", b"first");
    assert_eq!(status_of(&resp), 201, "upload resp: {resp}");
    assert!(body_of(&resp).contains("\"path\":\"//a.txt\""), "root double-slash quirk: {resp}");
    let resp = put(srv.port, "path=/&name=a.txt", b"second");
    assert_eq!(status_of(&resp), 409);
    assert!(body_of(&resp).contains("\"code\":\"ALREADY_EXISTS\""));
    let resp = put(srv.port, "path=/&name=a.txt&overwrite=1", b"second");
    assert_eq!(status_of(&resp), 201);
    let resp = get(srv.port, "/api/file?path=/a.txt", "");
    assert_eq!(body_of(&resp), "second");
    srv.shutdown();
}

#[test]
fn stack_census_pending_then_exact() {
    let mut files: Vec<(String, Vec<u8>)> = Vec::new();
    for i in 0..50 {
        files.push((format!("f{i}.txt"), b"x".to_vec()));
    }
    let refs: Vec<(&str, &[u8])> = files
        .iter()
        .map(|(n, d)| (n.as_str(), d.as_slice()))
        .collect();
    let srv = start_server("census", SecurityMode::Balanced, &refs);
    // Poll /api/info until the census lands with exact counts.
    let mut exact = false;
    for _ in 0..100 {
        let resp = get(srv.port, "/api/info", "");
        let body = body_of(&resp);
        if body.contains("\"summary_pending\":false")
            && body.contains("\"files\":50")
            && body.contains("\"dirs\":0")
        {
            exact = true;
            break;
        }
        if body.contains("\"summary_pending\":true") {
            assert!(body.contains("\"summary\":null"), "pending must carry null summary: {body}");
        }
        std::thread::sleep(std::time::Duration::from_millis(25));
    }
    assert!(exact, "census never landed exact");
    srv.shutdown();
}

#[test]
fn stack_locked_mode() {
    let srv = start_server("locked", SecurityMode::Locked, &[("hello.txt", b"hello")]);
    // Unauthenticated list -> 401.
    let resp = get(srv.port, "/api/list?path=/", "");
    assert_eq!(status_of(&resp), 401);
    // Info is masked in the locked view.
    let resp = get(srv.port, "/api/info", "");
    assert_eq!(status_of(&resp), 200);
    assert!(body_of(&resp).contains("\"hostname\":\"protected\""));
    assert!(body_of(&resp).contains("\"root_name\":\"Protected vault\""));
    // After auth, list works.
    let token = auth_token(srv.port);
    let resp = get(
        srv.port,
        "/api/list?path=/",
        &format!("Authorization: Bearer {token}\r\n"),
    );
    assert_eq!(status_of(&resp), 200);
    assert!(body_of(&resp).contains("hello.txt"));
    srv.shutdown();
}

#[test]
fn stack_assets_and_404() {
    let srv = start_server("assets", SecurityMode::Balanced, &[]);
    let resp = get(srv.port, "/", "");
    assert_eq!(status_of(&resp), 200);
    assert!(resp.to_lowercase().contains("content-type: text/html"));
    let resp = get(srv.port, "/assets/app.js", "");
    assert_eq!(status_of(&resp), 200);
    let resp = get(srv.port, "/no-such-page", "");
    assert_eq!(status_of(&resp), 404);
    let resp = get(srv.port, "/api/nope", "");
    assert_eq!(status_of(&resp), 404);
    assert!(body_of(&resp).contains("\"error\":\"Unknown API endpoint\""));
    srv.shutdown();
}
