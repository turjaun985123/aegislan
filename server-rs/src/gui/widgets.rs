//! The Shelf component kit for the desktop GUI. Every user-facing
//! visual in the app is one of these components; the screens in
//! `mod.rs` only compose them and lay them out with the spacing
//! tokens from `theme.rs`. Component states (hover / press /
//! disabled / focus) are defined ONCE, here. See docs/GUI-DESIGN.md.
//!
//! Shelf rules honoured by construction: clay is for actions and
//! focus only; status is wording + typography (StatusLine), never
//! coloured dots or coloured status words.

use super::theme;
use eframe::egui;
use eframe::egui::{Align, Layout, Sense};

// ---------------------------------------------------------------------------
// Card — the one raised surface.

/// A Shelf card: warm surface fill, hairline border, soft shadow,
/// 14px corners, generous padding. All screen sections live in one.
/// Fill, border, radius, padding and shadow all come from the
/// active variant's parameters (theme.rs); the Rich variant adds
/// the second depth layer — a 1px highlight along the inner top
/// edge — on top of the shadow.
pub fn card(ui: &mut egui::Ui, add: impl FnOnce(&mut egui::Ui)) {
    let p = theme::params();
    let shown = egui::Frame::none()
        .fill(p.card_fill)
        .stroke(egui::Stroke::new(p.border_width, p.border))
        .rounding(egui::Rounding::same(p.card_radius))
        .shadow(theme::card_shadow())
        .inner_margin(egui::Margin::same(p.card_padding))
        .show(ui, |ui| {
            // A card always spans the full available width, even
            // when every child inside it is fixed-width (a form):
            // without this the frame shrinks to its widest child.
            ui.set_min_width(ui.available_width());
            add(ui);
        });
    if p.card_highlight {
        // The second layer of the Rich card's depth: a faint light
        // line just inside the top edge, between the corners.
        let rect = shown.response.rect;
        let y = rect.top() + 1.0;
        ui.painter().line_segment(
            [
                egui::pos2(rect.left() + p.card_radius, y),
                egui::pos2(rect.right() - p.card_radius, y),
            ],
            egui::Stroke::new(
                1.0,
                egui::Color32::from_rgba_unmultiplied(0xFF, 0xFF, 0xFF, 110),
            ),
        );
    }
}

/// The log pane's inset well (ground colour is a variant parameter).
fn log_frame() -> egui::Frame {
    egui::Frame::none()
        .fill(theme::params().log_fill)
        .rounding(egui::Rounding::same(theme::RADIUS_FIELD))
        .inner_margin(egui::Margin::same(theme::SPACE_S))
}

/// The segmented control's track well (a variant parameter).
fn track_frame() -> egui::Frame {
    egui::Frame::none()
        .fill(theme::params().track_fill)
        .rounding(egui::Rounding::same(theme::RADIUS_FIELD))
        .inner_margin(egui::Margin::same(theme::SPACE_S))
}

// ---------------------------------------------------------------------------
// Headings

/// Small-caps muted section label inside a card. Pass the text in
/// any case; it is rendered upper-case. The Rich variant precedes
/// the label with a small clay rule.
pub fn section_title(ui: &mut egui::Ui, text: &str) {
    let label = theme::strong(12.0, text.to_uppercase()).color(theme::MUTED);
    if theme::params().section_rule {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = theme::SPACE_S;
            let (rect, _) =
                ui.allocate_exact_size(egui::vec2(18.0, 12.0), Sense::hover());
            let bar = egui::Rect::from_center_size(rect.center(), egui::vec2(18.0, 3.0));
            ui.painter()
                .rect_filled(bar, egui::Rounding::same(1.5), theme::CLAY);
            ui.label(label);
        });
    } else {
        ui.label(label);
    }
}

/// Page heading: Fraunces title + muted intro line. The title size
/// is a variant parameter (Bold larger, Airy smaller).
pub fn page_header(ui: &mut egui::Ui, title: &str, intro: &str) {
    ui.label(theme::display(theme::params().page_title_size, title));
    ui.add_space(theme::SPACE_XS);
    ui.label(theme::muted(14.0, intro));
}

