//! Regression test for the v2.5.2 Connect-tab field bug: signing in
//! from the desktop GUI failed with "The server refused the sign-in
//! (HTTP 403)" even with the correct PIN, while the browser web UI
//! and the Android app signed in fine against the same server.
//!
//! Root cause: the server's CSRF gate refuses every state-changing
//! request that lacks the `X-AegisLAN: 1` API-client marker header.
//! The web UI (web/app.js) and the Android app (ApiClient.kt) both
//! send it; the GUI's hand-rolled client in gui/connect.rs did not,
//! so its POST /api/auth died at the gate (403 CSRF_BLOCKED) before
//! the PIN was ever checked. The fix is GUI-side — the gate is the
//! contract and is NOT weakened.
//!
//! This test drives the GUI's ACTUAL sign-in function
//! (`gui::connect::sign_in`, the same code the Connect tab runs)
//! against a live hosted server spawned through the FFI, and pins
//! the whole contract:
//!   1. a raw POST /api/auth WITHOUT the marker → 403 CSRF_BLOCKED
//!      (the reproduced bug, at the wire level);
//!   2. the same POST WITH the marker + the correct PIN → 200;
//!   3. `sign_in` with the correct PIN → SignedIn;
//!   4. `sign_in` with a wrong PIN → Failed("That PIN is not correct.")
//!      (the gate fix must not turn PIN failures into successes).
#![cfg(all(feature = "gui", not(target_os = "android")))]

use aegislan_rs::ffi::{aegis_free_string, aegis_start, aegis_status, aegis_stop};
use aegislan_rs::gui::connect::{sign_in, ServerAddr, SignInOutcome};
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

fn make_vault() -> PathBuf {
    let vault = std::env::temp_dir().join(format!(
        "aegislan-rs-gui-signin-{}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&vault);
    std::fs::create_dir_all(&vault).unwrap();
    std::fs::write(vault.join("hello.txt"), b"signin hello").unwrap();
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

fn http(port: u16, raw: &str) -> String {
    let mut s = TcpStream::connect(("127.0.0.1", port)).unwrap();
    s.set_read_timeout(Some(Duration::from_secs(10))).unwrap();
    s.write_all(raw.as_bytes()).unwrap();
    let mut out = String::new();
    let _ = s.read_to_string(&mut out);
    out
}

fn wait_for_health(port: u16) {
    for _ in 0..200 {
        if let Ok(mut s) = TcpStream::connect(("127.0.0.1", port)) {
            let _ = s.set_read_timeout(Some(Duration::from_secs(2)));
            let _ = s.write_all(
                b"GET /healthz HTTP/1.1\r\nHost: 127.0.0.1\r\nConnection: close\r\n\r\n",
            );
            let mut out = String::new();
            let _ = s.read_to_string(&mut out);
            if out.contains("200") {
                return;
            }
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    panic!("server on {port} never became healthy");
}

/// Pull the `"pin":"…"` value out of the FFI status JSON.
fn status_pin(status: &str) -> String {
    let start = status
        .find("\"pin\":\"")
        .expect("status JSON carries a pin")
        + "\"pin\":\"".len();
    let rest = &status[start..];
    let end = rest.find('"').expect("pin value is quoted");
    rest[..end].to_string()
}

fn auth_post(port: u16, pin: &str, with_marker: bool) -> String {
    let body = format!("{{\"pin\":\"{pin}\"}}");
    let marker = if with_marker { "X-AegisLAN: 1\r\n" } else { "" };
    http(
        port,
        &format!(
            "POST /api/auth HTTP/1.1\r\nHost: 127.0.0.1\r\n{marker}Content-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
            body.len()
        ),
    )
}

#[test]
fn gui_sign_in_satisfies_the_csrf_gate_and_the_pin_check() {
    let vault = make_vault();
    let port = free_port();
    let c_root = CString::new(vault.to_string_lossy().into_owned()).unwrap();
    let mut err: *mut c_char = std::ptr::null_mut();
    let handle: *mut c_void = aegis_start(c_root.as_ptr(), port, &mut err);
    assert!(
        !handle.is_null(),
        "aegis_start failed: {}",
        take_string(err).unwrap_or_else(|| "<no error>".to_string())
    );
    wait_for_health(port);

    let status = take_string(aegis_status(handle)).expect("status string");
    let pin = status_pin(&status);
    assert!(!pin.is_empty(), "hosted server auto-generates a PIN");

    // 1. THE BUG, reproduced at the wire level: the v2.5.2 GUI's
    // request shape (no X-AegisLAN marker) is refused by the CSRF
    // gate even with the correct PIN.
    let refused = auth_post(port, &pin, false);
    assert!(
        refused.contains("403"),
        "marker-less POST must be 403, got: {refused}"
    );
    assert!(
        refused.contains("CSRF_BLOCKED"),
        "marker-less POST must be CSRF_BLOCKED, got: {refused}"
    );

    // 2. With the marker (what the web UI and Android send), the
    // same PIN is accepted.
    let accepted = auth_post(port, &pin, true);
    assert!(
        accepted.contains("200"),
        "marked POST with the correct PIN must be 200, got: {accepted}"
    );

    // 3. The GUI's own sign-in path now succeeds end to end.
    let addr = ServerAddr {
        host: "127.0.0.1".to_string(),
        port,
    };
    match sign_in(&addr, &pin) {
        SignInOutcome::SignedIn { label, url } => {
            assert!(label.contains("—"), "label: {label}");
            assert_eq!(url, format!("http://127.0.0.1:{port}"));
        }
        other => panic!("sign_in with the correct PIN must succeed, got: {other:?}"),
    }

    // 4. …and a wrong PIN still fails as a PIN failure (the gate
    // fix must not have bought success by weakening the PIN check).
    let wrong_pin = if pin == "000000" { "111111" } else { "000000" };
    match sign_in(&addr, wrong_pin) {
        SignInOutcome::Failed(msg) => {
            assert_eq!(msg, "That PIN is not correct.");
        }
        other => panic!("sign_in with a wrong PIN must fail, got: {other:?}"),
    }

    assert_eq!(aegis_stop(handle), 0);
    let _ = std::fs::remove_dir_all(&vault);
}
