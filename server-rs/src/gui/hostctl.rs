//! Host-tab controller: owns the one hosted server instance (the
//! SAME `HostedServer` core the Android app drives through JNI —
//! nothing is forked) and the presentation state around it: start /
//! stop, the pairing-QR refresh cadence, and the log pane fed from
//! the server's audit ring. The mapping and formatting helpers are
//! pure functions so they are unit-tested without a display.

use crate::config::{DEFAULT_HTTP_PORT};
use crate::host::{HostOptions, HostStatus, HostedServer};
use crate::logger::{level_name, AuditEntry};
use crate::netutil::LanInterface;
use std::path::PathBuf;
use std::time::{Duration, Instant};

/// Pairing tickets live 300 s; the QR is refreshed every 240 s, the
/// same cadence as the terminal reprint and the Android Host screen.
pub const QR_REFRESH: Duration = Duration::from_secs(240);

/// How many audit lines the log pane keeps.
const LOG_LINES: usize = 120;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum HostPhase {
    Stopped,
    Hosting,
    Failed,
}

/// Presentation phase from the controller's raw state: an error
/// sticks until the next successful start.
pub fn phase_for(has_server: bool, has_error: bool) -> HostPhase {
    if has_error {
        HostPhase::Failed
    } else if has_server {
        HostPhase::Hosting
    } else {
        HostPhase::Stopped
    }
}

/// The status word shown for a phase — wording carries the state
/// (Shelf rule: no coloured status words, no dots).
pub fn phase_word(phase: HostPhase) -> &'static str {
    match phase {
        HostPhase::Stopped => "Not hosting",
        HostPhase::Hosting => "Hosting",
        HostPhase::Failed => "Stopped — something went wrong",
    }
}

/// Group a 6-digit PIN as "123 456" for display (mirrors the
/// terminal card); anything else is shown as-is.
pub fn pretty_pin(pin: &str) -> String {
    if pin.len() == 6 && pin.bytes().all(|b| b.is_ascii_digit()) {
        format!("{} {}", &pin[..3], &pin[3..])
    } else {
        pin.to_string()
    }
}

/// Parse the port field: blank means the default port; anything else
/// must be a plain number in 1..=65535.
pub fn parse_port(text: &str) -> Result<u16, String> {
    let t = text.trim();
    if t.is_empty() {
        return Ok(DEFAULT_HTTP_PORT);
    }
    if !t.bytes().all(|b| b.is_ascii_digit()) {
        return Err("The port must be a number.".to_string());
    }
    match t.parse::<u32>() {
        Ok(v) if (1..=65535).contains(&v) => Ok(v as u16),
        _ => Err("The port must be between 1 and 65535.".to_string()),
    }
}

/// Map a raw start failure to the friendly wording the UI shows.
/// The raw message stays available in the log pane / tooltip path —
/// the controller keeps it in `last_error_raw`.
pub fn friendly_start_error(raw: &str, port: u16) -> String {
    if raw.contains("Unable to bind") {
        format!(
            "Port {port} could not be opened — another program may already be using it. Close that program, or choose a different port."
        )
    } else if raw.contains("CSPRNG") {
        "The system random generator is unavailable, so the server refused to start.".to_string()
    } else {
        raw.to_string()
    }
}

/// The LAN URLs for a hosting session: one per interface, deduped,
/// in interface order. Falls back to the server's primary URL when
/// no interface list is available.
pub fn address_lines(interfaces: &[LanInterface], port: u16, fallback_url: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for iface in interfaces {
        let u = format!("http://{}:{}", iface.ip, port);
        if !out.contains(&u) {
            out.push(u);
        }
    }
    if out.is_empty() && !fallback_url.is_empty() {
        out.push(fallback_url.to_string());
    }
    out
}

/// One audit-ring entry as a log-pane line. HTTP entries read like
/// the terminal's request lines; lifecycle entries read
/// "time [category] detail". Times come from the entry's UTC ISO
/// stamp (the ring stores no local-time string).
pub fn format_audit_entry(e: &AuditEntry) -> String {
    let time = e
        .timestamp_iso
        .split('T')
        .nth(1)
        .map(|t| t.trim_end_matches('Z'))
        .unwrap_or("");
    if !e.method.is_empty() {
        let mut line = format!("{time}  {} {}  {}", e.method, e.path, e.status);
        if !e.detail.is_empty() {
            line.push_str(&format!("  {}", e.detail));
        }
        line
    } else {
        format!(
            "{time}  [{}] [{}] {}",
            level_name(e.level),
            e.category,
            e.detail
        )
    }
}