// ---------------------------------------------------------------------------
// Buttons — one definition per kind, all states included.
//
// These are painted by hand, not with egui::Button: a stock Button
// with a custom fill loses its hover/press feedback entirely (the
// fill overrides the state visuals), so the kit paints its own —
// idle / hovered / pressed / disabled shades are defined once, in
// `shelf_button`, from the theme tokens.

struct ButtonPaint {
    fill: egui::Color32,
    fill_hover: egui::Color32,
    fill_press: egui::Color32,
    stroke: egui::Stroke,
    stroke_hover: egui::Stroke,
    text: egui::Color32,
    /// Optional vertical gradient: when set (the Rich primary),
    /// this lighter tone washes the top half of the fill.
    gradient_top: Option<egui::Color32>,
}

fn shelf_button(
    ui: &mut egui::Ui,
    _label: &str,
    text: egui::RichText,
    min_size: egui::Vec2,
    padding: egui::Vec2,
    radius: f32,
    paint: ButtonPaint,
    enabled: bool,
) -> egui::Response {
    let galley = egui::WidgetText::RichText(text).into_galley(
        ui,
        Some(egui::TextWrapMode::Extend),
        f32::INFINITY,
        egui::TextStyle::Button,
    );
    let raw = galley.size() + 2.0 * padding;
    let desired = egui::vec2(raw.x.max(min_size.x), raw.y.max(min_size.y));
    let sense = if enabled { Sense::click() } else { Sense::hover() };
    let (rect, response) = ui.allocate_at_least(desired, sense);
    if ui.is_rect_visible(rect) {
        let pressed = enabled && response.is_pointer_button_down_on();
        let (fill, stroke, text_color) = if !enabled {
            (theme::INSET, egui::Stroke::NONE, theme::MUTED)
        } else if pressed {
            (paint.fill_press, paint.stroke_hover, paint.text)
        } else if response.hovered() {
            (paint.fill_hover, paint.stroke_hover, paint.text)
        } else {
            (paint.fill, paint.stroke, paint.text)
        };
        ui.painter()
            .rect(rect, egui::Rounding::same(radius), fill, stroke);
        if let Some(top) = paint.gradient_top {
            if enabled && !pressed {
                // A subtle vertical gradient, faked with two
                // layers: the lighter tone covers the top half,
                // rounded only at its top corners.
                let mut wash = rect;
                wash.max.y = rect.min.y + rect.height() * 0.55;
                let wash_rounding = egui::Rounding {
                    nw: radius,
                    ne: radius,
                    sw: 0.0,
                    se: 0.0,
                };
                ui.painter().rect_filled(wash, wash_rounding, top);
            }
        }
        // Centre the label manually: align_size_within_rect follows
        // the PARENT layout's alignment, which left-aligns (and
        // clips) the label when the button sits in a vertical stack.
        let text_pos = egui::pos2(
            rect.center().x - galley.size().x / 2.0,
            rect.center().y - galley.size().y / 2.0,
        );
        ui.painter().galley(text_pos, galley, text_color);
    }
    response
}

/// The primary action (clay fill). At most one per card. Height
/// and radius are variant parameters; the Rich variant adds the
/// gradient wash and the deeper press shade.
pub fn primary_button(ui: &mut egui::Ui, label: &str, enabled: bool) -> egui::Response {
    let p = theme::params();
    shelf_button(
        ui,
        label,
        theme::on_clay(15.0, label),
        egui::vec2(132.0, p.button_height),
        egui::vec2(theme::SPACE_L, 9.0),
        p.button_radius,
        ButtonPaint {
            fill: theme::CLAY,
            fill_hover: theme::CLAY_HOVER,
            fill_press: if p.button_press_deep {
                theme::CLAY_PRESS_DEEP
            } else {
                theme::CLAY_PRESS
            },
            stroke: egui::Stroke::NONE,
            stroke_hover: egui::Stroke::NONE,
            text: theme::CREAM,
            gradient_top: if p.button_gradient {
                Some(theme::CLAY_GRAD_TOP)
            } else {
                None
            },
        },
        enabled,
    )
}

