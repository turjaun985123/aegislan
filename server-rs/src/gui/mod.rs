//! Desktop GUI for the AegisLAN binary (v2.5.0, design system
//! v2.6.0, "Shelf Rich" theme v2.7.0): `aegislan --gui` (or
//! `aegislan gui`) opens a window with
//! the two faces of the Android app — a Host tab that runs the SAME
//! `HostedServer` core the APK embeds, and a Connect tab that signs
//! in to a server and hands the actual file management to the
//! embedded web UI in the browser. Compiled only under the `gui`
//! cargo feature and never for Android; the headless server is
//! untouched.
//!
//! DESIGN RULE (docs/GUI-DESIGN.md): this file composes the Shelf
//! components from `widgets.rs` and the tokens from `theme.rs` —
//! it contains no raw colours and no ad-hoc widget styling of its
//! own. A CI grep guard enforces that.
//!
//! THEME (v2.7.0): the shipped look is "Shelf Rich" — parameter
//! set A of the round-2 design review, picked by the user from
//! real renders. `theme.rs` holds that one parameter set; the
//! screens below read parameters and carry no styling of their
//! own. (The round-2 switch and the unpicked sets live on the
//! `design-gui-round2` branch.)

pub mod connect;
pub mod hostctl;
mod icon;
mod theme;
mod widgets;

use connect::{ConnectController, ConnectPhase, SignInOutcome};
use eframe::egui;
use hostctl::{phase_word, HostController, HostPhase};
use std::time::Duration;
use widgets::TextInputOpts;

