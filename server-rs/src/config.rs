//! CLI parsing + server configuration — a faithful port of the C++
//! `config.hpp` (parse_cli_args / parse_size_arg / parse_u16_arg).

use std::path::PathBuf;

pub const APP_NAME: &str = "AegisLAN";
pub const APP_VERSION: &str = "2.7.0";
pub const DEFAULT_HTTP_PORT: u16 = 8080;
pub const DISCOVERY_PORT: u16 = 53539;
pub const DEFAULT_MAX_UPLOAD_BYTES: u64 = 512 * 1024 * 1024; // 512 MiB

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum SecurityMode {
    Balanced, // Browse/download on LAN; write actions require Pairing PIN
    ReadOnly, // Strictly read-only; write endpoints disabled
    Locked,   // All access (browse, download, upload) requires PIN authentication
    OpenRW,   // Browse/download/write allowed without PIN (trusted private LAN only)
}

pub fn security_mode_name(m: SecurityMode) -> &'static str {
    match m {
        SecurityMode::Balanced => "balanced",
        SecurityMode::ReadOnly => "read-only",
        SecurityMode::Locked => "locked",
        SecurityMode::OpenRW => "open-rw",
    }
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub enum LogLevel {
    Trace = 0,
    Debug = 1,
    Info = 2,
    Warn = 3,
    Error = 4,
    Security = 5,
}

#[derive(Clone, Debug)]
pub struct ServerConfig {
    pub bind_host: String,
    pub port: u16,
    pub root_dir: PathBuf,
    pub security_mode: SecurityMode,
    pub custom_pin: Option<String>,
    pub show_hidden: bool,
    pub enable_discovery: bool,
    pub json_logs: bool,
    pub quiet: bool,
    pub no_color: bool,
    pub show_help: bool,
    pub show_version: bool,
    pub no_qr: bool,
    pub no_banner: bool,
    pub no_scan: bool,
    pub log_level: LogLevel,
    pub max_upload_bytes: u64,
    pub worker_threads: usize,
    pub discovery_port: u16,
    pub extra_allowed_hosts: Vec<String>,
}

impl Default for ServerConfig {
    fn default() -> Self {
        ServerConfig {
            bind_host: "0.0.0.0".to_string(),
            port: DEFAULT_HTTP_PORT,
            root_dir: PathBuf::new(),
            security_mode: SecurityMode::Balanced,
            custom_pin: None,
            show_hidden: false,
            enable_discovery: true,
            json_logs: false,
            quiet: false,
            no_color: false,
            show_help: false,
            show_version: false,
            no_qr: false,
            no_banner: false,
            no_scan: false,
            log_level: LogLevel::Info,
            max_upload_bytes: DEFAULT_MAX_UPLOAD_BYTES,
            worker_threads: 8,
            discovery_port: DISCOVERY_PORT,
            extra_allowed_hosts: Vec::new(),
        }
    }
}

pub fn parse_size_arg(text: &str) -> Result<u64, String> {
    if text.is_empty() {
        return Err("Empty size argument".to_string());
    }
    let mut multiplier: u64 = 1;
    let mut num_part = text;
    match text.chars().last().unwrap() {
        'K' | 'k' => {
            multiplier = 1024;
            num_part = &text[..text.len() - 1];
        }
        'M' | 'm' => {
            multiplier = 1024 * 1024;
            num_part = &text[..text.len() - 1];
        }
        'G' | 'g' => {
            multiplier = 1024 * 1024 * 1024;
            num_part = &text[..text.len() - 1];
        }
        _ => {}
    }
    if num_part.is_empty() {
        return Err("Missing numeric prefix in size".to_string());
    }
    let mut value: u64 = 0;
    for ch in num_part.chars() {
        if !ch.is_ascii_digit() {
            return Err("Invalid numeric character in size".to_string());
        }
        let digit = ch as u64 - '0' as u64;
        if value > (u64::MAX - digit) / 10 {
            return Err("Size overflow".to_string());
        }
        value = value * 10 + digit;
    }
    if value > u64::MAX / multiplier {
        return Err("Size multiplier overflow".to_string());
    }
    Ok(value * multiplier)
}

pub fn parse_u16_arg(text: &str) -> Result<u16, String> {
    if text.is_empty() {
        return Err("Empty numeric argument".to_string());
    }
    let mut value: u32 = 0;
    for ch in text.chars() {
        if !ch.is_ascii_digit() {
            return Err("Expected unsigned integer".to_string());
        }
        value = value * 10 + (ch as u32 - '0' as u32);
        if value > 65535 {
            return Err("Port out of range (1..65535)".to_string());
        }
    }
    Ok(value as u16)
}