/// A secondary action (surface fill, hairline border).
pub fn secondary_button(ui: &mut egui::Ui, label: &str, enabled: bool) -> egui::Response {
    let p = theme::params();
    shelf_button(
        ui,
        label,
        theme::body(14.5, label),
        egui::vec2(96.0, p.button_height),
        egui::vec2(theme::SPACE_L, 9.0),
        p.button_radius,
        ButtonPaint {
            fill: p.card_fill,
            fill_hover: theme::HOVER,
            fill_press: theme::INSET,
            stroke: egui::Stroke::new(p.border_width, p.border),
            stroke_hover: egui::Stroke::new(1.0, theme::TAN),
            text: theme::INK,
            gradient_top: None,
        },
        enabled,
    )
}

/// The small inline variant (Copy, Use…).
pub fn small_button(ui: &mut egui::Ui, label: &str, enabled: bool) -> egui::Response {
    shelf_button(
        ui,
        label,
        theme::body(13.0, label),
        egui::vec2(52.0, 26.0),
        egui::vec2(10.0, 4.0),
        theme::RADIUS_CHIP,
        ButtonPaint {
            fill: theme::CARD,
            fill_hover: theme::HOVER,
            fill_press: theme::INSET,
            stroke: egui::Stroke::new(1.0, theme::BORDER),
            stroke_hover: egui::Stroke::new(1.0, theme::TAN),
            text: theme::INK,
            gradient_top: None,
        },
        enabled,
    )
}

/// The stop/destructive action: clay outline on surface — present
/// and unmistakable without leaving the Shelf palette.
pub fn danger_button(ui: &mut egui::Ui, label: &str, enabled: bool) -> egui::Response {
    let p = theme::params();
    shelf_button(
        ui,
        label,
        theme::strong(15.0, label).color(theme::CLAY),
        egui::vec2(132.0, p.button_height),
        egui::vec2(theme::SPACE_L, 9.0),
        p.button_radius,
        ButtonPaint {
            fill: p.card_fill,
            fill_hover: theme::CREAM,
            fill_press: theme::INSET,
            stroke: egui::Stroke::new(1.0, theme::CLAY),
            stroke_hover: egui::Stroke::new(1.5, theme::CLAY),
            text: theme::CLAY,
            gradient_top: None,
        },
        enabled,
    )
}

// ---------------------------------------------------------------------------
// Text fields — label above, surface fill, hairline border, clay
// focus ring, optional hint and error lines below.

/// The label that sits above a field.
pub fn field_label(ui: &mut egui::Ui, text: &str) {
    ui.label(theme::strong(13.5, text));
}

pub struct TextInputOpts {
    pub hint: Option<String>,
    pub password: bool,
    pub mono: bool,
    pub enabled: bool,
    pub width: f32,
}

impl Default for TextInputOpts {
    fn default() -> Self {
        TextInputOpts {
            hint: None,
            password: false,
            mono: false,
            enabled: true,
            width: 0.0, // 0 = take the available width
        }
    }
}

