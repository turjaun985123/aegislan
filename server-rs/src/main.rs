//! AegisLAN server — the Rust server (the main server since v2.3.0;
//! originally a port of the C++ server, now archived under legacy-cpp/).
//! Behaviour mirrors `legacy-cpp/src/main.cpp` at v2.2.3: fail-closed CSPRNG
//! self-test, banner + startup card, background housekeeping (census warm
//! + staging sweep) after listen, terminal pairing-QR reprint every 240 s,
//! graceful shutdown via a signal fd.

use aegislan_rs::auth::AuthManager;
use aegislan_rs::config::{
    format_bytes, parse_cli_args, security_mode_name, LogLevel, SecurityMode, ServerConfig,
    APP_NAME, APP_VERSION,
};
use aegislan_rs::discovery::DiscoveryService;
use aegislan_rs::http::{HttpServer, ServerStats};
use aegislan_rs::logger::Logger;
use aegislan_rs::netutil::LanInterface;
use aegislan_rs::plat::{self, RawFd};
use aegislan_rs::qr::QrCode;
use aegislan_rs::router::Router;
use aegislan_rs::util;
use aegislan_rs::vfs::SafeVfs;
use std::io::Write;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

struct Paint {
    enabled: bool,
}

impl Paint {
    fn wrap(&self, code: &str, text: &str) -> String {
        if !self.enabled {
            return text.to_string();
        }
        format!("{code}{text}\x1b[0m")
    }
    fn cyan(&self, s: &str) -> String {
        self.wrap("\x1b[38;5;51m", s)
    }
    fn teal(&self, s: &str) -> String {
        self.wrap("\x1b[38;5;43m", s)
    }
    fn dim(&self, s: &str) -> String {
        self.wrap("\x1b[38;5;244m", s)
    }
    fn white(&self, s: &str) -> String {
        self.wrap("\x1b[97m", s)
    }
    fn green(&self, s: &str) -> String {
        self.wrap("\x1b[38;5;84m", s)
    }
    fn yellow(&self, s: &str) -> String {
        self.wrap("\x1b[38;5;220m", s)
    }
    fn red(&self, s: &str) -> String {
        self.wrap("\x1b[1;38;5;203m", s)
    }
}

fn utf8_width(text: &str) -> usize {
    text.chars().count()
}

fn truncate_text(text: &str, max_width: usize) -> String {
    if utf8_width(text) <= max_width {
        return text.to_string();
    }
    if max_width <= 3 {
        return ".".repeat(max_width);
    }
    let mut out = String::new();
    let mut width = 0usize;
    for ch in text.chars() {
        if width + 1 > max_width - 3 {
            break;
        }
        out.push(ch);
        width += 1;
    }
    out.push_str("...");
    out
}

fn print_banner(paint: &Paint) {
    const LOGO: [&str; 6] = [
        "   █████╗ ███████╗ ██████╗ ██╗███████╗██╗      █████╗ ███╗   ██╗",
        "  ██╔══██╗██╔════╝██╔════╝ ██║██╔════╝██║     ██╔══██╗████╗  ██║",
        "  ███████║█████╗  ██║  ███╗██║███████╗██║     ███████║██╔██╗ ██║",
        "  ██╔══██║██╔══╝  ██║   ██║██║╚════██║██║     ██╔══██║██║╚██╗██║",
        "  ██║  ██║███████╗╚██████╔╝██║███████║███████╗██║  ██║██║ ╚████║",
        "  ╚═╝  ╚═╝╚══════╝ ╚═════╝ ╚═╝╚══════╝╚══════╝╚═╝  ╚═╝╚═╝  ╚═══╝",
    ];
    const COLORS: [&str; 6] = [
        "\x1b[38;5;45m",
        "\x1b[38;5;51m",
        "\x1b[38;5;87m",
        "\x1b[38;5;111m",
        "\x1b[38;5;141m",
        "\x1b[38;5;135m",
    ];
    println!();
    for (i, line) in LOGO.iter().enumerate() {
        println!("{}", paint.wrap(COLORS[i], line));
    }
    println!(
        "  {}   {}",
        paint.dim("Private file vault for your local network"),
        paint.teal(&format!("v{APP_VERSION}"))
    );
    println!();
}