/// Run the GUI. Returns the process exit code. Fails gracefully —
/// a clear stderr line and a non-zero code, never a panic — when no
/// display is available.
pub fn run() -> i32 {
    // Deterministic headless guard on Linux: without a display
    // server there is nothing to open, so say so plainly instead of
    // dying inside the windowing stack.
    #[cfg(target_os = "linux")]
    {
        if std::env::var_os("DISPLAY").is_none() && std::env::var_os("WAYLAND_DISPLAY").is_none() {
            eprintln!(
                "error: GUI unavailable — no display detected (DISPLAY and WAYLAND_DISPLAY are unset). \
                 Run aegislan without --gui for the headless server."
            );
            return 1;
        }
    }
    // On Windows the binary is a console executable; a GUI launched
    // from a terminal (or the installer shortcut) must not leave a
    // stray console window behind.
    #[cfg(windows)]
    unsafe {
        windows_sys::Win32::System::Console::FreeConsole();
    }

    // CI capture mode gets a taller window so the hosting state
    // (PIN boxes + QR plate) fits in one screenshot; normal use
    // keeps the standard size.
    let inner_size = if capture_mode() == CaptureMode::None {
        [940.0, 680.0]
    } else {
        [940.0, 990.0]
    };
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("AegisLAN")
            .with_inner_size(inner_size)
            .with_min_inner_size([700.0, 520.0])
            .with_icon(std::sync::Arc::new(icon::window_icon())),
        ..Default::default()
    };
    match eframe::run_native(
        "AegisLAN",
        options,
        Box::new(|cc| {
            theme::apply(&cc.egui_ctx);
            let logo = cc.egui_ctx.load_texture(
                "aegislan-logo",
                icon::logo_image(),
                egui::TextureOptions::LINEAR,
            );
            Ok(Box::new(AegisApp::new(logo)))
        }),
    ) {
        Ok(()) => 0,
        Err(e) => {
            eprintln!("error: GUI unavailable — could not open a window: {e}");
            1
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Tab {
    Host,
    Connect,
}

/// CI screenshot hook (docs/GUI-DESIGN.md): with
/// `AEGISLAN_GUI_CAPTURE=host` the app starts hosting its working
/// directory on the first frame; with `=connect` it opens on the
/// Connect tab and runs one LAN search. Inert in normal use — it
/// exists so CI can render the real GUI under Xvfb deterministically.
#[derive(Clone, Copy, PartialEq, Eq)]
enum CaptureMode {
    None,
    Host,
    Connect,
}

fn capture_mode() -> CaptureMode {
    match std::env::var("AEGISLAN_GUI_CAPTURE").as_deref() {
        Ok("host") => CaptureMode::Host,
        Ok("connect") => CaptureMode::Connect,
        _ => CaptureMode::None,
    }
}

struct AegisApp {
    tab_is_connect: bool,
    host: HostController,
    connect: ConnectController,
    qr_payload: Option<String>,
    qr_texture: Option<egui::TextureHandle>,
    logo: egui::TextureHandle,
    capture: CaptureMode,
    capture_booted: bool,
}

impl AegisApp {
    fn new(logo: egui::TextureHandle) -> Self {
        AegisApp {
            tab_is_connect: false,
            host: HostController::default(),
            connect: ConnectController::default(),
            qr_payload: None,
            qr_texture: None,
            logo,
            capture: capture_mode(),
            capture_booted: false,
        }
    }

    fn tab(&self) -> Tab {
        if self.tab_is_connect {
            Tab::Connect
        } else {
            Tab::Host
        }
    }

    /// Keep the QR texture in step with the controller's current
    /// pairing payload (rebuilt only when the payload changes, i.e.
    /// on start and on each 240 s refresh).
    fn sync_qr(&mut self, ctx: &egui::Context) {
        let current = self.host.payload().map(|p| p.to_string()).or_else(|| {
            if self.host.is_hosting() {
                self.host.status().map(|s| s.url)
            } else {
                None
            }
        });
        if current != self.qr_payload {
            self.qr_texture = current
                .as_deref()
                .and_then(|p| icon::qr_texture(ctx, p));
            self.qr_payload = current;
        }
    }

    fn capture_boot(&mut self) {
        if self.capture_booted {
            return;
        }
        self.capture_booted = true;
        match self.capture {
            CaptureMode::Host => {
                if !self.host.is_hosting() {
                    self.host.start();
                }
            }
            CaptureMode::Connect => {
                self.tab_is_connect = true;
                self.connect.begin_search();
            }
            CaptureMode::None => {}
        }
    }

    // -- Host tab ----------------------------------------------------------

    fn host_tab(&mut self, ui: &mut egui::Ui) {
        let hosting = self.host.is_hosting();
        widgets::page_header(
            ui,
            "Host a vault",
            "Share a folder on your local network. Other devices connect with the \
             AegisLAN app or a browser — the same server that runs in the Android app.",
        );
        ui.add_space(theme::params().section_gap);

        widgets::card(ui, |ui| {
            widgets::section_title(ui, "Vault");
            ui.add_space(theme::SPACE_S);
            widgets::field_label(ui, "Vault folder");
            ui.add_space(2.0);
            ui.horizontal(|ui| {
                let field_w = (ui.available_width() - 104.0 - theme::SPACE_S).max(120.0);
                widgets::text_input(
                    ui,
                    &mut self.host.root_dir,
                    &TextInputOpts {
                        width: field_w,
                        enabled: !hosting,
                        ..Default::default()
                    },
                );
                if widgets::secondary_button(ui, "Browse…", !hosting).clicked() {
                    let dialog = rfd::FileDialog::new().set_title("Choose the folder to host");
                    if let Some(dir) = dialog.pick_folder() {
                        self.host.root_dir = dir.to_string_lossy().into_owned();
                    }
                }
            });
            ui.add_space(theme::SPACE_M);
            widgets::field_label(ui, "Port");
            ui.add_space(2.0);
            ui.horizontal(|ui| {
                widgets::text_input(
                    ui,
                    &mut self.host.port_text,
                    &TextInputOpts {
                        width: 110.0,
                        enabled: !hosting,
                        mono: true,
                        ..Default::default()
                    },
                );
                widgets::hint_line(
                    ui,
                    "Used exactly as given — if the port is taken, hosting will not start.",
                );
            });
            ui.add_space(theme::SPACE_L);
            ui.horizontal(|ui| {
                widgets::status_line(ui, phase_word(self.host.phase()), None);
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if hosting {
                        if widgets::danger_button(ui, "Stop hosting", true).clicked() {
                            self.host.stop();
                        }
                    } else if widgets::primary_button(ui, "Start hosting", true).clicked() {
                        self.host.start();
                    }
                });
            });
            if self.host.phase() == HostPhase::Failed {
                if let Some(err) = self.host.last_error() {
                    let err = err.to_string();
                    ui.add_space(theme::SPACE_M);
                    widgets::notice_card(ui, &err, None);
                }
            }
        });

        if hosting {
            ui.add_space(theme::params().section_gap);
            self.host_status_card(ui);
            ui.add_space(theme::params().section_gap);
            self.log_card(ui);
        }
    }

    fn host_status_card(&mut self, ui: &mut egui::Ui) {
        let Some(status) = self.host.status() else {
            return;
        };
        let interfaces = crate::netutil::discover_lan_interfaces();
        let addresses = hostctl::address_lines(&interfaces, status.port, &status.url);
        widgets::card(ui, |ui| {
            ui.label(theme::display(20.0, format!("Sharing “{}”", status.root_name)));
            ui.label(theme::muted(12.5, status.root_path.clone()));
            ui.add_space(theme::SPACE_M);
            widgets::section_title(ui, "Address");
            ui.add_space(theme::SPACE_S);
            for addr in &addresses {
                ui.horizontal(|ui| {
                    ui.label(theme::mono(15.5, addr.clone()));
                    if widgets::small_button(ui, "Copy", true).clicked() {
                        ui.ctx().copy_text(addr.clone());
                    }
                });
                ui.add_space(2.0);
            }
            ui.add_space(theme::SPACE_S);
            widgets::section_title(ui, "Pairing PIN");
            ui.add_space(theme::SPACE_S);
            widgets::pin_display(ui, &status.pin);
            ui.add_space(theme::SPACE_S);
            ui.horizontal(|ui| {
                if widgets::small_button(ui, "Copy PIN", true).clicked() {
                    ui.ctx().copy_text(status.pin.clone());
                }
                widgets::hint_line(
                    ui,
                    "Anyone on this network with the PIN can add, change and delete files \
                     in the shared folder. The PIN is fresh every time hosting starts.",
                );
            });
            ui.add_space(theme::SPACE_M);
            widgets::qr_plate(
                ui,
                self.qr_texture.as_ref(),
                "Scan with the AegisLAN app to pair — the code refreshes itself every few minutes.",
                Some(&self.logo),
            );
        });
    }

    fn log_card(&mut self, ui: &mut egui::Ui) {
        let lines: Vec<String> = self.host.logs().to_vec();
        widgets::card(ui, |ui| {
            widgets::section_title(ui, "Server log");
            ui.add_space(theme::SPACE_S);
            widgets::log_pane(ui, &lines, 170.0);
        });
    }

    // -- Connect tab ---------------------------------------------------------

    fn connect_tab(&mut self, ui: &mut egui::Ui) {
        widgets::page_header(
            ui,
            "Connect to a server",
            "Sign in here, then open the full file manager in your browser — \
             it is the same web app the server shows everyone.",
        );
        ui.add_space(theme::params().section_gap);

        widgets::card(ui, |ui| {
            ui.horizontal(|ui| {
                widgets::section_title(ui, "Servers on this network");
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let label = if self.connect.searching {
                        "Searching…"
                    } else {
                        "Search the LAN"
                    };
                    if widgets::small_button(ui, label, !self.connect.searching).clicked() {
                        self.connect.begin_search();
                    }
                });
            });
            ui.add_space(theme::SPACE_S);
            if self.connect.discovered.is_empty() {
                widgets::empty_state(
                    ui,
                    "No servers heard yet",
                    "Search the LAN, or type the address below.",
                    None,
                );
            } else {
                let mut use_index: Option<usize> = None;
                let last = self.connect.discovered.len() - 1;
                for (i, server) in self.connect.discovered.iter().enumerate() {
                    let resp = widgets::list_row(ui, 52.0, |ui| {
                        ui.label(theme::display(16.0, server.hostname.clone()));
                        ui.label(theme::muted(13.5, format!("— {}", server.root_name)));
                        ui.label(theme::mono(13.0, server.url.clone()).color(theme::MUTED));
                        ui.with_layout(
                            egui::Layout::right_to_left(egui::Align::Center),
                            |ui| {
                                ui.label(theme::strong(13.5, "Use").color(theme::CLAY));
                            },
                        );
                    });
                    if resp.clicked() {
                        use_index = Some(i);
                    }
                    if i != last {
                        widgets::row_separator(ui);
                    }
                }
                if let Some(i) = use_index {
                    self.connect.use_discovered(i);
                }
            }
        });
        ui.add_space(theme::params().section_gap);

        widgets::card(ui, |ui| {
            widgets::section_title(ui, "Sign in");
            ui.add_space(theme::SPACE_S);
            widgets::text_field(
                ui,
                "Server address",
                &mut self.connect.address,
                &TextInputOpts {
                    hint: Some("192.168.0.101:8080".to_string()),
                    width: 340.0,
                    ..Default::default()
                },
                None,
            );
            ui.add_space(theme::SPACE_M);
            widgets::text_field(
                ui,
                "Pairing PIN",
                &mut self.connect.pin,
                &TextInputOpts {
                    hint: Some("The server's 6-digit PIN".to_string()),
                    password: true,
                    mono: true,
                    width: 340.0,
                    ..Default::default()
                },
                None,
            );
            ui.add_space(theme::SPACE_L);
            let working = self.connect.phase == ConnectPhase::Working;
            if widgets::primary_button(ui, "Sign in", !working).clicked() {
                self.connect.begin_sign_in();
            }
            match &self.connect.phase {
                ConnectPhase::Idle => {}
                ConnectPhase::Working => {
                    ui.add_space(theme::SPACE_M);
                    widgets::status_line(ui, "Signing in…", None);
                }
                ConnectPhase::Done(SignInOutcome::Failed(msg)) => {
                    let msg = msg.clone();
                    ui.add_space(theme::SPACE_M);
                    widgets::notice_card(ui, &msg, None);
                }
                ConnectPhase::Done(outcome) => {
                    // Clone out of the phase first: opening the browser
                    // may replace the phase, which would fight the
                    // borrow of the outcome.
                    let data = match outcome {
                        SignInOutcome::SignedIn { label, url } => {
                            Some((label.clone(), url.clone(), true))
                        }
                        SignInOutcome::Connected { label, url } => {
                            Some((label.clone(), url.clone(), false))
                        }
                        SignInOutcome::Failed(_) => None,
                    };
                    if let Some((label, url, signed_in)) = data {
                        ui.add_space(theme::SPACE_M);
                        let headline = if signed_in {
                            format!("Signed in to {label}.")
                        } else {
                            format!("Connected to {label} — no PIN needed for browsing.")
                        };
                        widgets::notice_card(ui, &headline, Some(&url));
                        ui.add_space(theme::SPACE_M);
                        if widgets::secondary_button(ui, "Open in browser", true).clicked() {
                            if let Err(e) = connect::open_browser(&url) {
                                self.connect.phase =
                                    ConnectPhase::Done(SignInOutcome::Failed(e));
                            }
                        }
                    }
                }
            }
        });
    }
}

