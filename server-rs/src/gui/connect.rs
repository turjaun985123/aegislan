//! Connect-tab logic: a small hand-rolled HTTP client (the crate's
//! dependency policy — no HTTP client crate for two calls), UDP
//! discovery probing that reuses the server's own discovery protocol,
//! and the controller that runs both off the UI thread. The parsing,
//! normalisation and error-mapping helpers are pure and unit-tested.

use crate::config::DISCOVERY_PORT;
use crate::http::parse_flat_json_object;
use crate::netutil;
use std::io::{Read, Write};
use std::net::{TcpStream, ToSocketAddrs, UdpSocket};
use std::sync::mpsc;
use std::time::{Duration, Instant};

const MAGIC: &[u8] = b"AEGISLAN_DISCOVER_V1";
const IO_TIMEOUT: Duration = Duration::from_secs(6);

// ---------------------------------------------------------------------------
// Address handling

/// A normalised server address the client can dial.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ServerAddr {
    pub host: String,
    pub port: u16,
}

impl ServerAddr {
    /// The base URL, as shown to the user and opened in the browser.
    pub fn base_url(&self) -> String {
        format!("http://{}:{}", self.host, self.port)
    }
}

/// Accept what a user actually types: "192.168.0.101",
/// "192.168.0.101:9000", "http://192.168.0.101:8080/", a hostname…
/// and produce a dialable address (default port 8080).
pub fn normalize_address(input: &str) -> Result<ServerAddr, String> {
    let mut s = input.trim();
    if s.is_empty() {
        return Err("Enter the server's address first.".to_string());
    }
    if let Some(rest) = s.strip_prefix("https://") {
        let _ = rest;
        return Err(
            "That is an HTTPS address — AegisLAN servers use http:// on your local network."
                .to_string(),
        );
    }
    if let Some(rest) = s.strip_prefix("http://") {
        s = rest;
    }
    let s = s.trim_end_matches('/');
    if s.is_empty() {
        return Err("Enter the server's address first.".to_string());
    }
    // Split host / port on the LAST colon, only when the tail is a
    // plausible port (keeps bare IPv6-ish input from mangling, and a
    // trailing colon from producing port 0).
    let (host, port) = match s.rsplit_once(':') {
        Some((h, p)) if !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit()) => {
            let v: u32 = p.parse().map_err(|_| "That port is not a number.".to_string())?;
            if v == 0 || v > 65535 {
                return Err("The port must be between 1 and 65535.".to_string());
            }
            (h, v as u16)
        }
        _ => (s, crate::config::DEFAULT_HTTP_PORT),
    };
    let host = host.trim();
    if host.is_empty() || host.contains(char::is_whitespace) || host.contains('/') {
        return Err("That address does not look right — try something like 192.168.0.101:8080.".to_string());
    }
    Ok(ServerAddr {
        host: host.to_string(),
        port,
    })
}

// ---------------------------------------------------------------------------
// Minimal HTTP client (one request per connection, Connection: close)

#[derive(Debug)]
pub struct HttpReply {
    pub status: u16,
    pub body: String,
}

pub fn http_request(
    addr: &ServerAddr,
    method: &str,
    path: &str,
    json_body: Option<&str>,
) -> Result<HttpReply, String> {
    let sock_addr = (addr.host.as_str(), addr.port)
        .to_socket_addrs()
        .map_err(|_| format!("Could not resolve {}.", addr.host))?
        .next()
        .ok_or_else(|| format!("Could not resolve {}.", addr.host))?;
    let mut stream = TcpStream::connect_timeout(&sock_addr, IO_TIMEOUT)
        .map_err(|_| format!("Could not reach {} — is the server running?", addr.base_url()))?;
    let _ = stream.set_read_timeout(Some(IO_TIMEOUT));
    let _ = stream.set_write_timeout(Some(IO_TIMEOUT));
    let body = json_body.unwrap_or("");
    // `X-AegisLAN: 1` is the API-client contract marker the server's
    // CSRF gate requires on every state-changing request — the web
    // UI (app.js) and the Android app (ApiClient) both send it; a
    // POST without it is refused 403 CSRF_BLOCKED before the PIN is
    // even looked at (the v2.5.2 Connect-tab field bug). It is sent
    // on every request here, reads included, exactly as the web UI's
    // fetch wrapper does.
    let request = format!(
        "{method} {path} HTTP/1.1\r\nHost: {}:{}\r\nX-AegisLAN: 1\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        addr.host,
        addr.port,
        body.len(),
    );
    stream
        .write_all(request.as_bytes())
        .map_err(|_| "The connection dropped while sending.".to_string())?;
    let mut raw = Vec::new();
    stream
        .read_to_end(&mut raw)
        .map_err(|_| "The connection dropped while reading.".to_string())?;
    parse_http_reply(&raw)
}

