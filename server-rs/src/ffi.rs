//! C ABI over the hosted server (`host.rs`) — the surface the
//! Android app's JNI bridge wraps, and the surface the FFI lifecycle
//! tests exercise on desktop CI. Deliberately tiny:
//!
//! ```c
//! void* aegis_start(const char* root_path_utf8, uint16_t port, char** out_err);
//! char* aegis_status(void* handle);        // JSON; free with aegis_free_string
//! char* aegis_pair_payload(void* handle);  // string or NULL
//! int   aegis_stop(void* handle);          // consumes the handle
//! void  aegis_free_string(char* s);
//! ```
//!
//! Ownership: a successful `aegis_start` returns an opaque handle
//! owned by the caller; `aegis_stop` consumes it exactly once. Every
//! returned `char*` is heap-allocated and must be released with
//! `aegis_free_string`. All entry points are panic-guarded — nothing
//! unwinds across the C boundary — and null-tolerant.

use crate::config::DEFAULT_HTTP_PORT;
use crate::host::{HostOptions, HostedServer};
use std::ffi::{CStr, CString};
use std::os::raw::{c_char, c_int, c_void};
use std::path::PathBuf;

fn to_c_string(s: String) -> *mut c_char {
    match CString::new(s) {
        Ok(c) => c.into_raw(),
        // A status string with an interior NUL cannot cross the ABI;
        // fall back to an empty string rather than leaking/aborting.
        Err(_) => CString::new("").unwrap().into_raw(),
    }
}

fn write_err(out_err: *mut *mut c_char, message: &str) {
    if !out_err.is_null() {
        unsafe {
            *out_err = to_c_string(message.to_string());
        }
    }
}

/// Ignore SIGPIPE once per process (Unix). The standalone binary does
/// this in `main`; a hosted instance runs inside a host process (the
/// Android app) whose threads write to sockets — a peer disconnect
/// must surface as EPIPE, never kill the host app.
#[cfg(unix)]
fn ignore_sigpipe_once() {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| unsafe {
        libc::signal(libc::SIGPIPE, libc::SIG_IGN);
    });
}

/// Start a hosted server rooted at `root_path_utf8` on `port`
/// (0 selects the product default, 8080). On success returns the
/// handle; on failure returns NULL and, if `out_err` is non-NULL,
/// stores a heap string describing the failure there (free with
/// `aegis_free_string`).
#[no_mangle]
pub extern "C" fn aegis_start(
    root_path_utf8: *const c_char,
    port: u16,
    out_err: *mut *mut c_char,
) -> *mut c_void {
    let result = std::panic::catch_unwind(|| {
        #[cfg(unix)]
        ignore_sigpipe_once();
        if root_path_utf8.is_null() {
            write_err(out_err, "root path is null");
            return std::ptr::null_mut();
        }
        let root = match unsafe { CStr::from_ptr(root_path_utf8) }.to_str() {
            Ok(s) => s.to_string(),
            Err(_) => {
                write_err(out_err, "root path is not valid UTF-8");
                return std::ptr::null_mut();
            }
        };
        if root.is_empty() {
            write_err(out_err, "root path is empty");
            return std::ptr::null_mut();
        }
        let effective_port = if port == 0 { DEFAULT_HTTP_PORT } else { port };
        match HostedServer::start(HostOptions::new(PathBuf::from(root), effective_port)) {
            Ok(server) => Box::into_raw(Box::new(server)) as *mut c_void,
            Err(message) => {
                write_err(out_err, &message);
                std::ptr::null_mut()
            }
        }
    });
    match result {
        Ok(ptr) => ptr,
        Err(_) => {
            write_err(out_err, "internal error while starting the server");
            std::ptr::null_mut()
        }
    }
}

/// Status JSON for a live handle (`HostStatus::to_json`), or NULL for
/// a null/stale handle. Free with `aegis_free_string`.
#[no_mangle]
pub extern "C" fn aegis_status(handle: *mut c_void) -> *mut c_char {
    if handle.is_null() {
        return std::ptr::null_mut();
    }
    let result = std::panic::catch_unwind(|| {
        let server = unsafe { &*(handle as *const HostedServer) };
        to_c_string(server.status().to_json())
    });
    result.unwrap_or(std::ptr::null_mut())
}

/// A fresh pairing payload for the handle's QR code, or NULL when the
/// handle is invalid or no ticket could be minted. Free with
/// `aegis_free_string`.
#[no_mangle]
pub extern "C" fn aegis_pair_payload(handle: *mut c_void) -> *mut c_char {
    if handle.is_null() {
        return std::ptr::null_mut();
    }
    let result = std::panic::catch_unwind(|| {
        let server = unsafe { &*(handle as *const HostedServer) };
        match server.pair_payload() {
            Some(p) => to_c_string(p),
            None => std::ptr::null_mut(),
        }
    });
    result.unwrap_or(std::ptr::null_mut())
}

/// Stop the hosted server and release the handle. Returns 0 on
/// success, -1 for a null handle. The handle must not be used again.
#[no_mangle]
pub extern "C" fn aegis_stop(handle: *mut c_void) -> c_int {
    if handle.is_null() {
        return -1;
    }
    let result = std::panic::catch_unwind(|| {
        let server = unsafe { Box::from_raw(handle as *mut HostedServer) };
        server.stop();
        0 as c_int
    });
    result.unwrap_or(-1)
}

/// Release a string returned by this module. NULL is a no-op.
#[no_mangle]
pub extern "C" fn aegis_free_string(s: *mut c_char) {
    if s.is_null() {
        return;
    }
    let _ = std::panic::catch_unwind(|| unsafe {
        drop(CString::from_raw(s));
    });
}
