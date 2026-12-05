//! Shelf design tokens for the desktop GUI — the single source of
//! every visual constant the GUI uses. Screens and components read
//! tokens from here; raw colour/size literals live nowhere else
//! (see docs/GUI-DESIGN.md for the rule and the component kit in
//! `widgets.rs` that consumes these tokens).
//!
//! The palette is the same Shelf language as the web UI and the
//! Android app: warm paper ground, charcoal ink, clay for actions
//! only, and status carried by wording and typography — never by
//! coloured dots or coloured status words.
//!
//! Fonts are the app's own embedded TTFs (the exact files the Android
//! app ships in res/font, all SIL OFL): Fraunces for display text,
//! Instrument Sans for UI text, IBM Plex Mono for addresses, PINs and
//! numbers, Hind Siliguri as the Bengali fallback in the proportional
//! stack. egui's bundled fonts stay in the definitions as a last
//! resort for glyphs none of the Shelf fonts cover.

use eframe::egui;
use eframe::egui::Color32;

// ---------------------------------------------------------------------------
// Palette

/// Page ground (warm paper).
pub const PAPER: Color32 = Color32::from_rgb(0xF6, 0xF0, 0xE4);
/// Card / raised surface.
pub const CARD: Color32 = Color32::from_rgb(0xFF, 0xFD, 0xF8);
/// Text-field surface.
pub const FIELD: Color32 = Color32::from_rgb(0xFF, 0xFE, 0xFA);
/// Inset surface (log pane, segmented track).
pub const INSET: Color32 = Color32::from_rgb(0xEF, 0xE7, 0xD3);
/// Primary ink.
pub const INK: Color32 = Color32::from_rgb(0x1D, 0x14, 0x0D);
/// Secondary ink (captions, hints, subtitles).
pub const MUTED: Color32 = Color32::from_rgb(0x7A, 0x6A, 0x58);
/// Hairline borders.
pub const BORDER: Color32 = Color32::from_rgb(0xE0, 0xD3, 0xBC);
/// Hover wash for rows and secondary buttons.
pub const HOVER: Color32 = Color32::from_rgb(0xEF, 0xE5, 0xCF);
/// The action colour — buttons and focus only, never status.
pub const CLAY: Color32 = Color32::from_rgb(0xA8, 0x4A, 0x12);
/// Clay, hover state.
pub const CLAY_HOVER: Color32 = Color32::from_rgb(0xB8, 0x56, 0x1B);
/// Clay, pressed state.
pub const CLAY_PRESS: Color32 = Color32::from_rgb(0x8F, 0x3D, 0x0D);
/// Bright clay — a logo spine colour, not a UI state.
pub const CLAY_BRIGHT: Color32 = Color32::from_rgb(0xF0, 0x92, 0x4C);
/// Cream (text on clay, logo spine).
pub const CREAM: Color32 = Color32::from_rgb(0xF7, 0xEB, 0xD8);
/// Tan (logo spine, strong hairlines).
pub const TAN: Color32 = Color32::from_rgb(0xBF, 0xA2, 0x7C);
/// Plank brown (logo shelf).
pub const PLANK: Color32 = Color32::from_rgb(0x7A, 0x4E, 0x24);
/// QR plate ground — true white so codes scan.
pub const QR_PAPER: Color32 = Color32::WHITE;

// ---------------------------------------------------------------------------
// Spacing scale (use these, never ad-hoc numbers, in screens)

pub const SPACE_XS: f32 = 4.0;
pub const SPACE_S: f32 = 8.0;
pub const SPACE_M: f32 = 12.0;
pub const SPACE_L: f32 = 16.0;
pub const SPACE_XL: f32 = 24.0;
pub const SPACE_XXL: f32 = 32.0;

// ---------------------------------------------------------------------------
// Radii