/// The framed input itself (pair with `field_label`, or use
/// `text_field` for the stacked whole). Returns the TextEdit
/// response; the clay focus ring is drawn from it.
pub fn text_input(
    ui: &mut egui::Ui,
    text: &mut String,
    opts: &TextInputOpts,
) -> egui::Response {
    let width = if opts.width > 0.0 {
        opts.width
    } else {
        ui.available_width()
    };
    let p = theme::params();
    let mut resp = None;
    egui::Frame::none()
        .fill(theme::FIELD)
        .stroke(egui::Stroke::new(p.border_width, p.border))
        .rounding(egui::Rounding::same(p.field_radius))
        .inner_margin(egui::Margin::symmetric(10.0, p.field_pad_y))
        .show(ui, |ui| {
            ui.set_width(width - 20.0);
            let mut edit = egui::TextEdit::singleline(text)
                .frame(false)
                .password(opts.password)
                .desired_width(width - 20.0);
            if let Some(hint) = &opts.hint {
                edit = edit.hint_text(hint.clone());
            }
            if opts.mono {
                edit = edit.font(egui::TextStyle::Monospace);
            }
            resp = Some(ui.add_enabled(opts.enabled, edit));
        });
    let resp = resp.expect("frame closure always runs");
    if resp.has_focus() {
        // The focus ring: clay, drawn over the hairline.
        ui.painter().rect_stroke(
            resp.rect.expand(1.0),
            egui::Rounding::same(p.field_radius),
            egui::Stroke::new(1.5, theme::CLAY),
        );
        ui.ctx().request_repaint();
    }
    resp
}

/// Label + input + optional hint + optional error, stacked.
pub fn text_field(
    ui: &mut egui::Ui,
    label: &str,
    text: &mut String,
    opts: &TextInputOpts,
    error: Option<&str>,
) -> egui::Response {
    field_label(ui, label);
    ui.add_space(2.0);
    let resp = text_input(ui, text, opts);
    if let Some(err) = error {
        ui.add_space(2.0);
        ui.label(theme::strong(12.5, err));
    }
    resp
}

/// A muted hint line under a field or row.
pub fn hint_line(ui: &mut egui::Ui, text: &str) {
    ui.label(theme::muted(12.5, text));
}

// ---------------------------------------------------------------------------
// StatusLine — state as wording: a strong state word + a muted
// explanation. No dots, no coloured words (Shelf rule).

pub fn status_line(ui: &mut egui::Ui, word: &str, detail: Option<&str>) {
    ui.horizontal(|ui| {
        ui.label(theme::strong(15.0, word));
        if let Some(d) = detail {
            ui.label(theme::muted(13.5, d));
        }
    });
}

// ---------------------------------------------------------------------------
// PinDisplay — the pairing PIN in mono digit boxes, like the
// Android app: one box per digit, a wider gap after the third.

pub fn pin_display(ui: &mut egui::Ui, pin: &str) {
    let p = theme::params();
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 6.0;
        for (i, ch) in pin.chars().enumerate() {
            if i == 3 {
                ui.add_space(theme::SPACE_S);
            }
            let shown = egui::Frame::none()
                .fill(p.pin_fill)
                .stroke(egui::Stroke::new(p.pin_stroke_width, p.pin_stroke))
                .rounding(egui::Rounding::same(theme::RADIUS_CHIP))
                .show(ui, |ui| {
                    ui.allocate_ui_with_layout(
                        egui::vec2(p.pin_w, p.pin_h),
                        Layout::centered_and_justified(egui::Direction::TopDown),
                        |ui| {
                            ui.label(theme::mono(26.0, ch.to_string()));
                        },
                    );
                });
            if p.pin_inset_line {
                // The Rich box's inset look: a faint dark line just
                // inside the top edge, as if the digit were pressed
                // into the surface.
                let rect = shown.response.rect;
                ui.painter().line_segment(
                    [
                        egui::pos2(rect.left() + 7.0, rect.top() + 1.5),
                        egui::pos2(rect.right() - 7.0, rect.top() + 1.5),
                    ],
                    egui::Stroke::new(
                        1.0,
                        egui::Color32::from_rgba_unmultiplied(0x1D, 0x14, 0x0D, 46),
                    ),
                );
            }
        }
    });
}

// ---------------------------------------------------------------------------
// QrPlate — the pairing QR on a true-white plate with a caption.

