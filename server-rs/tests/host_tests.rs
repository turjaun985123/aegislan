//! FFI lifecycle tests for the hosted server (v2.4.0): the exact C
//! ABI the Android app drives through JNI — start on a real port
//! against a temp vault, health check, status JSON, a full pairing
//! redemption through the payload the FFI hands out, the embedded
//! web UI over HTTP, and a clean stop. Plus the failure contract:
//! bad roots and port conflicts come back as errors, never as a
//! silently different server.

use aegislan_rs::ffi::{aegis_free_string, aegis_pair_payload, aegis_start, aegis_status, aegis_stop};
use std::ffi::{CStr, CString};
use std::io::{Read, Write};
use std::net::TcpStream;
use std::os::raw::{c_char, c_void};
use std::path::PathBuf;
use std::time::Duration;

fn free_port() -> u16 {
    let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let p = l.local_addr().unwrap().port();
    drop(l);
    p
}

fn make_vault(tag: &str) -> PathBuf {
    let vault = std::env::temp_dir().join(format!(
        "aegislan-rs-host-{}-{}",
        std::process::id(),
        tag
    ));
    let _ = std::fs::remove_dir_all(&vault);
    std::fs::create_dir_all(&vault).unwrap();
    std::fs::write(vault.join("hello.txt"), b"hosted hello").unwrap();
    vault
}

fn take_string(ptr: *mut c_char) -> Option<String> {
    if ptr.is_null() {
        return None;
    }
    let s = unsafe { CStr::from_ptr(ptr) }.to_string_lossy().into_owned();
    aegis_free_string(ptr);
    Some(s)
}

fn start_ok(root: &PathBuf, port: u16) -> *mut c_void {
    let c_root = CString::new(root.to_string_lossy().into_owned()).unwrap();
    let mut err: *mut c_char = std::ptr::null_mut();
    let handle = aegis_start(c_root.as_ptr(), port, &mut err);
    assert!(
        !handle.is_null(),
        "aegis_start failed: {}",
        take_string(err).unwrap_or_else(|| "<no error>".to_string())
    );
    handle
}

fn http(port: u16, raw: &str) -> String {
    let mut s = TcpStream::connect(("127.0.0.1", port)).unwrap();
    s.set_read_timeout(Some(Duration::from_secs(10))).unwrap();
    s.write_all(raw.as_bytes()).unwrap();
    let mut out = String::new();
    let _ = s.read_to_string(&mut out);
    out
}