pub struct HostController {
    pub root_dir: String,
    pub port_text: String,
    server: Option<HostedServer>,
    last_error: Option<String>,
    last_error_raw: Option<String>,
    payload: Option<String>,
    payload_at: Option<Instant>,
    logs: Vec<String>,
    last_log_poll: Option<Instant>,
}

impl Default for HostController {
    fn default() -> Self {
        let cwd = std::env::current_dir()
            .map(|p| p.to_string_lossy().into_owned())
            .unwrap_or_default();
        HostController {
            root_dir: cwd,
            port_text: DEFAULT_HTTP_PORT.to_string(),
            server: None,
            last_error: None,
            last_error_raw: None,
            payload: None,
            payload_at: None,
            logs: Vec::new(),
            last_log_poll: None,
        }
    }
}

impl HostController {
    pub fn phase(&self) -> HostPhase {
        phase_for(self.server.is_some(), self.last_error.is_some())
    }

    pub fn is_hosting(&self) -> bool {
        self.server.as_ref().map(|s| s.is_alive()).unwrap_or(false)
    }

    pub fn status(&self) -> Option<HostStatus> {
        self.server.as_ref().map(|s| s.status())
    }

    /// The current pairing payload (URL fallback included), if any.
    pub fn payload(&self) -> Option<&str> {
        self.payload.as_deref()
    }

    pub fn last_error(&self) -> Option<&str> {
        self.last_error.as_deref()
    }

    pub fn logs(&self) -> &[String] {
        &self.logs
    }

    /// Start hosting the folder in the text field on the field's
    /// port. Validation errors and server errors both land in
    /// `last_error` as friendly text; the raw server error is kept
    /// for the log pane.
    pub fn start(&mut self) {
        self.last_error = None;
        self.last_error_raw = None;
        let root = self.root_dir.trim();
        if root.is_empty() {
            self.last_error = Some("Choose the folder to host first.".to_string());
            return;
        }
        let root_path = PathBuf::from(root);
        if !root_path.is_dir() {
            self.last_error = Some(format!("That folder does not exist: {root}"));
            return;
        }
        let port = match parse_port(&self.port_text) {
            Ok(p) => p,
            Err(e) => {
                self.last_error = Some(e);
                return;
            }
        };
        match HostedServer::start(HostOptions::new(root_path, port)) {
            Ok(server) => {
                let status = server.status();
                self.logs = vec![format!(
                    "Hosting {} on port {} — PIN {}",
                    status.root_path,
                    status.port,
                    pretty_pin(&status.pin)
                )];
                self.payload = server.pair_payload();
                self.payload_at = Some(Instant::now());
                self.last_log_poll = None;
                self.server = Some(server);
            }
            Err(raw) => {
                self.last_error = Some(friendly_start_error(&raw, port));
                self.last_error_raw = Some(raw);
            }
        }
    }

    /// Stop hosting and join the server's threads (clean shutdown,
    /// no orphans — the GUI and the server are one process).
    pub fn stop(&mut self) {
        if let Some(server) = self.server.take() {
            server.stop();
        }
        self.payload = None;
        self.payload_at = None;
        self.logs.push("Hosting stopped.".to_string());
    }

