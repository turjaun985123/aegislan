//! Shelf design language for the desktop GUI (v2.5.0): the same
//! tokens as the web UI and the Android app — warm paper ground,
//! charcoal ink, clay for actions only, and status carried by wording
//! and typography, never by coloured dots or coloured status words.
//!
//! Fonts are the app's own embedded TTFs (the exact files the Android
//! app ships in res/font, all SIL OFL): Fraunces for display text,
//! Instrument Sans for UI text, IBM Plex Mono for addresses and the
//! PIN, Hind Siliguri as the Bengali fallback in the proportional
//! stack. egui's bundled fonts stay in the definitions as a last
//! resort for glyphs none of the Shelf fonts cover.

use eframe::egui;
use eframe::egui::Color32;

pub const PAPER: Color32 = Color32::from_rgb(0xF6, 0xF0, 0xE4);
pub const CARD: Color32 = Color32::from_rgb(0xFF, 0xFD, 0xF8);
pub const INK: Color32 = Color32::from_rgb(0x1D, 0x14, 0x0D);
pub const MUTED: Color32 = Color32::from_rgb(0x7A, 0x6A, 0x58);
pub const CLAY: Color32 = Color32::from_rgb(0xA8, 0x4A, 0x12);
pub const CLAY_BRIGHT: Color32 = Color32::from_rgb(0xF0, 0x92, 0x4C);
pub const CREAM: Color32 = Color32::from_rgb(0xF7, 0xEB, 0xD8);
pub const TAN: Color32 = Color32::from_rgb(0xBF, 0xA2, 0x7C);
pub const PLANK: Color32 = Color32::from_rgb(0x7A, 0x4E, 0x24);
pub const BORDER: Color32 = Color32::from_rgb(0xE0, 0xD3, 0xBC);
pub const FIELD: Color32 = Color32::from_rgb(0xFF, 0xFE, 0xFA);
pub const HOVER: Color32 = Color32::from_rgb(0xEF, 0xE5, 0xCF);

// The Android app's embedded font files (same bytes the APK ships).
const FRAUNCES_600: &[u8] = include_bytes!("../../../android/app/src/main/res/font/fraunces_600.ttf");
const INSTRUMENT_400: &[u8] =
    include_bytes!("../../../android/app/src/main/res/font/instrument_sans_400.ttf");
const INSTRUMENT_600: &[u8] =
    include_bytes!("../../../android/app/src/main/res/font/instrument_sans_600.ttf");
const PLEX_MONO_400: &[u8] =
    include_bytes!("../../../android/app/src/main/res/font/ibm_plex_mono_400.ttf");
const HIND_400: &[u8] = include_bytes!("../../../android/app/src/main/res/font/hind_siliguri_400.ttf");

/// Named egui font family for Fraunces display text.
pub fn display_family() -> egui::FontFamily {
    egui::FontFamily::Name("display".into())
}

/// Named egui font family for semi-bold UI text (Instrument Sans 600).
pub fn strong_family() -> egui::FontFamily {
    egui::FontFamily::Name("strong".into())
}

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
pub fn apply(ctx: &egui::Context) {
    install_fonts(ctx);

    let mut visuals = egui::Visuals::light();
    visuals.panel_fill = PAPER;
    visuals.window_fill = PAPER;
    visuals.extreme_bg_color = FIELD;
    visuals.override_text_color = Some(INK);
    visuals.hyperlink_color = CLAY;
    visuals.selection.bg_fill = CLAY;
    visuals.selection.stroke = egui::Stroke::new(1.0, CREAM);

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
    style.spacing.item_spacing = egui::vec2(8.0, 8.0);
    style.spacing.button_padding = egui::vec2(14.0, 7.0);
    style
        .text_styles
        .insert(egui::TextStyle::Body, egui::FontId::proportional(15.0));
    style
        .text_styles
        .insert(egui::TextStyle::Button, egui::FontId::proportional(15.0));
    style.text_styles.insert(
        egui::TextStyle::Heading,
        egui::FontId::new(24.0, display_family()),
    );
    style
        .text_styles
        .insert(egui::TextStyle::Small, egui::FontId::proportional(12.5));
    ctx.set_style(style);
}

/// A Shelf card: cream-white fill, hairline border, soft corners.
pub fn card() -> egui::Frame {
    egui::Frame::none()
        .fill(CARD)
        .stroke(egui::Stroke::new(1.0, BORDER))
        .rounding(egui::Rounding::same(10.0))
        .inner_margin(egui::Margin::same(16.0))
}