pub const RADIUS_CARD: f32 = 14.0;
pub const RADIUS_BUTTON: f32 = 10.0;
pub const RADIUS_FIELD: f32 = 10.0;
pub const RADIUS_CHIP: f32 = 8.0;

// ---------------------------------------------------------------------------
// Elevation

/// The one card shadow: a soft warm drop, barely there.
pub fn card_shadow() -> egui::Shadow {
    egui::Shadow {
        offset: egui::vec2(0.0, 2.0),
        blur: 10.0,
        spread: 0.0,
        color: Color32::from_rgba_unmultiplied(0x1D, 0x14, 0x0D, 24),
    }
}

// ---------------------------------------------------------------------------
// Typography roles (fonts are installed by `apply`)

/// Named egui font family for Fraunces display text.
pub fn display_family() -> egui::FontFamily {
    egui::FontFamily::Name("display".into())
}

/// Named egui font family for semi-bold UI text (Instrument Sans 600).
pub fn strong_family() -> egui::FontFamily {
    egui::FontFamily::Name("strong".into())
}

/// Fraunces display text (headings, server names, the wordmark).
pub fn display(size: f32, text: impl Into<String>) -> egui::RichText {
    egui::RichText::new(text.into())
        .family(display_family())
        .size(size)
        .color(INK)
}

/// Semi-bold UI text (labels, row titles, the status word).
pub fn strong(size: f32, text: impl Into<String>) -> egui::RichText {
    egui::RichText::new(text.into())
        .family(strong_family())
        .size(size)
        .color(INK)
}

/// Plain body text in ink.
pub fn body(size: f32, text: impl Into<String>) -> egui::RichText {
    egui::RichText::new(text.into()).size(size).color(INK)
}

/// Secondary text (captions, hints, subtitles).
pub fn muted(size: f32, text: impl Into<String>) -> egui::RichText {
    egui::RichText::new(text.into()).size(size).color(MUTED)
}

/// Monospace text (addresses, PINs, numbers, log lines).
pub fn mono(size: f32, text: impl Into<String>) -> egui::RichText {
    egui::RichText::new(text.into())
        .family(egui::FontFamily::Monospace)
        .size(size)
        .color(INK)
}

/// Text on a clay fill (primary-button labels).
pub fn on_clay(size: f32, text: impl Into<String>) -> egui::RichText {
    egui::RichText::new(text.into())
        .family(strong_family())
        .size(size)
        .color(CREAM)
}

// The Android app's embedded font files (same bytes the APK ships).
const FRAUNCES_600: &[u8] = include_bytes!("../../../android/app/src/main/res/font/fraunces_600.ttf");
const INSTRUMENT_400: &[u8] =
    include_bytes!("../../../android/app/src/main/res/font/instrument_sans_400.ttf");
const INSTRUMENT_600: &[u8] =
    include_bytes!("../../../android/app/src/main/res/font/instrument_sans_600.ttf");
const PLEX_MONO_400: &[u8] =
    include_bytes!("../../../android/app/src/main/res/font/ibm_plex_mono_400.ttf");
const HIND_400: &[u8] = include_bytes!("../../../android/app/src/main/res/font/hind_siliguri_400.ttf");

