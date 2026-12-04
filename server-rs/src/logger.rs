//! Port of the C++ `logger.cpp/.hpp`: human + JSON log lines on stdout and
//! the in-memory audit ring (last 200 entries) backing /api/logs.

use crate::config::{format_bytes, LogLevel};
use crate::util::{json_escape, sanitize_log_text};
use std::collections::VecDeque;
use std::io::Write;
use std::sync::Mutex;

pub const MAX_AUDIT_ENTRIES: usize = 200;

#[derive(Clone, Debug)]
pub struct AuditEntry {
    pub id: u64,
    pub timestamp_ms: i64,
    pub timestamp_iso: String,
    pub level: LogLevel,
    pub category: String,
    pub client_ip: String,
    pub method: String,
    pub status: u16,
    pub path: String,
    pub detail: String,
    pub latency_ms: f64,
    pub bytes: u64,
}

pub fn level_name(level: LogLevel) -> &'static str {
    match level {
        LogLevel::Trace => "trace",
        LogLevel::Debug => "debug",
        LogLevel::Info => "info",
        LogLevel::Warn => "warn",
        LogLevel::Error => "error",
        LogLevel::Security => "security",
    }
}

fn level_label(level: LogLevel) -> &'static str {
    match level {
        LogLevel::Trace => "TRACE",
        LogLevel::Debug => "DEBUG",
        LogLevel::Info => "INFO ",
        LogLevel::Warn => "WARN ",
        LogLevel::Error => "ERROR",
        LogLevel::Security => "SEC  ",
    }
}

fn level_ansi_color(level: LogLevel) -> &'static str {
    match level {
        LogLevel::Trace => "\x1b[38;5;244m",
        LogLevel::Debug => "\x1b[38;5;110m",
        LogLevel::Info => "\x1b[38;5;45m",
        LogLevel::Warn => "\x1b[38;5;220m",
        LogLevel::Error => "\x1b[1;38;5;203m",
        LogLevel::Security => "\x1b[1;38;5;208m",
    }
}

fn method_ansi_color(method: &str) -> &'static str {
    match method {
        "GET" => "\x1b[38;5;75m",
        "POST" => "\x1b[38;5;114m",
        "DELETE" => "\x1b[38;5;203m",
        "HEAD" => "\x1b[38;5;147m",
        _ => "\x1b[38;5;250m",
    }
}

fn status_ansi_color(status: u16) -> &'static str {
    if status >= 500 {
        "\x1b[1;38;5;203m"
    } else if status >= 400 {
        "\x1b[38;5;214m"
    } else if status >= 300 {
        "\x1b[38;5;141m"
    } else if status >= 200 {
        "\x1b[38;5;84m"
    } else {
        "\x1b[38;5;250m"
    }
}

/// Local HH:MM:SS.mmm and UTC ISO timestamp for an epoch-ms value.
fn timestamps(ms: i64) -> (String, String) {
    let secs = ms.div_euclid(1000);
    let millis = ms.rem_euclid(1000);
    // Local offset via libc localtime_r.
    let local = unsafe {
        let mut tm: libc::tm = std::mem::zeroed();
        let t = secs as libc::time_t;
        libc::localtime_r(&t, &mut tm);
        (tm.tm_hour, tm.tm_min, tm.tm_sec)
    };
    let human = format!(
        "{:02}:{:02}:{:02}.{:03}",
        local.0, local.1, local.2, millis
    );
    let iso = {
        let days = secs.div_euclid(86400);
        let sod = secs.rem_euclid(86400);
        let (hh, mm, ss) = (sod / 3600, (sod % 3600) / 60, sod % 60);
        let z = days + 719468;
        let era = z.div_euclid(146097);
        let doe = z.rem_euclid(146097);
        let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
        let y = yoe + era * 400;
        let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
        let mp = (5 * doy + 2) / 153;
        let d = doy - (153 * mp + 2) / 5 + 1;
        let m = if mp < 10 { mp + 3 } else { mp - 9 };
        let year = if m <= 2 { y + 1 } else { y };
        format!(
            "{:04}-{:02}-{:02}T{:02}:{:02}:{:02}.{:03}Z",
            year, m, d, hh, mm, ss, millis
        )
    };
    (human, iso)
}

fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

struct State {
    next_id: u64,
    ring: VecDeque<AuditEntry>,
}

pub struct Logger {
    min_level: LogLevel,
    json_mode: bool,
    use_color: bool,
    quiet: bool,
    state: Mutex<State>,
}

