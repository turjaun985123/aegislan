//! JNI bridge for the Android app's hosting feature — the native side
//! of `com.aegislan.app.hosting.NativeServer` (Kotlin `object`, so the
//! methods are instance methods on the singleton class).
//!
//! The app hosts at most ONE vault at a time, so this layer keeps the
//! single live C-ABI handle in a process-global slot and exposes a
//! string-shaped API the Kotlin side can drive without handle
//! bookkeeping:
//!
//! - `nativeStart(rootPath, port)` → null on success, error text else
//! - `nativeStatus()` → status JSON (`{"state":"stopped"}` when idle)
//! - `nativePairPayload()` → fresh pairing payload or null
//! - `nativeStop()` → stops and releases the instance
//!
//! All real work happens in `ffi.rs` / `host.rs`; nothing here
//! duplicates server logic.

use crate::ffi;
use jni::objects::{JObject, JString};
use jni::sys::{jint, jstring};
use jni::JNIEnv;
use std::ffi::CStr;
use std::os::raw::c_char;
use std::sync::Mutex;

/// The one live hosted-server handle (as a raw pointer value), or 0.
static HOST_HANDLE: Mutex<usize> = Mutex::new(0);

fn slot() -> std::sync::MutexGuard<'static, usize> {
    HOST_HANDLE.lock().unwrap_or_else(|p| p.into_inner())
}

/// Take ownership of a C string returned by `ffi.rs`: copy it into a
/// Rust String and release the original with `aegis_free_string`.
fn take_c_string(ptr: *mut c_char) -> Option<String> {
    if ptr.is_null() {
        return None;
    }
    let s = unsafe { CStr::from_ptr(ptr) }.to_string_lossy().into_owned();
    ffi::aegis_free_string(ptr);
    Some(s)
}

fn jstring_or_null(env: &mut JNIEnv, value: Option<String>) -> jstring {
    match value {
        Some(s) => match env.new_string(s) {
            Ok(js) => js.into_raw(),
            Err(_) => std::ptr::null_mut(),
        },
        None => std::ptr::null_mut(),
    }
}

#[no_mangle]
pub extern "system" fn Java_com_aegislan_app_hosting_NativeServer_nativeStart(
    mut env: JNIEnv,
    _this: JObject,
    root_path: JString,
    port: jint,
) -> jstring {
    let root: String = match env.get_string(&root_path) {
        Ok(s) => s.into(),
        Err(_) => {
            return jstring_or_null(&mut env, Some("root path could not be read".to_string()));
        }
    };
    let mut guard = slot();
    if *guard != 0 {
        return jstring_or_null(&mut env, Some("already hosting".to_string()));
    }
    let root_c = match std::ffi::CString::new(root) {
        Ok(c) => c,
        Err(_) => {
            return jstring_or_null(&mut env, Some("root path is not valid UTF-8".to_string()));
        }
    };
    let mut err: *mut c_char = std::ptr::null_mut();
    let clamped_port: u16 = if port <= 0 {
        0
    } else if port > 65535 {
        return jstring_or_null(&mut env, Some("port out of range".to_string()));
    } else {
        port as u16
    };
    let handle = ffi::aegis_start(root_c.as_ptr(), clamped_port, &mut err);
    if handle.is_null() {
        let message = take_c_string(err).unwrap_or_else(|| "start failed".to_string());
        return jstring_or_null(&mut env, Some(message));
    }
    *guard = handle as usize;
    std::ptr::null_mut()
}

#[no_mangle]
pub extern "system" fn Java_com_aegislan_app_hosting_NativeServer_nativeStatus(
    mut env: JNIEnv,
    _this: JObject,
) -> jstring {
    let handle = *slot();
    if handle == 0 {
        return jstring_or_null(&mut env, Some("{\"state\":\"stopped\"}".to_string()));
    }
    let json = take_c_string(ffi::aegis_status(handle as *mut std::ffi::c_void));
    jstring_or_null(
        &mut env,
        Some(json.unwrap_or_else(|| "{\"state\":\"stopped\"}".to_string())),
    )
}

#[no_mangle]
pub extern "system" fn Java_com_aegislan_app_hosting_NativeServer_nativePairPayload(
    mut env: JNIEnv,
    _this: JObject,
) -> jstring {
    let handle = *slot();
    if handle == 0 {
        return std::ptr::null_mut();
    }
    let payload = take_c_string(ffi::aegis_pair_payload(handle as *mut std::ffi::c_void));
    jstring_or_null(&mut env, payload)
}

#[no_mangle]
pub extern "system" fn Java_com_aegislan_app_hosting_NativeServer_nativeStop(
    _env: JNIEnv,
    _this: JObject,
) {
    let handle = {
        let mut guard = slot();
        let h = *guard;
        *guard = 0;
        h
    };
    if handle != 0 {
        ffi::aegis_stop(handle as *mut std::ffi::c_void);
    }
}