fn install_fonts(ctx: &egui::Context) {
    let mut fonts = egui::FontDefinitions::default();
    fonts.font_data.insert(
        "fraunces".to_owned(),
        egui::FontData::from_static(FRAUNCES_600).into(),
    );
    fonts.font_data.insert(
        "instrument".to_owned(),
        egui::FontData::from_static(INSTRUMENT_400).into(),
    );
    fonts.font_data.insert(
        "instrument600".to_owned(),
        egui::FontData::from_static(INSTRUMENT_600).into(),
    );
    fonts.font_data.insert(
        "plexmono".to_owned(),
        egui::FontData::from_static(PLEX_MONO_400).into(),
    );
    fonts.font_data.insert(
        "hind".to_owned(),
        egui::FontData::from_static(HIND_400).into(),
    );
    fonts.families.insert(
        display_family(),
        vec!["fraunces".to_owned(), "instrument".to_owned()],
    );
    fonts.families.insert(
        strong_family(),
        vec!["instrument600".to_owned(), "instrument".to_owned()],
    );
    // Proportional: Instrument Sans first, Hind Siliguri for Bengali,
    // egui's bundled fonts remain after them as a glyph fallback.
    let prop = fonts
        .families
        .entry(egui::FontFamily::Proportional)
        .or_default();
    prop.insert(0, "instrument".to_owned());
    prop.insert(1, "hind".to_owned());
    let mono = fonts
        .families
        .entry(egui::FontFamily::Monospace)
        .or_default();
    mono.insert(0, "plexmono".to_owned());
    ctx.set_fonts(fonts);
}

/// Apply the Shelf theme (fonts + visuals + spacing) to the context.
/// After this, stock egui widgets that remain (scroll areas,
/// separators) already speak Shelf; everything user-facing is drawn
/// by the components in `widgets.rs` on top of these tokens.
pub fn apply(ctx: &egui::Context) {
    install_fonts(ctx);

    let mut visuals = egui::Visuals::light();
    visuals.panel_fill = PAPER;
    visuals.window_fill = CARD;
    visuals.extreme_bg_color = FIELD;
    visuals.override_text_color = Some(INK);
    visuals.hyperlink_color = CLAY;
    visuals.selection.bg_fill = CLAY;
    visuals.selection.stroke = egui::Stroke::new(1.0, CREAM);
    visuals.window_rounding = egui::Rounding::same(RADIUS_CARD);
    visuals.menu_rounding = egui::Rounding::same(RADIUS_BUTTON);

    visuals.widgets.noninteractive.bg_fill = PAPER;
    visuals.widgets.noninteractive.weak_bg_fill = PAPER;
    visuals.widgets.noninteractive.bg_stroke = egui::Stroke::new(1.0, BORDER);
    visuals.widgets.noninteractive.fg_stroke = egui::Stroke::new(1.0, INK);

    visuals.widgets.inactive.bg_fill = CARD;
    visuals.widgets.inactive.weak_bg_fill = CARD;
    visuals.widgets.inactive.bg_stroke = egui::Stroke::new(1.0, BORDER);
    visuals.widgets.inactive.fg_stroke = egui::Stroke::new(1.0, INK);

    visuals.widgets.hovered.bg_fill = HOVER;
    visuals.widgets.hovered.weak_bg_fill = HOVER;
    visuals.widgets.hovered.bg_stroke = egui::Stroke::new(1.0, TAN);
    visuals.widgets.hovered.fg_stroke = egui::Stroke::new(1.0, INK);

    visuals.widgets.active.bg_fill = CREAM;
    visuals.widgets.active.weak_bg_fill = CREAM;
    visuals.widgets.active.bg_stroke = egui::Stroke::new(1.0, CLAY);
    visuals.widgets.active.fg_stroke = egui::Stroke::new(1.0, INK);

    ctx.set_visuals(visuals);

    let mut style = (*ctx.style()).clone();
    style.spacing.item_spacing = egui::vec2(SPACE_S, SPACE_S);
    style.spacing.button_padding = egui::vec2(SPACE_L, 9.0);
    style.spacing.window_margin = egui::Margin::same(SPACE_L);
    style.text_styles.insert(
        egui::TextStyle::Body,
        egui::FontId::proportional(15.0),
    );
    style.text_styles.insert(
        egui::TextStyle::Button,
        egui::FontId::proportional(15.0),
    );
    style.text_styles.insert(
        egui::TextStyle::Heading,
        egui::FontId::new(24.0, display_family()),
    );
    style.text_styles.insert(
        egui::TextStyle::Small,
        egui::FontId::proportional(12.5),
    );
    ctx.set_style(style);
}
