//! Port of the C++ `discovery.cpp`: UDP LAN discovery on port 53539.
//! Answers the exact magic datagram `AEGISLAN_DISCOVER_V1` with a fixed
//! JSON description, rate-limited to 40 replies/second globally.

use crate::config::{security_mode_name, SecurityMode, APP_VERSION};
use crate::logger::Logger;
use crate::config::LogLevel;
use crate::util::json_escape;
use std::net::UdpSocket;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

const MAGIC: &str = "AEGISLAN_DISCOVER_V1";
const MAX_REPLY_PER_SECOND: f64 = 40.0;

pub struct DiscoveryService {
    discovery_port: u16,
    response: String,
    logger: Arc<Logger>,
    running: Arc<AtomicBool>,
    handle: Option<std::thread::JoinHandle<()>>,
    socket: Option<Arc<UdpSocket>>,
}

impl DiscoveryService {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        discovery_port: u16,
        http_port: u16,
        server_ip: &str,
        hostname: &str,
        root_name: &str,
        mode: SecurityMode,
        sid: &str,
        logger: Arc<Logger>,
    ) -> DiscoveryService {
        let requires_pin = matches!(mode, SecurityMode::Balanced | SecurityMode::Locked);
        let response = format!(
            "{{\"service\":\"aegislan\",\"version\":\"{APP_VERSION}\",\"hostname\":\"{}\",\"root\":\"{}\",\"sid\":\"{}\",\"port\":{http_port},\"mode\":\"{}\",\"requires_pin\":{requires_pin},\"url\":\"http://{server_ip}:{http_port}\"}}",
            json_escape(hostname),
            json_escape(root_name),
            json_escape(sid),
            security_mode_name(mode),
        );
        DiscoveryService {
            discovery_port,
            response,
            logger,
            running: Arc::new(AtomicBool::new(false)),
            handle: None,
            socket: None,
        }
    }

    pub fn start(&mut self) -> bool {
        if self.running.load(Ordering::SeqCst) {
            return true;
        }
        let socket = match UdpSocket::bind(("0.0.0.0", self.discovery_port)) {
            Ok(s) => s,
            Err(e) => {
                self.logger.log(
                    LogLevel::Warn,
                    "DISC",
                    &format!("UDP discovery unavailable: {e}"),
                );
                return false;
            }
        };
        let _ = socket.set_broadcast(true);
        let _ = socket.set_read_timeout(Some(Duration::from_millis(500)));
        let socket = Arc::new(socket);
        self.socket = Some(socket.clone());
        self.running.store(true, Ordering::SeqCst);
        self.logger.log(
            LogLevel::Debug,
            "DISC",
            &format!("UDP discovery listening on 0.0.0.0:{}", self.discovery_port),
        );
        let running = self.running.clone();
        let response = self.response.clone();
        self.handle = Some(std::thread::spawn(move || {
            let mut tokens: f64 = MAX_REPLY_PER_SECOND;
            let mut last_refill = Instant::now();
            let mut buf = [0u8; 512];
            while running.load(Ordering::SeqCst) {
                let (n, src) = match socket.recv_from(&mut buf[..511]) {
                    Ok(v) => v,
                    Err(_) => continue,
                };
                if n == 0 {
                    continue;
                }
                let mut text = &buf[..n];
                while let Some((&last, rest)) = text.split_last() {
                    if last == b'\n' || last == b'\r' || last == b' ' {
                        text = rest;
                    } else {
                        break;
                    }
                }
                if text != MAGIC.as_bytes() {
                    continue;
                }
                let now = Instant::now();
                let elapsed = now.duration_since(last_refill).as_secs_f64();
                tokens = (tokens + elapsed * MAX_REPLY_PER_SECOND).min(MAX_REPLY_PER_SECOND);
                last_refill = now;
                if tokens < 1.0 {
                    continue;
                }
                tokens -= 1.0;
                let _ = socket.send_to(response.as_bytes(), src);
            }
        }));
        true
    }

    pub fn stop(&mut self) {
        self.running.store(false, Ordering::SeqCst);
        if let Some(h) = self.handle.take() {
            let _ = h.join();
        }
        self.socket = None;
    }
}

impl Drop for DiscoveryService {
    fn drop(&mut self) {
        self.stop();
    }
}