/// Split a raw HTTP/1.x reply into status + body (Content-Length and
/// close-delimited bodies both work, since we read to EOF).
pub fn parse_http_reply(raw: &[u8]) -> Result<HttpReply, String> {
    let text = String::from_utf8_lossy(raw);
    let status: u16 = text
        .split_whitespace()
        .nth(1)
        .and_then(|s| s.parse().ok())
        .ok_or_else(|| "The server sent a reply that was not HTTP.".to_string())?;
    let body = match text.find("\r\n\r\n") {
        Some(i) => text[i + 4..].to_string(),
        None => match text.find("\n\n") {
            Some(i) => text[i + 2..].to_string(),
            None => String::new(),
        },
    };
    Ok(HttpReply { status, body })
}

// ---------------------------------------------------------------------------
// Sign-in

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SignInOutcome {
    SignedIn { label: String, url: String },
    Connected { label: String, url: String },
    Failed(String),
}

/// Map an /api/auth failure status (+ server error code) to the
/// wording the user sees. Mirrors the server's own messages.
pub fn auth_failure_message(status: u16, code: &str) -> String {
    match (status, code) {
        (403, "CSRF_BLOCKED") => {
            "The server rejected the request at its CSRF gate — this client is missing the X-AegisLAN request marker.".to_string()
        }
        (401, _) => "That PIN is not correct.".to_string(),
        (429, _) => "Too many attempts — wait a little, then try again.".to_string(),
        (400, "PIN_REQUIRED") => "This server needs a PIN — enter it and try again.".to_string(),
        (503, _) => "The server cannot sign anyone in right now — try again shortly.".to_string(),
        _ => format!("The server refused the sign-in (HTTP {status})."),
    }
}

/// One full connect attempt: reach the server, read its /api/info,
/// and sign in with the PIN when one is needed or supplied. Runs on
/// a worker thread (blocking I/O).
pub fn sign_in(addr: &ServerAddr, pin: &str) -> SignInOutcome {
    let url = addr.base_url();
    let info = match http_request(addr, "GET", "/api/info", None) {
        Ok(r) if r.status == 200 => r,
        Ok(r) => {
            return SignInOutcome::Failed(format!(
                "The server answered /api/info with HTTP {} — is that really an AegisLAN server?",
                r.status
            ))
        }
        Err(e) => return SignInOutcome::Failed(e),
    };
    let fields = parse_flat_json_object(info.body.as_bytes()).unwrap_or_default();
    let hostname = fields
        .get("hostname")
        .cloned()
        .unwrap_or_else(|| addr.host.clone());
    let root = fields
        .get("root_name")
        .cloned()
        .unwrap_or_else(|| "vault".to_string());
    let label = format!("{hostname} — {root}");
    let needs_pin = fields.get("write_requires_auth").map(|v| v == "true").unwrap_or(false)
        || fields.get("read_requires_auth").map(|v| v == "true").unwrap_or(false);
    let pin = pin.trim();
    if pin.is_empty() {
        if needs_pin {
            return SignInOutcome::Failed(
                "This server needs a PIN — enter it and try again.".to_string(),
            );
        }
        return SignInOutcome::Connected { label, url };
    }
    let body = format!("{{\"pin\":{}}}", crate::util::json_str(pin));
    match http_request(addr, "POST", "/api/auth", Some(&body)) {
        Ok(r) if r.status == 200 => SignInOutcome::SignedIn { label, url },
        Ok(r) => {
            let code = parse_flat_json_object(r.body.as_bytes())
                .ok()
                .and_then(|m| m.get("code").cloned())
                .unwrap_or_default();
            SignInOutcome::Failed(auth_failure_message(r.status, &code))
        }
        Err(e) => SignInOutcome::Failed(e),
    }
}

// ---------------------------------------------------------------------------
// Discovery client (the server's own UDP protocol, spoken as a client)

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DiscoveredServer {
    pub hostname: String,
    pub root_name: String,
    pub url: String,
    pub port: u16,
    pub requires_pin: bool,
    pub sid: String,
}

/// Parse one discovery reply datagram. `None` for anything that is
/// not an AegisLAN announcement.
pub fn parse_discovery_response(data: &[u8]) -> Option<DiscoveredServer> {
    let map = parse_flat_json_object(data).ok()?;
    if map.get("service").map(|s| s.as_str()) != Some("aegislan") {
        return None;
    }
    let url = map.get("url")?.clone();
    let port: u16 = map.get("port")?.parse().ok()?;
    Some(DiscoveredServer {
        hostname: map.get("hostname").cloned().unwrap_or_default(),
        root_name: map.get("root").cloned().unwrap_or_default(),
        url,
        port,
        requires_pin: map.get("requires_pin").map(|v| v == "true").unwrap_or(false),
        sid: map.get("sid").cloned().unwrap_or_default(),
    })
}