fn print_help(paint: &Paint) {
    let mut o = String::new();
    o.push_str(&format!(
        "{} {} — a single-binary, PIN-protected LAN file vault\n\n",
        paint.white("AegisLAN"),
        paint.dim(APP_VERSION)
    ));
    o.push_str(&format!("{}\n", paint.cyan("USAGE")));
    o.push_str("  cd /the/folder/you/want/to/share\n");
    o.push_str("  aegislan [options]\n\n");
    o.push_str(&paint.dim(
        "  By design there is no positional path: the binary only ever serves\n  the directory it was started in. Symlinks and dotfiles are blocked.\n\n",
    ));
    let section = |o: &mut String, title: &str| {
        o.push_str(&format!("{}\n", paint.cyan(title)));
    };
    let flag = |o: &mut String, names: &str, desc: &str| {
        o.push_str(&format!("  {}\n      {}\n", paint.teal(names), paint.dim(desc)));
    };
    section(&mut o, "SERVER");
    flag(&mut o, "-p, --port <1..65535>", "HTTP port (default 8080)");
    flag(&mut o, "-H, --host <address>", "Bind address (default 0.0.0.0 — all interfaces)");
    flag(&mut o, "--threads <1..64>", "Worker threads (default 8)");
    flag(&mut o, "--max-upload <size>", "Per-file upload cap, e.g. 256M or 2G (default 512M)");
    flag(&mut o, "--allow-host <host>", "Extra Host header value (repeatable; for reverse proxies)");
    flag(&mut o, "--no-discovery", "Disable UDP LAN discovery on port 53539");
    flag(&mut o, "--no-scan", "Skip the background startup scans (vault summary + staging sweep)");
    flag(&mut o, "--show-hidden", "Allow dotfiles and dot-directories");
    o.push('\n');
    section(&mut o, "SECURITY");
    flag(&mut o, "--pin <4..32 chars>", "Use a fixed pairing PIN instead of a random one");
    flag(&mut o, "--read-only, --ro", "Browsing only; every write endpoint is disabled");
    flag(&mut o, "--lock", "Require the PIN for browsing and downloads too");
    flag(&mut o, "--open-rw", "No PIN at all. Only for a fully trusted private network");
    o.push('\n');
    section(&mut o, "INTERFACE");
    flag(
        &mut o,
        "--gui",
        "Open the desktop GUI (host + connect) instead of running in the terminal; 'aegislan gui' works too (desktop builds only)",
    );
    flag(&mut o, "--no-banner", "Hide the ASCII banner");
    flag(&mut o, "--no-qr", "Hide the terminal QR code");
    flag(&mut o, "--no-color", "Disable ANSI color (also honours NO_COLOR)");
    flag(&mut o, "-q, --quiet", "No banner, card or live logs; print only the URL");
    o.push('\n');
    section(&mut o, "LOGGING");
    flag(&mut o, "--log-level <level>", "trace, debug, info, warn, error or security");
    flag(&mut o, "--json-logs", "Machine-readable JSON log lines");
    section(&mut o, "EXAMPLES");
    o.push_str(&format!(
        "  {}                         {}\n",
        paint.green("aegislan"),
        paint.dim("share this folder on the LAN")
    ));
    o.push_str(&format!(
        "  {}    {}\n",
        paint.green("aegislan --lock --port 9000"),
        paint.dim("everything behind a PIN")
    ));
    o.push_str(&format!(
        "  {}             {}\n",
        paint.green("aegislan --read-only"),
        paint.dim("safe viewing for guests")
    ));
    o.push_str(&format!(
        "  {}                {}\n\n",
        paint.green("aegislan --open-rw"),
        paint.dim("trusted LAN, no pairing")
    ));
    o.push_str(&format!(
        "{}\n\n",
        paint.dim("  Docs: https://github.com/jerinshop7-maker/aegislan")
    ));
    print!("{o}");
}

fn mode_description(mode: SecurityMode) -> &'static str {
    match mode {
        SecurityMode::Balanced => "browse open · writes need PIN",
        SecurityMode::ReadOnly => "browse only · writes disabled",
        SecurityMode::Locked => "browse and writes need PIN",
        SecurityMode::OpenRW => "trusted LAN · writes open",
    }
}

fn pretty_pin(pin: &str) -> String {
    if pin.len() == 6 && pin.bytes().all(|b| b.is_ascii_digit()) {
        format!("{} {}", &pin[..3], &pin[3..])
    } else {
        pin.to_string()
    }
}