impl Logger {
    pub fn new(min_level: LogLevel, json_mode: bool, use_color: bool, quiet: bool) -> Logger {
        Logger {
            min_level,
            json_mode,
            use_color,
            quiet,
            state: Mutex::new(State {
                next_id: 1,
                ring: VecDeque::new(),
            }),
        }
    }

    pub fn color_enabled(&self) -> bool {
        self.use_color
    }

    fn push_locked(&self, st: &mut State, entry: AuditEntry) {
        st.ring.push_back(entry);
        while st.ring.len() > MAX_AUDIT_ENTRIES {
            st.ring.pop_front();
        }
    }

    fn emit_json(entry: &AuditEntry) {
        let mut s = String::with_capacity(256);
        s.push_str("{\"id\":");
        s.push_str(&entry.id.to_string());
        s.push_str(",\"ts\":");
        s.push_str(&crate::util::json_str(&entry.timestamp_iso));
        s.push_str(",\"level\":");
        s.push_str(&crate::util::json_str(level_label(entry.level)));
        s.push_str(",\"category\":");
        s.push_str(&crate::util::json_str(&entry.category));
        if !entry.client_ip.is_empty() {
            s.push_str(",\"ip\":");
            s.push_str(&crate::util::json_str(&entry.client_ip));
        }
        if !entry.method.is_empty() {
            s.push_str(",\"method\":");
            s.push_str(&crate::util::json_str(&entry.method));
        }
        if entry.status != 0 {
            s.push_str(",\"status\":");
            s.push_str(&entry.status.to_string());
        }
        if !entry.path.is_empty() {
            s.push_str(",\"path\":");
            s.push_str(&crate::util::json_str(&entry.path));
        }
        if entry.bytes > 0 {
            s.push_str(",\"bytes\":");
            s.push_str(&entry.bytes.to_string());
        }
        if entry.latency_ms > 0.0 {
            s.push_str(&format!(",\"latency_ms\":{:.2}", entry.latency_ms));
        }
        if !entry.detail.is_empty() {
            s.push_str(",\"detail\":");
            s.push_str(&crate::util::json_str(&entry.detail));
        }
        s.push('}');
        let stdout = std::io::stdout();
        let mut lock = stdout.lock();
        let _ = writeln!(lock, "{s}");
        let _ = lock.flush();
    }

    fn print_line(line: &str) {
        let stdout = std::io::stdout();
        let mut lock = stdout.lock();
        let _ = writeln!(lock, "{line}");
        let _ = lock.flush();
    }

    fn ts_prefix(&self, human: &str) -> String {
        if self.use_color {
            format!("\x1b[38;5;242m{human}\x1b[0m ")
        } else {
            format!("{human} ")
        }
    }

    pub fn log(&self, level: LogLevel, category: &str, message: &str) {
        let mut st = self.state.lock().unwrap();
        let ms = now_ms();
        let (human, iso) = timestamps(ms);
        let entry = AuditEntry {
            id: st.next_id,
            timestamp_ms: ms,
            timestamp_iso: iso,
            level,
            category: sanitize_log_text(category, 24),
            client_ip: String::new(),
            method: String::new(),
            status: 0,
            path: String::new(),
            detail: sanitize_log_text(message, 400),
            latency_ms: 0.0,
            bytes: 0,
        };
        st.next_id += 1;
        let printed = (level as i32) >= (self.min_level as i32) && !self.quiet;
        if printed {
            if self.json_mode {
                Self::emit_json(&entry);
            } else if self.use_color {
                let line = format!(
                    "{}{} \x1b[38;5;147m[{:<4}]\x1b[0m {}",
                    self.ts_prefix(&human),
                    format_args!("{}[{}]\x1b[0m", level_ansi_color(level), level_label(level)),
                    entry.category,
                    entry.detail
                );
                Self::print_line(&line);
            } else {
                Self::print_line(&format!(
                    "{}[{}] [{:<4}] {}",
                    self.ts_prefix(&human),
                    level_label(level),
                    entry.category,
                    entry.detail
                ));
            }
        }
        self.push_locked(&mut st, entry);
    }