/// Merge a freshly heard announcement into the list: the same
/// server (by sid, else by URL) is replaced, never duplicated —
/// one physical server often answers on several interfaces.
pub fn merge_discovered(list: &mut Vec<DiscoveredServer>, found: DiscoveredServer) {
    let key = |s: &DiscoveredServer| {
        if s.sid.is_empty() {
            s.url.clone()
        } else {
            s.sid.clone()
        }
    };
    let k = key(&found);
    if let Some(slot) = list.iter_mut().find(|s| key(s) == k) {
        *slot = found;
    } else {
        list.push(found);
    }
}

/// Broadcast the discovery magic and collect replies for `window`.
/// Blocking — run it on a worker thread.
pub fn probe_discovery(window: Duration) -> Vec<DiscoveredServer> {
    let mut found: Vec<DiscoveredServer> = Vec::new();
    let socket = match UdpSocket::bind("0.0.0.0:0") {
        Ok(s) => s,
        Err(_) => return found,
    };
    let _ = socket.set_broadcast(true);
    let _ = socket.set_read_timeout(Some(Duration::from_millis(200)));
    let targets: Vec<String> = {
        let mut t = vec![format!("255.255.255.255:{DISCOVERY_PORT}")];
        for iface in netutil::discover_lan_interfaces() {
            if !iface.broadcast.is_empty() {
                let a = format!("{}:{DISCOVERY_PORT}", iface.broadcast);
                if !t.contains(&a) {
                    t.push(a);
                }
            }
        }
        t
    };
    for t in &targets {
        let _ = socket.send_to(MAGIC, t);
    }
    let deadline = Instant::now() + window;
    let mut buf = [0u8; 1024];
    while Instant::now() < deadline {
        match socket.recv_from(&mut buf) {
            Ok((n, _)) => {
                if let Some(server) = parse_discovery_response(&buf[..n]) {
                    merge_discovered(&mut found, server);
                }
            }
            Err(_) => continue,
        }
    }
    found
}

// ---------------------------------------------------------------------------
// Open in the system browser (hand-rolled per-OS opener)

pub fn open_browser(url: &str) -> Result<(), String> {
    use std::process::Command;
    #[cfg(target_os = "linux")]
    let mut cmd = {
        let mut c = Command::new("xdg-open");
        c.arg(url);
        c
    };
    #[cfg(target_os = "macos")]
    let mut cmd = {
        let mut c = Command::new("open");
        c.arg(url);
        c
    };
    #[cfg(windows)]
    let mut cmd = {
        let mut c = Command::new("cmd");
        c.args(["/C", "start", "", url]);
        c
    };
    #[cfg(not(any(target_os = "linux", target_os = "macos", target_os = "windows")))]
    let mut cmd = {
        let mut c = Command::new("true");
        c.arg(url);
        c
    };
    cmd.spawn()
        .map(|_| ())
        .map_err(|e| format!("Could not open the browser: {e}"))
}

// ---------------------------------------------------------------------------
// Controller (UI-side state; network work on worker threads)

#[derive(Clone, PartialEq, Eq, Debug)]
pub enum ConnectPhase {
    Idle,
    Working,
    Done(SignInOutcome),
}

pub struct ConnectController {
    pub address: String,
    pub pin: String,
    pub phase: ConnectPhase,
    signin_rx: Option<mpsc::Receiver<SignInOutcome>>,
    pub discovered: Vec<DiscoveredServer>,
    pub searching: bool,
    discovery_rx: Option<mpsc::Receiver<Vec<DiscoveredServer>>>,
}

impl Default for ConnectController {
    fn default() -> Self {
        ConnectController {
            address: String::new(),
            pin: String::new(),
            phase: ConnectPhase::Idle,
            signin_rx: None,
            discovered: Vec::new(),
            searching: false,
            discovery_rx: None,
        }
    }
}

impl ConnectController {
    pub fn begin_sign_in(&mut self) {
        let addr = match normalize_address(&self.address) {
            Ok(a) => a,
            Err(e) => {
                self.phase = ConnectPhase::Done(SignInOutcome::Failed(e));
                return;
            }
        };
        let pin = self.pin.clone();
        let (tx, rx) = mpsc::channel();
        self.signin_rx = Some(rx);
        self.phase = ConnectPhase::Working;
        std::thread::spawn(move || {
            let _ = tx.send(sign_in(&addr, &pin));
        });
    }