struct CardWriter<'a> {
    paint: &'a Paint,
    inner_width: usize,
}

impl<'a> CardWriter<'a> {
    fn top(&self, title: &str) {
        let head = format!("╭─ {title} ");
        let used = utf8_width(&head);
        let fill = (self.inner_width + 2).saturating_sub(used);
        println!("{}", self.paint.dim(&format!("{head}{}╮", "─".repeat(fill))));
    }
    fn line(&self, label: &str, value: &str, color: &str) {
        let mut label_field = label.to_string();
        while label_field.len() < 10 {
            label_field.push(' ');
        }
        let max_value = self.inner_width - 14;
        let fitted = truncate_text(value, max_value);
        let plain = format!("  {label_field}  {fitted}");
        let width = utf8_width(&plain);
        let pad = if width < self.inner_width {
            self.inner_width - width
        } else {
            0
        };
        print!("{}", self.paint.dim("│"));
        print!("  {}  ", self.paint.cyan(&label_field));
        if color.is_empty() {
            print!("{}", self.paint.white(&fitted));
        } else {
            print!("{}", self.paint.wrap(color, &fitted));
        }
        println!("{}{}", " ".repeat(pad), self.paint.dim("│"));
    }
    fn separator(&self) {
        println!(
            "{}",
            self.paint.dim(&format!("├{}┤", "─".repeat(self.inner_width + 2)))
        );
    }
    fn bottom(&self) {
        println!(
            "{}",
            self.paint.dim(&format!("╰{}╯", "─".repeat(self.inner_width + 2)))
        );
    }
}

#[allow(clippy::too_many_arguments)]
fn print_startup_card(
    paint: &Paint,
    cfg: &ServerConfig,
    vfs: &SafeVfs,
    auth: &AuthManager,
    router: &Router,
    interfaces: &[LanInterface],
    discovery: Option<&DiscoveryService>,
    startup_ms: f64,
) {
    let card = CardWriter {
        paint,
        inner_width: 64,
    };
    card.top("AEGISLAN  //  ONLINE");
    card.line("ROOT", vfs.root_path(), "");
    card.line(
        "MODE",
        &format!(
            "{}  ·  {}",
            security_mode_name(cfg.security_mode),
            mode_description(cfg.security_mode)
        ),
        if cfg.security_mode == SecurityMode::OpenRW {
            "\x1b[38;5;220m"
        } else {
            ""
        },
    );
    let mut urls: Vec<String> = Vec::new();
    if cfg.bind_host == "0.0.0.0" || cfg.bind_host == "::" {
        for iface in interfaces {
            let u = format!("http://{}:{}", iface.ip, cfg.port);
            if !urls.contains(&u) {
                urls.push(u);
            }
        }
    }
    if urls.is_empty() {
        urls.push(router.primary_url());
    }
    card.line("ADDRESS", &urls[0], "");
    for extra in &urls[1..] {
        card.line("", extra, "");
    }
    card.line(
        "DISCOVERY",
        &match discovery {
            Some(_) => format!("UDP {} · LAN auto-find", cfg.discovery_port),
            None => "disabled".to_string(),
        },
        "",
    );
    let pin_required = auth.requires_read_auth() || auth.requires_write_auth();
    let pin_display = if pin_required {
        pretty_pin(auth.pin())
    } else {
        "not required".to_string()
    };
    card.line(
        "PAIRING PIN",
        &pin_display,
        if pin_required { "\x1b[1;38;5;87m" } else { "" },
    );
    card.line(
        "UPLOAD LIMIT",
        &format!("{} per file", format_bytes(cfg.max_upload_bytes)),
        "",
    );
    card.line("WORKERS", &format!("{} threads", cfg.worker_threads), "");
    card.separator();
    card.line(
        "READY",
        &format!("listening in {} ms", startup_ms as i64),
        "\x1b[38;5;84m",
    );
    card.bottom();
    if cfg.security_mode == SecurityMode::OpenRW {
        println!(
            "  {}",
            paint.yellow("! Open-RW mode: anyone on this network can modify files.")
        );
    }
    if auth.requires_write_auth() {
        println!(
            "  {}",
            paint.dim("Share the PIN only with people you trust. Writes are rate-limited.")
        );
    }
}

fn stdout_is_tty() -> bool {
    plat::stdout_is_tty()
}