    /// Per-frame housekeeping: notice a server that died on its own,
    /// refresh the QR when its ticket nears expiry, and pull new
    /// audit lines into the log pane (throttled to ~2 Hz).
    pub fn poll(&mut self) {
        let died = matches!(&self.server, Some(s) if !s.is_alive());
        if died {
            self.server = None;
            self.payload = None;
            self.payload_at = None;
            self.last_error =
                Some("The server stopped unexpectedly — see the log for details.".to_string());
            self.logs.push("The server stopped unexpectedly.".to_string());
            return;
        }
        if self.server.is_none() {
            return;
        }
        // QR refresh on the shared 240 s cadence.
        let qr_due = self
            .payload_at
            .map(|t| t.elapsed() >= QR_REFRESH)
            .unwrap_or(true);
        if qr_due {
            if let Some(server) = &self.server {
                if let Some(p) = server.pair_payload() {
                    self.payload = Some(p);
                }
                self.payload_at = Some(Instant::now());
            }
        }
        // Log refresh, throttled.
        let log_due = self
            .last_log_poll
            .map(|t| t.elapsed() >= Duration::from_millis(500))
            .unwrap_or(true);
        if log_due {
            self.last_log_poll = Some(Instant::now());
            if let Some(server) = &self.server {
                let entries = server.recent_audit(LOG_LINES);
                let mut lines: Vec<String> = entries.iter().map(format_audit_entry).collect();
                // Keep the controller's own first line (start banner)
                // ahead of the ring's lines.
                if let Some(first) = self.logs.first().cloned() {
                    if !lines.contains(&first) {
                        lines.insert(0, first);
                    }
                }
                self.logs = lines;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::LogLevel;

    fn iface(ip: &str) -> LanInterface {
        LanInterface {
            if_name: "eth0".to_string(),
            ip: ip.to_string(),
            broadcast: "192.168.0.255".to_string(),
        }
    }

    #[test]
    fn pin_grouping() {
        assert_eq!(pretty_pin("123456"), "123 456");
        assert_eq!(pretty_pin("12345"), "12345");
        assert_eq!(pretty_pin("abcd1234"), "abcd1234");
        assert_eq!(pretty_pin(""), "");
    }

    #[test]
    fn port_parsing() {
        assert_eq!(parse_port(""), Ok(8080));
        assert_eq!(parse_port("  "), Ok(8080));
        assert_eq!(parse_port("9000"), Ok(9000));
        assert_eq!(parse_port(" 8080 "), Ok(8080));
        assert!(parse_port("0").is_err());
        assert!(parse_port("65536").is_err());
        assert!(parse_port("80x0").is_err());
        assert!(parse_port("-1").is_err());
    }

    #[test]
    fn phase_mapping() {
        assert_eq!(phase_for(false, false), HostPhase::Stopped);
        assert_eq!(phase_for(true, false), HostPhase::Hosting);
        assert_eq!(phase_for(false, true), HostPhase::Failed);
        assert_eq!(phase_for(true, true), HostPhase::Failed);
        assert_eq!(phase_word(HostPhase::Hosting), "Hosting");
    }

    #[test]
    fn friendly_errors() {
        let msg = friendly_start_error("Unable to bind 0.0.0.0:8080", 8080);
        assert!(msg.contains("8080"), "{msg}");
        assert!(msg.contains("already be using it"), "{msg}");
        assert_eq!(friendly_start_error("some other failure", 9000), "some other failure");
        assert!(friendly_start_error("CSPRNG unavailable; refusing to start", 8080)
            .contains("random generator"));
    }

    #[test]
    fn address_line_dedupe_and_fallback() {
        let ifs = vec![iface("192.168.0.101"), iface("192.168.0.101"), iface("10.0.0.5")];
        assert_eq!(
            address_lines(&ifs, 8080, "http://127.0.0.1:8080"),
            vec![
                "http://192.168.0.101:8080".to_string(),
                "http://10.0.0.5:8080".to_string()
            ]
        );
        assert_eq!(
            address_lines(&[], 9000, "http://127.0.0.1:9000"),
            vec!["http://127.0.0.1:9000".to_string()]
        );
        assert!(address_lines(&[], 9000, "").is_empty());
    }

    #[test]
    fn audit_line_formats() {
        let mut e = AuditEntry {
            id: 7,
            timestamp_ms: 0,
            timestamp_iso: "2026-12-04T09:15:30.250Z".to_string(),
            level: LogLevel::Info,
            category: "LIFE".to_string(),
            client_ip: String::new(),
            method: String::new(),
            status: 0,
            path: String::new(),
            detail: "listening".to_string(),
            latency_ms: 0.0,
            bytes: 0,
        };
        assert_eq!(
            format_audit_entry(&e),
            "09:15:30.250  [info] [LIFE] listening"
        );
        e.method = "GET".to_string();
        e.path = "/api/list".to_string();
        e.status = 200;
        e.detail = String::new();
        assert_eq!(format_audit_entry(&e), "09:15:30.250  GET /api/list  200");
    }

    #[test]
    fn start_validation_errors_are_friendly() {
        let mut ctl = HostController::default();
        ctl.root_dir = "/definitely/not/a/real/folder".to_string();
        ctl.start();
        assert_eq!(ctl.phase(), HostPhase::Failed);
        assert!(ctl.last_error().unwrap().contains("does not exist"));
        ctl.root_dir = String::new();
        ctl.start();
        assert!(ctl.last_error().unwrap().contains("Choose the folder"));
        // A folder that exists on every platform (the test's third
        // leg needs start() to get PAST the folder check).
        ctl.root_dir = std::env::temp_dir().to_string_lossy().into_owned();
        ctl.port_text = "abc".to_string();
        ctl.start();
        assert!(ctl.last_error().unwrap().contains("port must be a number"));
    }
}