    pub fn begin_search(&mut self) {
        if self.searching {
            return;
        }
        self.searching = true;
        let (tx, rx) = mpsc::channel();
        self.discovery_rx = Some(rx);
        std::thread::spawn(move || {
            let _ = tx.send(probe_discovery(Duration::from_millis(1200)));
        });
    }

    /// Drain finished worker results. Called every frame.
    pub fn poll(&mut self) {
        if let Some(rx) = &self.signin_rx {
            if let Ok(outcome) = rx.try_recv() {
                self.phase = ConnectPhase::Done(outcome);
                self.signin_rx = None;
            }
        }
        if let Some(rx) = &self.discovery_rx {
            if let Ok(list) = rx.try_recv() {
                self.discovered = list;
                self.searching = false;
                self.discovery_rx = None;
            }
        }
    }

    /// Use a discovered server: fill the address field with its URL.
    pub fn use_discovered(&mut self, index: usize) {
        if let Some(server) = self.discovered.get(index) {
            self.address = server.url.clone();
            self.phase = ConnectPhase::Idle;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn address_normalisation() {
        assert_eq!(
            normalize_address("192.168.0.101").unwrap(),
            ServerAddr { host: "192.168.0.101".to_string(), port: 8080 }
        );
        assert_eq!(
            normalize_address("http://192.168.0.101:9000/").unwrap(),
            ServerAddr { host: "192.168.0.101".to_string(), port: 9000 }
        );
        assert_eq!(
            normalize_address("  my-pc.local ").unwrap(),
            ServerAddr { host: "my-pc.local".to_string(), port: 8080 }
        );
        assert!(normalize_address("").is_err());
        assert!(normalize_address("https://192.168.0.101").is_err());
        assert!(normalize_address("192.168.0.101:0").is_err());
        assert!(normalize_address("192.168.0.101:70000").is_err());
        assert!(normalize_address("has space:8080").is_err());
    }

    #[test]
    fn reply_parsing() {
        let raw = b"HTTP/1.1 200 OK\r\nContent-Length: 5\r\n\r\nhello";
        let r = parse_http_reply(raw).unwrap();
        assert_eq!(r.status, 200);
        assert_eq!(r.body, "hello");
        assert!(parse_http_reply(b"garbage").is_err());
    }

    #[test]
    fn auth_failure_wording() {
        assert_eq!(auth_failure_message(401, "BAD_PIN"), "That PIN is not correct.");
        assert!(auth_failure_message(429, "RATE_LIMITED").contains("Too many attempts"));
        assert!(auth_failure_message(400, "PIN_REQUIRED").contains("needs a PIN"));
        assert!(auth_failure_message(500, "").contains("HTTP 500"));
        // The v2.5.2 field bug's shape: a 403 from the CSRF gate gets
        // its own wording, never the generic refusal.
        assert!(auth_failure_message(403, "CSRF_BLOCKED").contains("CSRF gate"));
        assert!(auth_failure_message(403, "OTHER").contains("HTTP 403"));
    }

    #[test]
    fn discovery_reply_parsing() {
        let payload = br#"{"service":"aegislan","version":"2.5.0","hostname":"turjaun","root":"Vault","sid":"abc123","port":8080,"mode":"balanced","requires_pin":true,"url":"http://192.168.0.101:8080"}"#;
        let s = parse_discovery_response(payload).unwrap();
        assert_eq!(s.hostname, "turjaun");
        assert_eq!(s.root_name, "Vault");
        assert_eq!(s.port, 8080);
        assert!(s.requires_pin);
        assert_eq!(s.url, "http://192.168.0.101:8080");
        assert!(parse_discovery_response(br#"{"service":"other"}"#).is_none());
        assert!(parse_discovery_response(b"not json").is_none());
    }

    #[test]
    fn discovery_merge_dedupes_by_sid() {
        let mk = |sid: &str, url: &str| DiscoveredServer {
            hostname: "h".to_string(),
            root_name: "r".to_string(),
            url: url.to_string(),
            port: 8080,
            requires_pin: true,
            sid: sid.to_string(),
        };
        let mut list = Vec::new();
        merge_discovered(&mut list, mk("s1", "http://192.168.0.101:8080"));
        merge_discovered(&mut list, mk("s1", "http://10.0.0.5:8080"));
        merge_discovered(&mut list, mk("s2", "http://192.168.0.102:8080"));
        assert_eq!(list.len(), 2);
        assert_eq!(list[0].url, "http://10.0.0.5:8080");
        // Empty sid falls back to URL identity.
        let mut list2 = Vec::new();
        merge_discovered(&mut list2, mk("", "http://192.168.0.101:8080"));
        merge_discovered(&mut list2, mk("", "http://192.168.0.101:8080"));
        assert_eq!(list2.len(), 1);
    }
}