fn real_main() -> i32 {
    // Unix only: writes to a closed socket must fail with EPIPE,
    // never kill the process (Windows has no SIGPIPE at all).
    #[cfg(unix)]
    unsafe {
        libc::signal(libc::SIGPIPE, libc::SIG_IGN)
    };

    let args: Vec<String> = std::env::args().collect();
    // Desktop GUI (v2.5.0): `aegislan --gui` / `aegislan gui`, only
    // as the FIRST argument — every other invocation, including all
    // existing flag combinations, keeps the exact headless behaviour
    // scripts and Termux rely on.
    if args.len() > 1 && (args[1] == "--gui" || args[1] == "gui") {
        return aegislan_rs::run_gui();
    }
    let cfg = match parse_cli_args(&args) {
        Ok(c) => c,
        Err(e) => {
            let color = stdout_is_tty() && std::env::var_os("NO_COLOR").is_none();
            let paint = Paint { enabled: color };
            eprintln!("{} {}", paint.red("error: "), e);
            eprintln!();
            eprintln!("Try {} for usage.", paint.teal("aegislan --help"));
            return 2;
        }
    };
    if cfg.show_help {
        let color = stdout_is_tty() && std::env::var_os("NO_COLOR").is_none();
        print_help(&Paint { enabled: color });
        return 0;
    }
    if cfg.show_version {
        println!("{APP_NAME} {APP_VERSION}");
        return 0;
    }

    let color = stdout_is_tty() && !cfg.no_color;
    let paint = Paint { enabled: color };

    // Block SIGINT/SIGTERM/SIGPIPE in the main thread BEFORE any worker
    // thread is spawned, so termination is delivered only via signalfd.
    // Windows has no POSIX signals: Ctrl+C / console close arrive via
    // the console control handler instead (installed after start()).
    #[cfg(unix)]
    unsafe {
        let mut mask: libc::sigset_t = std::mem::zeroed();
        libc::sigemptyset(&mut mask);
        libc::sigaddset(&mut mask, libc::SIGINT);
        libc::sigaddset(&mut mask, libc::SIGTERM);
        libc::sigaddset(&mut mask, libc::SIGPIPE);
        if libc::pthread_sigmask(libc::SIG_BLOCK, &mask, std::ptr::null_mut()) != 0 {
            eprintln!("{} {}", paint.red("error: "), "unable to block termination signals");
            return 1;
        }
    }

    // Fail-closed CSPRNG startup self-test.
    {
        let mut probe = [0u8; 32];
        if !util::csprng_bytes(&mut probe) {
            eprintln!(
                "{} {}",
                paint.red("error: "),
                "CSPRNG unavailable; refusing to start"
            );
            return 1;
        }
    }

    if !cfg.quiet && !cfg.json_logs && !cfg.no_banner {
        print_banner(&paint);
    }

    let vfs = match SafeVfs::create(&cfg.root_dir, cfg.show_hidden) {
        Ok(v) => Arc::new(v),
        Err(e) => {
            eprintln!("{} {}", paint.red("error: "), e.message);
            return 1;
        }
    };
    let logger = Arc::new(Logger::new(cfg.log_level, cfg.json_logs, color, cfg.quiet));
    let auth = Arc::new(AuthManager::new(cfg.security_mode, cfg.custom_pin.clone()));
    if !auth.entropy_ok() {
        eprintln!(
            "{} {}",
            paint.red("error: "),
            "CSPRNG unavailable; refusing to start"
        );
        return 1;
    }
    let hostname = aegislan_rs::netutil::local_hostname();
    let interfaces = aegislan_rs::netutil::discover_lan_interfaces();
    let stats = Arc::new(ServerStats::new());
    let router = Arc::new(Router::new(
        cfg.clone(),
        vfs.clone(),
        auth.clone(),
        logger.clone(),
        stats.clone(),
        interfaces.clone(),
        hostname.clone(),
    ));
    if !router.identity_ok() {
        eprintln!(
            "{} {}",
            paint.red("error: "),
            "CSPRNG unavailable; refusing to start"
        );
        return 1;
    }

    let mut server = HttpServer::new(cfg.clone(), router.clone(), logger.clone(), stats.clone());
    let startup_started = std::time::Instant::now();
    if let Err(e) = server.start() {
        eprintln!("{} {}", paint.red("error: "), e.message);
        return 1;
    }
    let startup_ms = startup_started.elapsed().as_secs_f64() * 1000.0;

    // Startup housekeeping on a background thread (v2.2.2): the listener is
    // already up; the census warm + staging sweep walk the vault here.
    let housekeeping = if !cfg.no_scan {
        let vfs2 = vfs.clone();
        let router2 = router.clone();
        let logger2 = logger.clone();
        Some(std::thread::spawn(move || {
            router2.warm_summary();
            let swept = vfs2.sweep_staging();
            if swept > 0 {
                logger2.log(
                    LogLevel::Info,
                    "LIFE",
                    &format!("swept {swept} orphaned staging file(s) left by a previous run"),
                );
            }
        }))
    } else {
        None
    };

    let primary_ip = aegislan_rs::netutil::primary_lan_interface(&interfaces)
        .map(|i| i.ip)
        .unwrap_or_else(|| "127.0.0.1".to_string());

    let mut discovery = if cfg.enable_discovery {
        let mut d = DiscoveryService::new(
            cfg.discovery_port,
            cfg.port,
            &primary_ip,
            &hostname,
            vfs.root_name(),
            cfg.security_mode,
            &router.sid(),
            logger.clone(),
        );
        if d.start() {
            Some(d)
        } else {
            None
        }
    } else {
        None
    };

    let qr_stop = Arc::new(AtomicBool::new(false));
    let mut qr_thread: Option<std::thread::JoinHandle<()>> = None;

    if !cfg.quiet && !cfg.json_logs {
        print_startup_card(
            &paint,
            &cfg,
            &vfs,
            &auth,
            &router,
            &interfaces,
            discovery.as_ref(),
            startup_ms,
        );
        let pin_required = auth.requires_read_auth() || auth.requires_write_auth();
        if pin_required {
            println!();
            println!(
                "  {}  {}",
                paint.dim("Pairing PIN"),
                paint.white(&pretty_pin(auth.pin()))
            );
        }
        if !cfg.no_qr && color {
            let pair_payload = router.build_pair_payload();
            let auto_pair = pair_payload
                .as_deref()
                .map(|p| p.starts_with("aegislan://pair?"))
                .unwrap_or(false);
            let qr_text = match &pair_payload {
                Some(p) => p.clone(),
                None => router.primary_url(),
            };
            if let Some(qr) = QrCode::encode_text(&qr_text) {
                println!();
                println!("  {}", paint.dim("SCAN TO CONNECT"));
                if auto_pair {
                    println!(
                        "  {}",
                        paint.dim("Scan to pair automatically (code valid 5 minutes, single use; a fresh code is printed every 4 minutes) — or type the PIN")
                    );
                }
                print!("{}", qr.to_terminal_utf8(true, 2));
                let _ = std::io::stdout().flush();
                if auto_pair {
                    let router3 = router.clone();
                    let stop = qr_stop.clone();
                    qr_thread = Some(std::thread::spawn(move || {
                        let wait_cycle = |stop: &AtomicBool| {
                            for _ in 0..240 {
                                if stop.load(Ordering::Relaxed) {
                                    return;
                                }
                                std::thread::sleep(std::time::Duration::from_secs(1));
                            }
                        };
                        wait_cycle(&stop);
                        while !stop.load(Ordering::Relaxed) {
                            if let Some(payload) = router3.build_pair_payload() {
                                if payload.starts_with("aegislan://pair?") {
                                    if let Some(fresh) = QrCode::encode_text(&payload) {
                                        let block = format!(
                                            "\n  SCAN TO CONNECT — fresh code (the one above has expired)\n{}\n",
                                            fresh.to_terminal_utf8(true, 2)
                                        );
                                        let stdout = std::io::stdout();
                                        let mut lock = stdout.lock();
                                        let _ = write!(lock, "{block}");
                                        let _ = lock.flush();
                                    }
                                }
                            }
                            wait_cycle(&stop);
                        }
                    }));
                }
            }
        } else if !cfg.no_qr && !color {
            println!(
                "  {}",
                paint.dim("QR hidden in no-color mode; open the address above.")
            );
        }
        println!();
        println!(
            "  {} {} {}",
            paint.green("●"),
            paint.white("Ready"),
            paint.dim("  ·  press Ctrl+C to stop")
        );
        println!();
    } else if cfg.quiet {
        println!("{}", router.primary_url());
        let _ = std::io::stdout().flush();
    } else {
        logger.log(
            LogLevel::Info,
            "LIFE",
            &format!(
                "listening on {} mode={}",
                router.primary_url(),
                security_mode_name(cfg.security_mode)
            ),
        );
    }

    // Signal fd from the mask installed above (Unix). On Windows there
    // is no signal fd: the console control handler signals the
    // server's wake channel directly, which is the same stop path
    // stop() uses.
    let signal_fd = make_signal_fd();
    #[cfg(unix)]
    if signal_fd == plat::INVALID_FD {
        eprintln!("{} {}", paint.red("error: "), "unable to create signalfd");
        return 1;
    }
    #[cfg(windows)]
    plat::install_console_wake(server.wake_signal());

    server.run(signal_fd);
    #[cfg(unix)]
    unsafe {
        libc::close(signal_fd)
    };
    if let Some(d) = discovery.as_mut() {
        d.stop();
    }
    qr_stop.store(true, Ordering::Relaxed);
    if let Some(t) = qr_thread {
        let _ = t.join();
    }
    if let Some(t) = housekeeping {
        let _ = t.join();
    }

    let uptime = stats.uptime_sec();
    if !cfg.quiet && !cfg.json_logs {
        println!();
        println!(
            "  {}  ·  {}  ·  {}  ·  {} served  ·  {} uploads  ·  {} errors",
            paint.dim("stopped"),
            paint.white(&format!("{uptime}s")),
            paint.white(&format!(
                "{} requests",
                stats.requests.load(Ordering::Relaxed)
            )),
            paint.white(&format_bytes(stats.bytes_out.load(Ordering::Relaxed))),
            paint.white(&format!(
                "{}",
                stats.uploads.load(Ordering::Relaxed)
            )),
            paint.white(&format!(
                "{}",
                stats.errors.load(Ordering::Relaxed)
            ))
        );
        println!();
    } else if cfg.json_logs {
        logger.log(
            LogLevel::Info,
            "LIFE",
            &format!("stopped after {uptime}s"),
        );
    }
    0
}

