//! AegisLAN server — Rust port of the C++ server (branch `rust-server`).
//! The library half holds every subsystem; `main.rs` is the thin binary
//! shell (banner/card/QR terminal UI + process wiring).

pub mod assets;
pub mod auth;
pub mod config;
pub mod discovery;
pub mod ffi;
#[cfg(all(feature = "gui", not(target_os = "android")))]
pub mod gui;
pub mod host;
pub mod http;
#[cfg(target_os = "android")]
pub mod jni_api;
pub mod logger;
pub mod netutil;
pub mod plat;
pub mod qr;
pub mod router;
pub mod util;
pub mod vfs;

/// Entry point for `aegislan --gui` / `aegislan gui` (v2.5.0).
/// Returns the process exit code. Builds without the `gui` feature
/// (the Android .so, the Termux/android-server binary) answer with a
/// clear one-line error instead of the CLI parser's "unknown flag",
/// since the flag itself is part of the product now.
pub fn run_gui() -> i32 {
    #[cfg(all(feature = "gui", not(target_os = "android")))]
    return gui::run();
    #[cfg(not(all(feature = "gui", not(target_os = "android"))))]
    {
        eprintln!(
            "error: this build of AegisLAN does not include the desktop GUI (headless server build)"
        );
        1
    }
}
