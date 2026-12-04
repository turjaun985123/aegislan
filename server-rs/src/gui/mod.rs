//! Desktop GUI for the AegisLAN binary (v2.5.0): `aegislan --gui`
//! (or `aegislan gui`) opens a window with the two faces of the
//! Android app — a Host tab that runs the SAME `HostedServer` core
//! the APK embeds, and a Connect tab that signs in to a server and
//! hands the actual file management to the embedded web UI in the
//! browser. Compiled only under the `gui` cargo feature and never
//! for Android; the headless server is untouched.

mod connect;
mod hostctl;
mod icon;
mod theme;

use connect::{ConnectController, ConnectPhase, SignInOutcome};
use eframe::egui;
use hostctl::{phase_word, pretty_pin, HostController, HostPhase};
use std::time::Duration;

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

    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("AegisLAN")
            .with_inner_size([940.0, 680.0])
            .with_min_inner_size([700.0, 520.0])
            .with_icon(std::sync::Arc::new(icon::window_icon())),
        ..Default::default()
    };
    match eframe::run_native(
        "AegisLAN",
        options,
        Box::new(|cc| {
            theme::apply(&cc.egui_ctx);
            Ok(Box::new(AegisApp::default()))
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

#[derive(Default)]
struct AegisApp {
    tab_is_connect: bool,
    host: HostController,
    connect: ConnectController,
    qr_payload: Option<String>,
    qr_texture: Option<egui::TextureHandle>,
}

impl AegisApp {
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

    fn host_tab(&mut self, ui: &mut egui::Ui) {
        let hosting = self.host.is_hosting();
        ui.heading("Host a vault");
        ui.label(
            egui::RichText::new(
                "Share a folder on your local network. Other devices connect with the \
                 AegisLAN app or a browser — the same server that runs in the Android app.",
            )
            .color(theme::MUTED),
        );
        ui.add_space(6.0);

        theme::card().show(ui, |ui| {
            ui.label(egui::RichText::new("Vault folder").font_family(theme::strong_family()));
            ui.horizontal(|ui| {
                let field = egui::TextEdit::singleline(&mut self.host.root_dir)
                    .desired_width(ui.available_width() - 110.0);
                ui.add_enabled(!hosting, field);
                if ui
                    .add_enabled(!hosting, egui::Button::new("Browse…"))
                    .clicked()
                {
                    let dialog = rfd::FileDialog::new().set_title("Choose the folder to host");
                    if let Some(dir) = dialog.pick_folder() {
                        self.host.root_dir = dir.to_string_lossy().into_owned();
                    }
                }
            });
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                ui.label(egui::RichText::new("Port").font_family(theme::strong_family()));
                let field = egui::TextEdit::singleline(&mut self.host.port_text).desired_width(76.0);
                ui.add_enabled(!hosting, field);
                ui.label(
                    egui::RichText::new(
                        "Used exactly as given — if the port is taken, hosting will not start.",
                    )
                    .color(theme::MUTED)
                    .small(),
                );
            });
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                ui.label(
                    egui::RichText::new(phase_word(self.host.phase()))
                        .font_family(theme::strong_family()),
                );
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if hosting {
                        if ui.button("Stop hosting").clicked() {
                            self.host.stop();
                        }
                    } else {
                        let start = egui::Button::new(
                            egui::RichText::new("Start hosting").color(theme::CREAM),
                        )
                        .fill(theme::CLAY);
                        if ui.add(start).clicked() {
                            self.host.start();
                        }
                    }
                });
            });
            if let Some(err) = self.host.last_error() {
                if self.host.phase() == HostPhase::Failed {
                    ui.add_space(6.0);
                    ui.label(
                        egui::RichText::new(err.to_string())
                            .font_family(theme::strong_family()),
                    );
                }
            }
        });

        if hosting {
            ui.add_space(10.0);
            self.host_status_card(ui);
            ui.add_space(10.0);
            self.log_card(ui);
        }
    }

    fn host_status_card(&mut self, ui: &mut egui::Ui) {
        let Some(status) = self.host.status() else {
            return;
        };
        let interfaces = crate::netutil::discover_lan_interfaces();
        let addresses = hostctl::address_lines(&interfaces, status.port, &status.url);
        theme::card().show(ui, |ui| {
            ui.label(
                egui::RichText::new(format!("Sharing “{}”", status.root_name))
                    .size(19.0)
                    .font_family(theme::display_family()),
            );
            ui.label(egui::RichText::new(status.root_path.clone()).color(theme::MUTED).small());
            ui.add_space(6.0);
            ui.label(egui::RichText::new("Address").font_family(theme::strong_family()));
            for addr in &addresses {
                ui.horizontal(|ui| {
                    ui.label(
                        egui::RichText::new(addr.clone())
                            .font_family(egui::FontFamily::Monospace)
                            .size(16.0),
                    );
                    if ui.small_button("Copy").clicked() {
                        ui.ctx().copy_text(addr.clone());
                    }
                });
            }
            ui.add_space(6.0);
            ui.label(egui::RichText::new("Pairing PIN").font_family(theme::strong_family()));
            ui.horizontal(|ui| {
                ui.label(
                    egui::RichText::new(pretty_pin(&status.pin))
                        .size(30.0)
                        .font_family(egui::FontFamily::Monospace),
                );
                if ui.small_button("Copy").clicked() {
                    ui.ctx().copy_text(status.pin.clone());
                }
            });
            ui.label(
                egui::RichText::new(
                    "Anyone on this network with the PIN can add, change and delete files \
                     in the shared folder. The PIN is fresh every time hosting starts.",
                )
                .color(theme::MUTED)
                .small(),
            );
            if let Some(tex) = &self.qr_texture {
                ui.add_space(8.0);
                ui.vertical_centered(|ui| {
                    ui.image(egui::load::SizedTexture::new(tex.id(), egui::vec2(232.0, 232.0)));
                    ui.label(
                        egui::RichText::new(
                            "Scan with the AegisLAN app to pair — the code refreshes itself every few minutes.",
                        )
                        .color(theme::MUTED)
                        .small(),
                    );
                });
            }
        });
    }

    fn log_card(&mut self, ui: &mut egui::Ui) {
        theme::card().show(ui, |ui| {
            ui.label(egui::RichText::new("Server log").font_family(theme::strong_family()));
            ui.add_space(4.0);
            let text = self.host.logs().join("\n");
            egui::ScrollArea::vertical()
                .max_height(180.0)
                .stick_to_bottom(true)
                .show(ui, |ui| {
                    ui.add(
                        egui::Label::new(
                            egui::RichText::new(text)
                                .font_family(egui::FontFamily::Monospace)
                                .size(12.0),
                        )
                        .wrap(),
                    );
                });
        });
    }

    fn connect_tab(&mut self, ui: &mut egui::Ui) {
        ui.heading("Connect to a server");
        ui.label(
            egui::RichText::new(
                "Sign in here, then open the full file manager in your browser — \
                 it is the same web app the server shows everyone.",
            )
            .color(theme::MUTED),
        );
        ui.add_space(6.0);

        theme::card().show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label(
                    egui::RichText::new("Servers on this network").font_family(theme::strong_family()),
                );
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let label = if self.connect.searching {
                        "Searching…"
                    } else {
                        "Search the LAN"
                    };
                    if ui
                        .add_enabled(!self.connect.searching, egui::Button::new(label))
                        .clicked()
                    {
                        self.connect.begin_search();
                    }
                });
            });
            if self.connect.discovered.is_empty() {
                ui.label(
                    egui::RichText::new(
                        "None heard yet. Search, or type the address below.",
                    )
                    .color(theme::MUTED)
                    .small(),
                );
            } else {
                let mut use_index: Option<usize> = None;
                for (i, server) in self.connect.discovered.iter().enumerate() {
                    ui.horizontal(|ui| {
                        ui.label(
                            egui::RichText::new(server.hostname.clone())
                                .font_family(theme::strong_family()),
                        );
                        ui.label(
                            egui::RichText::new(format!("— {}", server.root_name))
                                .color(theme::MUTED),
                        );
                        ui.label(
                            egui::RichText::new(server.url.clone())
                                .font_family(egui::FontFamily::Monospace)
                                .color(theme::MUTED),
                        );
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if ui.small_button("Use").clicked() {
                                use_index = Some(i);
                            }
                        });
                    });
                }
                if let Some(i) = use_index {
                    self.connect.use_discovered(i);
                }
            }
        });
        ui.add_space(10.0);

        theme::card().show(ui, |ui| {
            ui.label(egui::RichText::new("Server address").font_family(theme::strong_family()));
            ui.add(
                egui::TextEdit::singleline(&mut self.connect.address)
                    .hint_text("192.168.0.101:8080")
                    .desired_width(320.0),
            );
            ui.add_space(4.0);
            ui.label(egui::RichText::new("Pairing PIN").font_family(theme::strong_family()));
            ui.add(
                egui::TextEdit::singleline(&mut self.connect.pin)
                    .password(true)
                    .hint_text("The server's 6-digit PIN")
                    .desired_width(320.0),
            );
            ui.add_space(8.0);
            let working = self.connect.phase == ConnectPhase::Working;
            let sign_in = egui::Button::new(egui::RichText::new("Sign in").color(theme::CREAM))
                .fill(theme::CLAY);
            if ui.add_enabled(!working, sign_in).clicked() {
                self.connect.begin_sign_in();
            }
            match &self.connect.phase {
                ConnectPhase::Idle => {}
                ConnectPhase::Working => {
                    ui.add_space(6.0);
                    ui.label(egui::RichText::new("Signing in…").color(theme::MUTED));
                }
                ConnectPhase::Done(SignInOutcome::Failed(msg)) => {
                    ui.add_space(6.0);
                    ui.label(egui::RichText::new(msg.clone()).font_family(theme::strong_family()));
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
                        ui.add_space(6.0);
                        let headline = if signed_in {
                            format!("Signed in to {label}.")
                        } else {
                            format!("Connected to {label} — no PIN needed for browsing.")
                        };
                        ui.label(egui::RichText::new(headline).font_family(theme::strong_family()));
                        ui.horizontal(|ui| {
                            if ui.button("Open in browser").clicked() {
                                if let Err(e) = connect::open_browser(&url) {
                                    self.connect.phase =
                                        ConnectPhase::Done(SignInOutcome::Failed(e));
                                }
                            }
                            ui.label(
                                egui::RichText::new(url)
                                    .font_family(egui::FontFamily::Monospace)
                                    .color(theme::MUTED),
                            );
                        });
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

        egui::TopBottomPanel::top("header").show(ctx, |ui| {
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                ui.label(
                    egui::RichText::new("AegisLAN")
                        .size(27.0)
                        .font_family(theme::display_family()),
                );
                ui.label(
                    egui::RichText::new(format!("Desktop · v{}", crate::config::APP_VERSION))
                        .color(theme::MUTED),
                );
            });
            ui.horizontal(|ui| {
                let mut tab = self.tab();
                ui.selectable_value(&mut tab, Tab::Host, egui::RichText::new("Host").size(16.0));
                ui.selectable_value(
                    &mut tab,
                    Tab::Connect,
                    egui::RichText::new("Connect").size(16.0),
                );
                self.tab_is_connect = tab == Tab::Connect;
            });
            ui.add_space(4.0);
        });

        egui::CentralPanel::default().show(ctx, |ui| {
            egui::ScrollArea::vertical().show(ui, |ui| {
                ui.add_space(6.0);
                if self.tab_is_connect {
                    self.connect_tab(ui);
                } else {
                    self.host_tab(ui);
                }
                ui.add_space(12.0);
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