pub fn to_lower_ascii(s: &str) -> String {
    s.chars()
        .map(|c| if c.is_ascii_uppercase() { c.to_ascii_lowercase() } else { c })
        .collect()
}

pub fn parse_cli_args(args: &[String]) -> Result<ServerConfig, String> {
    let mut cfg = ServerConfig::default();
    cfg.root_dir = std::env::current_dir().map_err(|_| "Unable to determine current working directory".to_string())?;
    if std::env::var_os("NO_COLOR").is_some() {
        cfg.no_color = true;
    }

    let mut i = 1usize;
    while i < args.len() {
        let arg = args[i].as_str();
        let require_value = |i: &mut usize, flag: &str| -> Result<String, String> {
            if *i + 1 >= args.len() {
                return Err(format!("Missing value after flag {flag}"));
            }
            *i += 1;
            Ok(args[*i].clone())
        };
        match arg {
            "-h" | "--help" => {
                cfg.show_help = true;
                return Ok(cfg);
            }
            "-v" | "--version" => {
                cfg.show_version = true;
                return Ok(cfg);
            }
            "-p" | "--port" => {
                let val = require_value(&mut i, arg)?;
                let port = parse_u16_arg(&val)?;
                if port == 0 {
                    return Err("Port must be between 1 and 65535".to_string());
                }
                cfg.port = port;
            }
            "-H" | "--host" => {
                cfg.bind_host = require_value(&mut i, arg)?;
            }
            "--pin" => {
                let val = require_value(&mut i, arg)?;
                if val.len() < 4 || val.len() > 32 {
                    return Err("PIN must be 4..32 characters".to_string());
                }
                cfg.custom_pin = Some(val);
            }
            "--read-only" | "--ro" => cfg.security_mode = SecurityMode::ReadOnly,
            "--lock" => cfg.security_mode = SecurityMode::Locked,
            "--open-rw" => cfg.security_mode = SecurityMode::OpenRW,
            "--show-hidden" => cfg.show_hidden = true,
            "--no-discovery" => cfg.enable_discovery = false,
            "--no-qr" => cfg.no_qr = true,
            "--no-banner" => cfg.no_banner = true,
            "--no-scan" => cfg.no_scan = true,
            "--allow-host" => {
                let val = require_value(&mut i, arg)?;
                if val.is_empty() || val.len() > 255 {
                    return Err("Host allow-list entry must be 1..255 bytes".to_string());
                }
                cfg.extra_allowed_hosts.push(val);
            }
            "--json-logs" => cfg.json_logs = true,
            "--no-color" => cfg.no_color = true,
            "-q" | "--quiet" => cfg.quiet = true,
            "--max-upload" => {
                let val = require_value(&mut i, arg)?;
                cfg.max_upload_bytes = parse_size_arg(&val)?;
            }
            "--threads" => {
                let val = require_value(&mut i, arg)?;
                let t = parse_u16_arg(&val)?;
                if t == 0 || t > 64 {
                    return Err("Threads must be 1..64".to_string());
                }
                cfg.worker_threads = t as usize;
            }
            "--log-level" => {
                let val = require_value(&mut i, arg)?;
                match to_lower_ascii(&val).as_str() {
                    "trace" => cfg.log_level = LogLevel::Trace,
                    "debug" => cfg.log_level = LogLevel::Debug,
                    "info" => cfg.log_level = LogLevel::Info,
                    "warn" => cfg.log_level = LogLevel::Warn,
                    "error" => cfg.log_level = LogLevel::Error,
                    "sec" | "security" => cfg.log_level = LogLevel::Security,
                    _ => return Err("Unknown log level".to_string()),
                }
            }
            _ => {
                if arg.starts_with('-') && !arg.is_empty() {
                    return Err(format!("Unknown flag: {arg}"));
                }
                return Err(
                    "Unexpected positional argument. By security design, start the binary inside the folder you want to host."
                        .to_string(),
                );
            }
        }
        i += 1;
    }
    Ok(cfg)
}

/// Port of `format_bytes` (safe_types.hpp): units B/KiB/MiB/GiB/TiB, divide
/// by 1024 while value >= 1024 and a larger unit exists; bytes print as an
/// integer, other units with 2 decimals if < 10 else 1 decimal.
pub fn format_bytes(bytes: u64) -> String {
    const UNITS: [&str; 5] = ["B", "KiB", "MiB", "GiB", "TiB"];
    let mut value = bytes as f64;
    let mut unit = 0usize;
    while value >= 1024.0 && unit < UNITS.len() - 1 {
        value /= 1024.0;
        unit += 1;
    }
    if unit == 0 {
        format!("{bytes} B")
    } else if value < 10.0 {
        format!("{value:.2} {}", UNITS[unit])
    } else {
        format!("{value:.1} {}", UNITS[unit])
    }
}