fn wait_for_health(port: u16) -> String {
    let mut last = String::new();
    for _ in 0..200 {
        if let Ok(mut s) = TcpStream::connect(("127.0.0.1", port)) {
            let _ = s.set_read_timeout(Some(Duration::from_secs(2)));
            let _ = s.write_all(b"GET /healthz HTTP/1.1\r\nHost: 127.0.0.1\r\nConnection: close\r\n\r\n");
            let mut out = String::new();
            let _ = s.read_to_string(&mut out);
            if out.contains("200") {
                return out;
            }
            last = out;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    panic!("server on {port} never became healthy; last response: {last}");
}

/// Pull one `key=value` pair out of the pairing payload's query part.
fn payload_param(payload: &str, key: &str) -> String {
    for part in payload.split(['?', '&']) {
        if let Some(v) = part.strip_prefix(&format!("{key}=")) {
            return v.to_string();
        }
    }
    panic!("payload {payload} has no {key}=");
}

#[test]
fn ffi_lifecycle_health_status_pairing_and_web_ui() {
    let vault = make_vault("lifecycle");
    let port = free_port();
    let handle = start_ok(&vault, port);

    // Health: the hosted instance answers like the binary does.
    let health = wait_for_health(port);
    assert!(health.contains("\"ok\":true"), "health body: {health}");
    assert!(health.contains("\"version\":\"2.4.1\""), "health body: {health}");

    // Status JSON: hosting, right port, a PIN was auto-generated.
    let status = take_string(aegis_status(handle)).expect("status string");
    assert!(status.contains("\"state\":\"hosting\""), "status: {status}");
    assert!(status.contains(&format!("\"port\":{port}")), "status: {status}");
    assert!(status.contains("\"pin\":\""), "status: {status}");
    assert!(status.contains("\"root_name\":\""), "status: {status}");

    // The embedded web UI is served by the hosted instance too.
    let index = http(port, "GET / HTTP/1.1\r\nHost: 127.0.0.1\r\nConnection: close\r\n\r\n");
    assert!(index.contains("200"), "index status: {}", &index[..index.len().min(80)]);
    assert!(index.contains("AegisLAN"), "index should be the web UI");

    // Pairing: the payload the FFI hands the app redeems over HTTP
    // exactly like a desktop server's terminal QR — wrong sid is a
    // SERVER_MISMATCH that does not consume the ticket, the correct
    // redemption issues a token, and a replay is refused.
    let payload = take_string(aegis_pair_payload(handle)).expect("pair payload");
    assert!(
        payload.starts_with("aegislan://pair?v=1&url="),
        "payload: {payload}"
    );
    let ticket = payload_param(&payload, "t");
    let sid = payload_param(&payload, "sid");

    let wrong = http(
        port,
        &format!(
            "POST /api/pair HTTP/1.1\r\nHost: 127.0.0.1\r\nX-AegisLAN: 1\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
            format!("{{\"ticket\":\"{ticket}\",\"sid\":\"deadbeef\"}}").len(),
            format!("{{\"ticket\":\"{ticket}\",\"sid\":\"deadbeef\"}}")
        ),
    );
    assert!(wrong.contains("401"), "wrong sid status: {wrong}");
    assert!(wrong.contains("SERVER_MISMATCH"), "wrong sid body: {wrong}");

    let body = format!("{{\"ticket\":\"{ticket}\",\"sid\":\"{sid}\"}}");
    let redeem = http(
        port,
        &format!(
            "POST /api/pair HTTP/1.1\r\nHost: 127.0.0.1\r\nX-AegisLAN: 1\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
            body.len(),
            body
        ),
    );
    assert!(redeem.contains("200"), "redeem status: {redeem}");
    assert!(redeem.contains("\"token\""), "redeem body: {redeem}");

    let replay = http(
        port,
        &format!(
            "POST /api/pair HTTP/1.1\r\nHost: 127.0.0.1\r\nX-AegisLAN: 1\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
            body.len(),
            body
        ),
    );
    assert!(replay.contains("401"), "replay status: {replay}");
    assert!(replay.contains("PAIR_TICKET_INVALID"), "replay body: {replay}");

    // Stop: clean shutdown, and the port is released afterwards.
    assert_eq!(aegis_stop(handle), 0);
    assert!(
        TcpStream::connect(("127.0.0.1", port)).is_err(),
        "port {port} should be closed after aegis_stop"
    );
    let _ = std::fs::remove_dir_all(&vault);
}

#[test]
fn ffi_start_failures_are_reported_not_silenced() {
    // Null path.
    let mut err: *mut c_char = std::ptr::null_mut();
    let handle = aegis_start(std::ptr::null(), 0, &mut err);
    assert!(handle.is_null());
    assert!(take_string(err).is_some());

    // Nonexistent root.
    let missing = std::env::temp_dir().join(format!(
        "aegislan-rs-host-missing-{}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&missing);
    let c_root = CString::new(missing.to_string_lossy().into_owned()).unwrap();
    let mut err: *mut c_char = std::ptr::null_mut();
    let handle = aegis_start(c_root.as_ptr(), free_port(), &mut err);
    assert!(handle.is_null());
    let message = take_string(err).expect("error string for bad root");
    assert!(!message.is_empty());

    // Null-handle calls are safe no-ops with the documented results.
    assert!(aegis_status(std::ptr::null_mut()).is_null());
    assert!(aegis_pair_payload(std::ptr::null_mut()).is_null());
    assert_eq!(aegis_stop(std::ptr::null_mut()), -1);
    aegis_free_string(std::ptr::null_mut());
}

#[test]
fn ffi_port_conflict_is_an_error_not_a_repick() {
    let vault = make_vault("conflict");
    let port = free_port();
    let first = start_ok(&vault, port);
    wait_for_health(port);

    // A second instance on the SAME port must fail with an error —
    // the hosted server never silently moves to another port.
    let c_root = CString::new(vault.to_string_lossy().into_owned()).unwrap();
    let mut err: *mut c_char = std::ptr::null_mut();
    let second = aegis_start(c_root.as_ptr(), port, &mut err);
    assert!(second.is_null(), "second bind on {port} must fail");
    let message = take_string(err).expect("error string for port conflict");
    assert!(!message.is_empty(), "conflict error must say something");

    assert_eq!(aegis_stop(first), 0);
    let _ = std::fs::remove_dir_all(&vault);
}
