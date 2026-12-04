//! Hosted-server lifecycle: the whole AegisLAN server run as an
//! in-process guest instead of a standalone binary. This is the engine
//! behind the Android app's "Host a vault from this phone" feature
//! (v2.4.0): the FFI layer (`ffi.rs`) and the JNI bridge (`jni_api.rs`)
//! wrap a [`HostedServer`]; the standalone binary in `main.rs` does not
//! use it and is unchanged.
//!
//! Wiring mirrors `main.rs` exactly — same subsystems, same defaults
//! (Balanced mode, auto-generated PIN per start, background census +
//! staging sweep after listen, UDP discovery) — minus the terminal UI
//! and the process signal plumbing. Shutdown is driven through the
//! server's own stop handle, which is the same path the Windows
//! console handler uses.

use crate::auth::AuthManager;
use crate::config::{LogLevel, SecurityMode, ServerConfig, APP_VERSION};
use crate::discovery::DiscoveryService;
use crate::http::{HttpServer, ServerStats, ServerStopHandle};
use crate::logger::Logger;
use crate::netutil;
use crate::plat;
use crate::router::Router;
use crate::util::{csprng_bytes, json_escape};
use crate::vfs::SafeVfs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

/// Knobs for one hosted instance. `port` is the exact port to bind —
/// a conflict is an error, never a silent re-pick (the UI surfaces it).
pub struct HostOptions {
    pub root_dir: PathBuf,
    pub port: u16,
    pub bind_host: String,
}

impl HostOptions {
    pub fn new(root_dir: PathBuf, port: u16) -> HostOptions {
        HostOptions {
            root_dir,
            port,
            bind_host: "0.0.0.0".to_string(),
        }
    }
}

/// Snapshot of one hosted instance, serialised to JSON for the FFI
/// boundary (the Kotlin side parses the flat object).
#[derive(Clone, Debug)]
pub struct HostStatus {
    /// "hosting" while the accept loop is alive, "error" if it died
    /// on its own (listener failure), never anything else — a stopped
    /// instance is dropped, not reported.
    pub state: String,
    pub url: String,
    pub port: u16,
    pub pin: String,
    pub root_name: String,
    pub root_path: String,
    pub version: String,
}

impl HostStatus {
    pub fn to_json(&self) -> String {
        format!(
            "{{\"state\":\"{}\",\"url\":\"{}\",\"port\":{},\"pin\":\"{}\",\"root_name\":\"{}\",\"root_path\":\"{}\",\"version\":\"{}\"}}",
            json_escape(&self.state),
            json_escape(&self.url),
            self.port,
            json_escape(&self.pin),
            json_escape(&self.root_name),
            json_escape(&self.root_path),
            json_escape(&self.version),
        )
    }
}

pub struct HostedServer {
    stop: ServerStopHandle,
    router: Arc<Router>,
    auth: Arc<AuthManager>,
    logger: Arc<Logger>,
    port: u16,
    root_name: String,
    root_path: String,
    /// Set by the run thread just before it returns; a hosted server
    /// whose accept loop ended without `stop()` was called is dead.
    finished: Arc<AtomicBool>,
    run_thread: Option<std::thread::JoinHandle<()>>,
    discovery: Option<DiscoveryService>,
    housekeeping: Option<std::thread::JoinHandle<()>>,
}

impl HostedServer {
    /// Build and start a hosted instance. Returns a human-readable
    /// error string on failure (bad root, CSPRNG unavailable, bind
    /// conflict) — the FFI layer passes it through verbatim and the
    /// Kotlin side maps it to a friendly message.
    pub fn start(opts: HostOptions) -> Result<HostedServer, String> {
        // Fail-closed CSPRNG self-test, same as the binary.
        {
            let mut probe = [0u8; 32];
            if !csprng_bytes(&mut probe) {
                return Err("CSPRNG unavailable; refusing to start".to_string());
            }
        }

        let mut cfg = ServerConfig::default();
        cfg.bind_host = opts.bind_host;
        cfg.port = opts.port;
        cfg.root_dir = opts.root_dir.clone();
        cfg.security_mode = SecurityMode::Balanced;
        cfg.custom_pin = None;
        cfg.quiet = true;
        cfg.log_level = LogLevel::Info;

        let vfs = match SafeVfs::create(&cfg.root_dir, cfg.show_hidden) {
            Ok(v) => Arc::new(v),
            Err(e) => return Err(e.message),
        };
        let logger = Arc::new(Logger::new(cfg.log_level, false, false, true));
        let auth = Arc::new(AuthManager::new(cfg.security_mode, cfg.custom_pin.clone()));
        if !auth.entropy_ok() {
            return Err("CSPRNG unavailable; refusing to start".to_string());
        }
        let hostname = netutil::local_hostname();
        let interfaces = netutil::discover_lan_interfaces();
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
            return Err("CSPRNG unavailable; refusing to start".to_string());
        }