/// A pollable fd that becomes readable when SIGINT/SIGTERM arrives:
/// signalfd on Linux/Android. macOS has no signalfd, so a sigwait
/// thread feeds a self-pipe — the accept loop only ever checks the fd
/// for readability, so the two are interchangeable there. (SIGPIPE is
/// in the signalfd mask on Linux; on macOS it stays blocked and is
/// simply never delivered, which is all the server needs.)
#[cfg(any(target_os = "linux", target_os = "android"))]
fn make_signal_fd() -> RawFd {
    unsafe {
        let mut mask: libc::sigset_t = std::mem::zeroed();
        libc::sigemptyset(&mut mask);
        libc::sigaddset(&mut mask, libc::SIGINT);
        libc::sigaddset(&mut mask, libc::SIGTERM);
        libc::sigaddset(&mut mask, libc::SIGPIPE);
        libc::signalfd(-1, &mask, libc::SFD_CLOEXEC)
    }
}
#[cfg(windows)]
fn make_signal_fd() -> RawFd {
    // No signal fd on Windows — see the console-handler wiring in
    // real_main; run() treats INVALID_FD as "no signal slot".
    plat::INVALID_FD
}
#[cfg(all(unix, not(any(target_os = "linux", target_os = "android"))))]
fn make_signal_fd() -> RawFd {
    let mut fds = [0i32; 2];
    if unsafe { libc::pipe(fds.as_mut_ptr()) } != 0 {
        return -1;
    }
    for &fd in fds.iter() {
        unsafe { libc::fcntl(fd, libc::F_SETFD, libc::FD_CLOEXEC) };
    }
    let write_end = fds[1];
    std::thread::spawn(move || {
        unsafe {
            let mut mask: libc::sigset_t = std::mem::zeroed();
            libc::sigemptyset(&mut mask);
            libc::sigaddset(&mut mask, libc::SIGINT);
            libc::sigaddset(&mut mask, libc::SIGTERM);
            let mut sig: libc::c_int = 0;
            if libc::sigwait(&mask, &mut sig) == 0 {
                let bytes = (sig as u64).to_ne_bytes();
                libc::write(
                    write_end,
                    bytes.as_ptr() as *const libc::c_void,
                    bytes.len(),
                );
            }
        }
    });
    fds[0]
}

fn main() {
    std::process::exit(real_main());
}