pub fn qr_plate(
    ui: &mut egui::Ui,
    texture: Option<&egui::TextureHandle>,
    caption: &str,
    mark: Option<&egui::TextureHandle>,
) {
    let p = theme::params();
    ui.vertical_centered(|ui| {
        egui::Frame::none()
            .fill(theme::QR_PAPER)
            .stroke(egui::Stroke::new(p.border_width, p.border))
            .rounding(egui::Rounding::same(p.card_radius))
            .inner_margin(egui::Margin::same(theme::SPACE_L))
            .show(ui, |ui| {
                match texture {
                    Some(tex) => {
                        ui.image(egui::load::SizedTexture::new(
                            tex.id(),
                            egui::vec2(216.0, 216.0),
                        ));
                    }
                    None => {
                        ui.allocate_ui_with_layout(
                            egui::vec2(216.0, 216.0),
                            Layout::centered_and_justified(egui::Direction::TopDown),
                            |ui| {
                                ui.label(
                                    theme::muted(
                                        13.0,
                                        "QR unavailable — use the address and PIN above.",
                                    ),
                                );
                            },
                        );
                    }
                }
                if p.qr_caption_mark {
                    // Rich: the shelf-bars mark centred under the
                    // code, inside the plate — the plate's caption
                    // area carries the brand, the text caption stays
                    // below the plate as in every variant.
                    if let Some(mark) = mark {
                        ui.add_space(theme::SPACE_S);
                        ui.vertical_centered(|ui| {
                            ui.image(egui::load::SizedTexture::new(
                                mark.id(),
                                egui::vec2(30.0, 30.0),
                            ));
                        });
                    }
                }
            });
        ui.add_space(theme::SPACE_S);
        ui.label(theme::muted(12.5, caption));
    });
}

// ---------------------------------------------------------------------------
// NoticeCard — inline info / outcome, the Shelf treatment the
// Android error card uses: surface ground, hairline border, a clay
// marker, ink text. Info and error share the treatment — wording
// carries the meaning, not colour.

pub fn notice_card(ui: &mut egui::Ui, headline: &str, body: Option<&str>) {
    let p = theme::params();
    egui::Frame::none()
        .fill(p.card_fill)
        .stroke(egui::Stroke::new(p.border_width, p.border))
        .rounding(egui::Rounding::same(theme::RADIUS_FIELD))
        .inner_margin(egui::Margin::symmetric(theme::SPACE_M, 10.0))
        .show(ui, |ui| {
            ui.horizontal_top(|ui| {
                // The clay marker: a small filled chip with "!".
                let (rect, _) = ui.allocate_exact_size(
                    egui::vec2(20.0, 20.0),
                    Sense::hover(),
                );
                ui.painter().rect_filled(
                    rect,
                    egui::Rounding::same(6.0),
                    theme::CLAY,
                );
                ui.painter().text(
                    rect.center(),
                    egui::Align2::CENTER_CENTER,
                    "!",
                    egui::FontId::new(13.0, theme::strong_family()),
                    theme::CREAM,
                );
                ui.vertical(|ui| {
                    ui.label(theme::strong(14.0, headline));
                    if let Some(b) = body {
                        ui.label(theme::muted(13.0, b));
                    }
                });
            });
        });
}

// ---------------------------------------------------------------------------
// ListRow — a full-width hoverable row inside a card. The caller
// fills the content; the row reports clicks (the whole row is the
// target, like a list item in the Android app).

pub fn list_row(
    ui: &mut egui::Ui,
    height: f32,
    add: impl FnOnce(&mut egui::Ui),
) -> egui::Response {
    let width = ui.available_width();
    let (rect, response) =
        ui.allocate_exact_size(egui::vec2(width, height), Sense::click());
    if response.hovered() {
        ui.painter()
            .rect_filled(rect, egui::Rounding::same(theme::RADIUS_CHIP), theme::HOVER);
    }
    let inner = rect.shrink2(egui::vec2(theme::SPACE_M, 0.0));
    ui.allocate_ui_at_rect(inner, |ui| {
        ui.with_layout(Layout::left_to_right(Align::Center), add);
    });
    response
}