    #[allow(clippy::too_many_arguments)]
    pub fn log_http(
        &self,
        level: LogLevel,
        client_ip: &str,
        method: &str,
        status: u16,
        path: &str,
        bytes: u64,
        latency_ms: f64,
        detail: &str,
    ) {
        let mut st = self.state.lock().unwrap();
        let ms = now_ms();
        let (human, iso) = timestamps(ms);
        let entry = AuditEntry {
            id: st.next_id,
            timestamp_ms: ms,
            timestamp_iso: iso,
            level,
            category: "HTTP".to_string(),
            client_ip: sanitize_log_text(client_ip, 64),
            method: sanitize_log_text(method, 16),
            status,
            path: sanitize_log_text(path, 220),
            detail: sanitize_log_text(detail, 180),
            latency_ms,
            bytes,
        };
        st.next_id += 1;
        let printed = (level as i32) >= (self.min_level as i32) && !self.quiet;
        if printed {
            if self.json_mode {
                Self::emit_json(&entry);
            } else {
                let latency = if latency_ms < 10.0 {
                    format!("{latency_ms:.2}ms")
                } else {
                    format!("{latency_ms:.1}ms")
                };
                if self.use_color {
                    let mut line = format!(
                        "{}{} \x1b[38;5;245m{:<15}\x1b[0m {} {:>3}  {}  \x1b[38;5;244m({} · {})\x1b[0m",
                        self.ts_prefix(&human),
                        format_args!("{}[{}]\x1b[0m", level_ansi_color(level), level_label(level)),
                        entry.client_ip,
                        format_args!("{}{}\x1b[0m", method_ansi_color(&entry.method), entry.method),
                        format_args!("{}{}\x1b[0m", status_ansi_color(status), status),
                        entry.path,
                        format_bytes(bytes),
                        latency
                    );
                    // method field min-width 6 left-aligned applies to the visible text
                    if !entry.detail.is_empty() {
                        line.push_str(&format!("  \x1b[38;5;214m{}\x1b[0m", entry.detail));
                    }
                    Self::print_line(&line);
                } else {
                    let mut line = format!(
                        "{}[{}] {:<15} {:<6} {:>3}  {}  ({} | {})",
                        self.ts_prefix(&human),
                        level_label(level),
                        entry.client_ip,
                        entry.method,
                        status,
                        entry.path,
                        format_bytes(bytes),
                        latency
                    );
                    if !entry.detail.is_empty() {
                        line.push_str(&format!("  [{}]", entry.detail));
                    }
                    Self::print_line(&line);
                }
            }
        }
        self.push_locked(&mut st, entry);
    }

    pub fn log_security(&self, category: &str, client_ip: &str, path: &str, detail: &str) {
        let mut st = self.state.lock().unwrap();
        let ms = now_ms();
        let (human, iso) = timestamps(ms);
        let entry = AuditEntry {
            id: st.next_id,
            timestamp_ms: ms,
            timestamp_iso: iso,
            level: LogLevel::Security,
            category: sanitize_log_text(category, 24),
            client_ip: sanitize_log_text(client_ip, 64),
            method: String::new(),
            status: 0,
            path: sanitize_log_text(path, 220),
            detail: sanitize_log_text(detail, 260),
            latency_ms: 0.0,
            bytes: 0,
        };
        st.next_id += 1;
        if !self.quiet {
            if self.json_mode {
                Self::emit_json(&entry);
            } else if self.use_color {
                let mut line = format!(
                    "{}\x1b[1;38;5;208m[SEC  ]\x1b[0m \x1b[1;38;5;208m[{:<4}]\x1b[0m \x1b[38;5;245m{:<15}\x1b[0m {}",
                    self.ts_prefix(&human),
                    entry.category,
                    entry.client_ip,
                    entry.detail
                );
                if !entry.path.is_empty() {
                    line.push_str(&format!("  \x1b[38;5;244mpath={}\x1b[0m", entry.path));
                }
                Self::print_line(&line);
            } else {
                let mut line = format!(
                    "{}[SEC  ] [{:<4}] {:<15} {}",
                    self.ts_prefix(&human),
                    entry.category,
                    entry.client_ip,
                    entry.detail
                );
                if !entry.path.is_empty() {
                    line.push_str(&format!(" path={}", entry.path));
                }
                Self::print_line(&line);
            }
        }
        self.push_locked(&mut st, entry);
    }

    pub fn recent_audit(&self, max_items: usize) -> Vec<AuditEntry> {
        let st = self.state.lock().unwrap();
        let n = max_items.min(st.ring.len());
        st.ring.iter().skip(st.ring.len() - n).cloned().collect()
    }
}

// Keep json_escape referenced (used by router for audit JSON via util).
#[allow(dead_code)]
fn _unused(s: &str) -> String {
    json_escape(s)
}