        let root_name = vfs.root_name().to_string();
        let root_path = vfs.root_path().to_string();

        let mut server = HttpServer::new(cfg.clone(), router.clone(), logger.clone(), stats);
        server.start().map_err(|e| e.message)?;
        // Taken AFTER start(): start() installs the real wake channel,
        // and the handle must clone that one (the pattern the HTTP
        // test harness uses).
        let stop = server.stop_handle();

        // Background housekeeping after listen (census warm + staging
        // sweep), exactly as the binary does it — startup never blocks
        // on walking the vault.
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

        // UDP discovery so other AegisLAN apps on the LAN find this
        // phone exactly like a desktop server. Best-effort: a failed
        // discovery bind never blocks hosting.
        let primary_ip = netutil::primary_lan_interface(&interfaces)
            .map(|i| i.ip)
            .unwrap_or_else(|| "127.0.0.1".to_string());
        let discovery = if cfg.enable_discovery {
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

        let finished = Arc::new(AtomicBool::new(false));
        let finished2 = finished.clone();
        let run_thread = std::thread::spawn(move || {
            // INVALID_FD: no process-signal slot — shutdown arrives via
            // the stop handle's wake channel, same as the Windows
            // console-handler path.
            server.run(plat::INVALID_FD);
            finished2.store(true, Ordering::SeqCst);
        });

        Ok(HostedServer {
            stop,
            router,
            auth,
            logger,
            port: opts.port,
            root_name,
            root_path,
            finished,
            run_thread: Some(run_thread),
            discovery,
            housekeeping,
        })
    }

    /// True while the accept loop is still running.
    pub fn is_alive(&self) -> bool {
        !self.finished.load(Ordering::SeqCst)
    }

    pub fn status(&self) -> HostStatus {
        HostStatus {
            state: if self.is_alive() {
                "hosting".to_string()
            } else {
                "error".to_string()
            },
            url: self.router.primary_url(),
            port: self.port,
            pin: self.auth.pin().to_string(),
            root_name: self.root_name.clone(),
            root_path: self.root_path.clone(),
            version: APP_VERSION.to_string(),
        }
    }

    /// Recent audit-ring entries (oldest first), the same ring that
    /// backs /api/logs. The desktop GUI's log pane renders these; the
    /// hosted logger is quiet on stdout, so the ring is the only place
    /// its lines exist. Added for the GUI (v2.5.0); the Android FFI
    /// surface does not use it.
    pub fn recent_audit(&self, max_items: usize) -> Vec<crate::logger::AuditEntry> {
        self.logger.recent_audit(max_items)
    }

    /// A fresh pairing payload (`aegislan://pair?...`) for the Host
    /// screen's QR code. Each call mints a new single-use ticket with
    /// the standard 300 s TTL; the UI refreshes on the same 240 s
    /// cadence as the terminal QR. `None` if minting is unavailable
    /// (entropy failure) — the UI then shows the bare URL + PIN.
    pub fn pair_payload(&self) -> Option<String> {
        self.router.build_pair_payload()
    }

    /// Stop the server and join its threads. Consumes the handle;
    /// dropping without calling stop() also shuts down (see Drop).
    pub fn stop(mut self) {
        self.shutdown();
    }

    fn shutdown(&mut self) {
        self.stop.stop();
        if let Some(d) = self.discovery.as_mut() {
            d.stop();
        }
        if let Some(t) = self.run_thread.take() {
            let _ = t.join();
        }
        if let Some(t) = self.housekeeping.take() {
            let _ = t.join();
        }
    }
}

impl Drop for HostedServer {
    fn drop(&mut self) {
        if self.run_thread.is_some() {
            self.shutdown();
        }
    }
}
