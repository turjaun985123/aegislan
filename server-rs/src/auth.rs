//! Port of the C++ `auth.cpp/.hpp`: PIN sign-in with per-IP lockout,
//! session tokens (SHA-256-keyed storage), and single-use QR pairing
//! tickets. All randomness is fail-closed CSPRNG — there is no fallback.

use crate::config::SecurityMode;
use crate::util::{base64url_encode, bytes_to_hex, csprng_bytes, ct_equal, sha256_hex};
use std::collections::HashMap;
use std::sync::Mutex;
use std::time::{Duration, Instant, SystemTime};

pub const SESSION_TTL_SEC: u64 = 86400;
const SESSION_TTL: Duration = Duration::from_secs(SESSION_TTL_SEC);
const MAX_SESSIONS: usize = 64;
const TICKET_TTL: Duration = Duration::from_secs(300);
pub const TICKET_TTL_SEC: u64 = 300;
const MAX_LIVE_TICKETS: usize = 4;
const RATE_WINDOW: Duration = Duration::from_secs(60);
const RATE_MAX_FAILURES: u32 = 5;
const RATE_LOCKOUT: Duration = Duration::from_secs(60);
const MAX_TRACKED_IPS: usize = 1024;
const PIN_SPACE: u32 = 1_000_000;
const PIN_LIMIT: u32 = 4_294_000_000;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum AuthError {
    InvalidCredentials,
    RateLimited { retry_after_sec: u64 },
    InternalError,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum PairError {
    InvalidTicket,
    RateLimited { retry_after_sec: u64 },
    InternalError,
}

struct RateState {
    attempts: u32,
    window_start: Instant,
    blocked_until: Option<Instant>,
}

impl RateState {
    fn new(now: Instant) -> Self {
        RateState {
            attempts: 0,
            window_start: now,
            blocked_until: None,
        }
    }
}

struct Session {
    expires_at: SystemTime,
}

struct Ticket {
    expires_at: SystemTime,
    sequence: u64,
}

struct Inner {
    sessions: HashMap<String, Session>,
    tickets: HashMap<String, Ticket>,
    next_ticket_sequence: u64,
    pin_limits: HashMap<String, RateState>,
    ticket_limits: HashMap<String, RateState>,
    entropy_ok: bool,
}

pub struct AuthManager {
    mode: SecurityMode,
    pin: String,
    server_secret: [u8; 32],
    inner: Mutex<Inner>,
    /// Test seam mirroring the C++ `set_csprng_for_test`: when set, all
    /// CSPRNG draws go through this function instead of the OS RNG.
    csprng_override: Mutex<Option<fn(&mut [u8]) -> bool>>,
}

fn draw(csprng_override: &Mutex<Option<fn(&mut [u8]) -> bool>>, out: &mut [u8]) -> bool {
    let f = *csprng_override.lock().unwrap();
    match f {
        Some(f) => f(out),
        None => csprng_bytes(out),
    }
}

/// Random 6-digit PIN with rejection sampling (uniform over 0..1_000_000).
fn generate_pin(csprng_override: &Mutex<Option<fn(&mut [u8]) -> bool>>) -> Option<String> {
    for _ in 0..32 {
        let mut buf = [0u8; 4];
        if !draw(csprng_override, &mut buf) {
            return None;
        }
        let v = u32::from_be_bytes(buf);
        if v < PIN_LIMIT {
            return Some(format!("{:06}", v % PIN_SPACE));
        }
    }
    None
}

fn prune(inner: &mut Inner, now_sys: SystemTime) {
    inner.sessions.retain(|_, s| s.expires_at > now_sys);
    inner.tickets.retain(|_, t| t.expires_at > now_sys);
    if inner.pin_limits.len() > MAX_TRACKED_IPS {
        inner.pin_limits.retain(|_, r| {
            r.blocked_until.map(|b| b > Instant::now()).unwrap_or(false)
                || r.window_start.elapsed() <= RATE_WINDOW
        });
    }
    if inner.ticket_limits.len() > MAX_TRACKED_IPS {
        inner.ticket_limits.retain(|_, r| {
            r.blocked_until.map(|b| b > Instant::now()).unwrap_or(false)
                || r.window_start.elapsed() <= RATE_WINDOW
        });
    }
}

/// Returns Some(retry_after) if the IP is currently blocked.
fn rate_blocked(map: &HashMap<String, RateState>, ip: &str, now: Instant) -> Option<u64> {
    let state = map.get(ip)?;
    let blocked_until = state.blocked_until?;
    if blocked_until > now {
        let secs = blocked_until.duration_since(now).as_secs();
        return Some(secs.max(1));
    }
    None
}

/// Record a failure; returns Some(retry_after) when this failure trips (or
/// the state is already in) the lockout.
fn rate_record_failure(map: &mut HashMap<String, RateState>, ip: &str, now: Instant) -> Option<u64> {
    let state = map
        .entry(ip.to_string())
        .or_insert_with(|| RateState::new(now));
    if now.duration_since(state.window_start) > RATE_WINDOW {
        state.attempts = 0;
        state.window_start = now;
    }
    state.attempts += 1;
    if state.attempts >= RATE_MAX_FAILURES {
        state.blocked_until = Some(now + RATE_LOCKOUT);
        return Some(RATE_LOCKOUT.as_secs());
    }
    None
}

fn rate_reset(map: &mut HashMap<String, RateState>, ip: &str) {
    if let Some(state) = map.get_mut(ip) {
        state.attempts = 0;
        state.blocked_until = None;
    }
}

impl AuthManager {
    pub fn new(mode: SecurityMode, custom_pin: Option<String>) -> AuthManager {
        let csprng_override: Mutex<Option<fn(&mut [u8]) -> bool>> = Mutex::new(None);
        let mut entropy_ok = true;
        let mut server_secret = [0u8; 32];
        if !draw(&csprng_override, &mut server_secret) {
            entropy_ok = false;
        }
        let pin = match custom_pin {
            Some(p) => p,
            None => match generate_pin(&csprng_override) {
                Some(p) => p,
                None => {
                    entropy_ok = false;
                    String::new()
                }
            },
        };
        AuthManager {
            mode,
            pin,
            server_secret,
            inner: Mutex::new(Inner {
                sessions: HashMap::new(),
                tickets: HashMap::new(),
                next_ticket_sequence: 0,
                pin_limits: HashMap::new(),
                ticket_limits: HashMap::new(),
                entropy_ok,
            }),
            csprng_override,
        }
    }

    pub fn set_csprng_for_test(&self, f: Option<fn(&mut [u8]) -> bool>) {
        *self.csprng_override.lock().unwrap() = f;
    }

    pub fn entropy_ok(&self) -> bool {
        self.inner.lock().unwrap().entropy_ok
    }

    pub fn pin(&self) -> &str {
        &self.pin
    }

    pub fn requires_read_auth(&self) -> bool {
        self.mode == SecurityMode::Locked
    }

    pub fn requires_write_auth(&self) -> bool {
        matches!(self.mode, SecurityMode::Balanced | SecurityMode::Locked)
    }

    pub fn write_allowed_by_mode(&self) -> bool {
        self.mode != SecurityMode::ReadOnly
    }

    pub fn session_ttl_sec() -> u64 {
        SESSION_TTL_SEC
    }

    fn issue_session(&self, inner: &mut Inner, now_sys: SystemTime) -> Result<String, ()> {
        let mut raw = [0u8; 32];
        if !draw(&self.csprng_override, &mut raw) {
            inner.entropy_ok = false;
            return Err(());
        }
        let token = bytes_to_hex(&raw);
        let key = sha256_hex(token.as_bytes());
        // Evict earliest-expiring sessions while at capacity.
        while inner.sessions.len() >= MAX_SESSIONS {
            let mut earliest: Option<(String, SystemTime)> = None;
            for (k, s) in inner.sessions.iter() {
                if earliest.as_ref().map(|(_, e)| s.expires_at < *e).unwrap_or(true) {
                    earliest = Some((k.clone(), s.expires_at));
                }
            }
            match earliest {
                Some((k, _)) => {
                    inner.sessions.remove(&k);
                }
                None => break,
            }
        }
        inner.sessions.insert(
            key,
            Session {
                expires_at: now_sys + SESSION_TTL,
            },
        );
        Ok(token)
    }

    pub fn authenticate(&self, client_ip: &str, pin: &str) -> Result<String, AuthError> {
        let now = Instant::now();
        let now_sys = SystemTime::now();
        let mut inner = self.inner.lock().unwrap();
        prune(&mut inner, now_sys);
        if !inner.entropy_ok {
            return Err(AuthError::InternalError);
        }
        if let Some(retry) = rate_blocked(&inner.pin_limits, client_ip, now) {
            return Err(AuthError::RateLimited {
                retry_after_sec: retry,
            });
        }
        if ct_equal(pin.as_bytes(), self.pin.as_bytes()) {
            rate_reset(&mut inner.pin_limits, client_ip);
            match self.issue_session(&mut inner, now_sys) {
                Ok(token) => Ok(token),
                Err(()) => Err(AuthError::InternalError),
            }
        } else if let Some(retry) = rate_record_failure(&mut inner.pin_limits, client_ip, now) {
            Err(AuthError::RateLimited {
                retry_after_sec: retry,
            })
        } else {
            Err(AuthError::InvalidCredentials)
        }
    }

    pub fn validate_token(&self, token: &str) -> bool {
        if token.len() != 64 {
            return false;
        }
        let now_sys = SystemTime::now();
        let mut inner = self.inner.lock().unwrap();
        prune(&mut inner, now_sys);
        let key = sha256_hex(token.as_bytes());
        let mut found = false;
        // Constant-time full scan, no early break (mirrors the C++).
        for (stored_key, session) in inner.sessions.iter() {
            if ct_equal(stored_key.as_bytes(), key.as_bytes()) && session.expires_at > now_sys {
                found = true;
            }
        }
        found
    }

    pub fn revoke_token(&self, token: &str) {
        if token.is_empty() {
            return;
        }
        let key = sha256_hex(token.as_bytes());
        let mut inner = self.inner.lock().unwrap();
        let mut victim: Option<String> = None;
        for stored_key in inner.sessions.keys() {
            if ct_equal(stored_key.as_bytes(), key.as_bytes()) {
                victim = Some(stored_key.clone());
                break;
            }
        }
        if let Some(k) = victim {
            inner.sessions.remove(&k);
        }
    }

    pub fn mint_pairing_ticket(&self) -> Option<String> {
        let now_sys = SystemTime::now();
        let mut inner = self.inner.lock().unwrap();
        prune(&mut inner, now_sys);
        if !inner.entropy_ok {
            return None;
        }
        let mut raw = [0u8; 16];
        if !draw(&self.csprng_override, &mut raw) {
            inner.entropy_ok = false;
            return None;
        }
        let ticket = base64url_encode(&raw);
        let mut key_material = Vec::with_capacity(32 + ticket.len());
        key_material.extend_from_slice(&self.server_secret);
        key_material.extend_from_slice(ticket.as_bytes());
        let key = sha256_hex(&key_material);
        while inner.tickets.len() >= MAX_LIVE_TICKETS {
            let mut oldest: Option<(String, u64)> = None;
            for (k, t) in inner.tickets.iter() {
                if oldest.as_ref().map(|(_, s)| t.sequence < *s).unwrap_or(true) {
                    oldest = Some((k.clone(), t.sequence));
                }
            }
            match oldest {
                Some((k, _)) => {
                    inner.tickets.remove(&k);
                }
                None => break,
            }
        }
        if inner.tickets.contains_key(&key) {
            return None;
        }
        let sequence = inner.next_ticket_sequence;
        inner.next_ticket_sequence += 1;
        inner.tickets.insert(
            key,
            Ticket {
                expires_at: now_sys + TICKET_TTL,
                sequence,
            },
        );
        Some(ticket)
    }

    pub fn redeem_pairing_ticket(&self, client_ip: &str, ticket: &str) -> Result<String, PairError> {
        let now = Instant::now();
        let now_sys = SystemTime::now();
        let mut inner = self.inner.lock().unwrap();
        prune(&mut inner, now_sys);
        if !inner.entropy_ok {
            return Err(PairError::InternalError);
        }
        if let Some(retry) = rate_blocked(&inner.ticket_limits, client_ip, now) {
            return Err(PairError::RateLimited {
                retry_after_sec: retry,
            });
        }
        let mut key_material = Vec::with_capacity(32 + ticket.len());
        key_material.extend_from_slice(&self.server_secret);
        key_material.extend_from_slice(ticket.as_bytes());
        let key = sha256_hex(&key_material);
        // Constant-time full scan for the matching stored key.
        let mut matched: Option<String> = None;
        let mut matched_expired = false;
        for (stored_key, t) in inner.tickets.iter() {
            if ct_equal(stored_key.as_bytes(), key.as_bytes()) {
                matched = Some(stored_key.clone());
                matched_expired = t.expires_at <= now_sys;
            }
        }
        let matched_key = match matched {
            None => {
                if let Some(retry) =
                    rate_record_failure(&mut inner.ticket_limits, client_ip, now)
                {
                    return Err(PairError::RateLimited {
                        retry_after_sec: retry,
                    });
                }
                return Err(PairError::InvalidTicket);
            }
            Some(k) => k,
        };
        // Single-use: consume BEFORE issuing a session, on every path.
        inner.tickets.remove(&matched_key);
        if matched_expired {
            if let Some(retry) = rate_record_failure(&mut inner.ticket_limits, client_ip, now) {
                return Err(PairError::RateLimited {
                    retry_after_sec: retry,
                });
            }
            return Err(PairError::InvalidTicket);
        }
        rate_reset(&mut inner.ticket_limits, client_ip);
        match self.issue_session(&mut inner, now_sys) {
            Ok(token) => Ok(token),
            Err(()) => Err(PairError::InternalError),
        }
    }
}