impl eframe::App for AegisApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.host.poll();
        self.connect.poll();
        self.sync_qr(ctx);
        self.capture_boot();

        // AppShell: header band — shelf-bars logo, Fraunces
        // wordmark, version, and the segmented Host | Connect
        // switch. Its fill, sizes and extras (medallion ring,
        // rule underneath, version line) are the theme's
        // parameters (theme.rs).
        let hp = theme::params();
        egui::TopBottomPanel::top("header")
            .frame(
                egui::Frame::none()
                    .fill(hp.header_fill)
                    .inner_margin(egui::Margin::symmetric(theme::SPACE_XL, hp.header_pad_y)),
            )
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    widgets::logo_medallion(ui, &self.logo, hp.logo_size);
                    ui.add_space(theme::SPACE_S);
                    ui.vertical(|ui| {
                        ui.label(theme::header_title(hp.wordmark_size, "AegisLAN"));
                        if hp.show_version {
                            ui.label(theme::header_sub(
                                12.0,
                                format!("Desktop · v{}", crate::config::APP_VERSION),
                            ));
                        }
                    });
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        // The horizontal wrapper keeps the segments
                        // in reading order (Host | Connect) inside
                        // the right-aligned header slot.
                        ui.horizontal(|ui| {
                            let mut tab = self.tab();
                            let options = [(Tab::Host, "Host"), (Tab::Connect, "Connect")];
                            if widgets::segmented(ui, &mut tab, &options) {
                                self.tab_is_connect = tab == Tab::Connect;
                            }
                        });
                    });
                });
                if hp.header_rule {
                    ui.add_space(theme::SPACE_S);
                    widgets::row_separator(ui);
                }
            });

        egui::CentralPanel::default()
            .frame(
                egui::Frame::none()
                    .fill(theme::PAPER)
                    .inner_margin(egui::Margin::symmetric(
                        theme::params().page_margin_x,
                        theme::SPACE_L,
                    )),
            )
            .show(ctx, |ui| {
                egui::ScrollArea::vertical().show(ui, |ui| {
                    if self.tab_is_connect {
                        self.connect_tab(ui);
                    } else {
                        self.host_tab(ui);
                    }
                    ui.add_space(theme::SPACE_XL);
                });
            });

        // Keep timers alive while anything is in flight: the log
        // pane and QR cadence while hosting, worker results while
        // connecting or searching.
        let busy = self.host.is_hosting()
            || self.connect.phase == ConnectPhase::Working
            || self.connect.searching;
        if busy {
            ctx.request_repaint_after(Duration::from_millis(500));
        }
    }
}

impl Drop for AegisApp {
    fn drop(&mut self) {
        // Closing the window stops the hosted server in-process —
        // there is no separate daemon to orphan.
        self.host.stop();
    }
}
