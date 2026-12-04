//! AegisLAN server — Rust port of the C++ server (branch `rust-server`).
//! The library half holds every subsystem; `main.rs` is the thin binary
//! shell (banner/card/QR terminal UI + process wiring).

pub mod assets;
pub mod auth;
pub mod config;
pub mod discovery;
pub mod ffi;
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