/// A hairline divider between rows (also the header rule in the
/// Rich variant).
pub fn row_separator(ui: &mut egui::Ui) {
    let width = ui.available_width();
    let (rect, _) = ui.allocate_exact_size(egui::vec2(width, 1.0), Sense::hover());
    ui.painter()
        .rect_filled(rect, egui::Rounding::ZERO, theme::params().border);
}

// ---------------------------------------------------------------------------
// EmptyState — a quiet placeholder block: Fraunces title, muted
// body, optional action button.

/// Returns true when the optional action button was clicked.
pub fn empty_state(
    ui: &mut egui::Ui,
    title: &str,
    body: &str,
    action: Option<&str>,
) -> bool {
    let mut clicked = false;
    ui.vertical_centered(|ui| {
        ui.add_space(theme::SPACE_S);
        ui.label(theme::display(17.0, title));
        ui.add_space(2.0);
        ui.label(theme::muted(13.0, body));
        if let Some(label) = action {
            ui.add_space(theme::SPACE_S);
            clicked = secondary_button(ui, label, true).clicked();
        }
        ui.add_space(theme::SPACE_S);
    });
    clicked
}

// ---------------------------------------------------------------------------
// LogPane — audit lines in a mono inset well that sticks to the
// newest line.

pub fn log_pane(ui: &mut egui::Ui, lines: &[String], max_height: f32) {
    log_frame().show(ui, |ui| {
        egui::ScrollArea::vertical()
            .max_height(max_height)
            .stick_to_bottom(true)
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                for line in lines {
                    ui.label(theme::mono(12.0, line));
                }
            });
    });
}

// ---------------------------------------------------------------------------
// SegmentedControl — the Host | Connect switch: an inset track,
// the selected segment a solid ink pill with paper text.

pub fn segmented<T: Copy + PartialEq>(
    ui: &mut egui::Ui,
    current: &mut T,
    options: &[(T, &str)],
) -> bool {
    let mut changed = false;
    track_frame().show(ui, |ui| {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 2.0;
            for (value, label) in options {
                let selected = *current == *value;
                let (rect, resp) =
                    ui.allocate_exact_size(egui::vec2(118.0, 32.0), Sense::click());
                if selected {
                    ui.painter().rect_filled(
                        rect,
                        egui::Rounding::same(theme::RADIUS_CHIP),
                        theme::INK,
                    );
                } else if resp.hovered() {
                    ui.painter().rect_filled(
                        rect,
                        egui::Rounding::same(theme::RADIUS_CHIP),
                        theme::HOVER,
                    );
                }
                let text = if selected {
                    theme::strong(14.5, *label).color(theme::PAPER)
                } else {
                    theme::body(14.5, *label).color(theme::params().seg_text)
                };
                ui.allocate_ui_at_rect(rect, |ui| {
                    ui.with_layout(
                        Layout::centered_and_justified(egui::Direction::TopDown),
                        |ui| {
                            ui.label(text);
                        },
                    );
                });
                if resp.clicked() && !selected {
                    *current = *value;
                    changed = true;
                }
            }
        });
    });
    changed
}

// ---------------------------------------------------------------------------
// LogoMedallion — the shelf-bars mark in the AppShell header. In
// the Rich variant it sits on a card plate ringed in clay (the
// "medallion"); in every other variant it is the bare mark.

pub fn logo_medallion(ui: &mut egui::Ui, texture: &egui::TextureHandle, size: f32) {
    let p = theme::params();
    let (rect, _) = ui.allocate_exact_size(egui::vec2(size, size), Sense::hover());
    if p.medallion_ring {
        let plate = rect.expand(4.0);
        ui.painter()
            .rect_filled(plate, egui::Rounding::same(13.0), theme::CARD);
        ui.painter().rect_stroke(
            plate,
            egui::Rounding::same(13.0),
            egui::Stroke::new(2.0, theme::CLAY),
        );
    }
    ui.allocate_ui_at_rect(rect, |ui| {
        ui.image(egui::load::SizedTexture::new(texture.id(), egui::vec2(size, size)));
    });
}
