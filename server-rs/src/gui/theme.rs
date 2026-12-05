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

// Variant-only tones (design round 2 — see `Params` below). These
// are still the one definition of each colour; variants merely
// choose which tone a component reads.

/// Deeper inset — the Rich variant's log-pane ground.
pub const INSET_DEEP: Color32 = Color32::from_rgb(0xE7, 0xDC, 0xC2);
/// Paler inset — the Airy variant's segmented track.
pub const INSET_SOFT: Color32 = Color32::from_rgb(0xF3, 0xEC, 0xDB);
/// Card faded toward paper — the Airy variant's card fill.
pub const CARD_SOFT: Color32 = Color32::from_rgb(0xFB, 0xF7, 0xEC);
/// Softer hairline — the Airy variant's border.
pub const BORDER_SOFT: Color32 = Color32::from_rgb(0xEA, 0xE0, 0xCB);
/// Stronger hairline — the Bold variant's border.
pub const BORDER_STRONG: Color32 = Color32::from_rgb(0xC8, 0xAE, 0x7E);
/// Top of the Rich primary button's vertical gradient.
pub const CLAY_GRAD_TOP: Color32 = Color32::from_rgb(0xBC, 0x5A, 0x20);
/// The Rich primary button's deeper pressed shade.
pub const CLAY_PRESS_DEEP: Color32 = Color32::from_rgb(0x7C, 0x33, 0x0B);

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
// Design variants (round 2, 2026-12)
//
// The v2.6.0 look shipped as one fixed token set. For the round-2
// design review the GUI gained a runtime variant switch:
// `AEGISLAN_GUI_VARIANT` = `A` / `B` / `C` (or `rich` / `bold` /
// `airy`) selects a parameter set; anything else (or unset) is the
// shipped v2.6.0 look, `Current`. A variant is ONLY a different
// `Params` — different token values and layout parameters read by
// the same components in `widgets.rs`. Screens are never forked
// per variant, and the palette stays the approved Shelf language
// in every variant. The switch exists so the user can pick from
// real renders; it is not a user-facing setting.

/// Which design parameter set the GUI renders with.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Variant {
    /// The shipped v2.6.0 look (default).
    Current,
    /// A — "Shelf Rich": deeper craft on the current look.
    Rich,
    /// B — "Shelf Bold": inverted header band, stronger presence.
    Bold,
    /// C — "Shelf Airy": lighter, calmer, more whitespace.
    Airy,
}

impl Variant {
    /// Resolve the variant from `AEGISLAN_GUI_VARIANT`.
    pub fn detect() -> Variant {
        match std::env::var("AEGISLAN_GUI_VARIANT") {
            Ok(v) if v.eq_ignore_ascii_case("a") || v.eq_ignore_ascii_case("rich") => {
                Variant::Rich
            }
            Ok(v) if v.eq_ignore_ascii_case("b") || v.eq_ignore_ascii_case("bold") => {
                Variant::Bold
            }
            Ok(v) if v.eq_ignore_ascii_case("c") || v.eq_ignore_ascii_case("airy") => {
                Variant::Airy
            }
            _ => Variant::Current,
        }
    }

    /// Short human name (logs, docs).
    pub fn name(self) -> &'static str {
        match self {
            Variant::Current => "current",
            Variant::Rich => "rich",
            Variant::Bold => "bold",
            Variant::Airy => "airy",
        }
    }
}

/// Every token or layout parameter a variant is allowed to move.
/// The `Current` values reproduce the v2.6.0 constants exactly —
/// where a field's current value equals a palette/spacing constant
/// above, the constructor takes it from that constant so the two
/// can never drift apart.
pub struct Params {
    pub variant: Variant,
    // Surfaces
    pub card_fill: Color32,
    pub border: Color32,
    pub border_width: f32,
    pub card_radius: f32,
    pub card_padding: f32,
    pub card_highlight: bool,
    pub shadow_blur: f32,
    pub shadow_alpha: u8,
    pub shadow_offset_y: f32,
    pub log_fill: Color32,
    pub track_fill: Color32,
    // Header (AppShell)
    pub header_fill: Color32,
    pub header_title_color: Color32,
    pub header_sub_color: Color32,
    pub logo_size: f32,
    pub wordmark_size: f32,
    pub show_version: bool,
    pub medallion_ring: bool,
    pub header_rule: bool,
    pub header_pad_y: f32,
    // Type
    pub page_title_size: f32,
    pub body_size: f32,
    // Buttons and fields
    pub button_radius: f32,
    pub button_height: f32,
    pub button_gradient: bool,
    pub button_press_deep: bool,
    pub field_radius: f32,
    pub field_pad_y: f32,
    // PIN display
    pub pin_w: f32,
    pub pin_h: f32,
    pub pin_fill: Color32,
    pub pin_stroke: Color32,
    pub pin_stroke_width: f32,
    pub pin_inset_line: bool,
    // Layout rhythm
    pub section_gap: f32,
    pub page_margin_x: f32,
    // Component options
    pub section_rule: bool,
    pub qr_caption_mark: bool,
    pub seg_text: Color32,
}

impl Params {
    /// The parameter set for a variant. Each non-Current set starts
    /// from Current and moves only the parameters its description
    /// names, so the diff between variants is exactly this function.
    pub fn for_variant(variant: Variant) -> Params {
        let mut p = Params {
            variant,
            card_fill: CARD,
            border: BORDER,
            border_width: 1.0,
            card_radius: RADIUS_CARD,
            card_padding: SPACE_L,
            card_highlight: false,
            shadow_blur: 10.0,
            shadow_alpha: 24,
            shadow_offset_y: 2.0,
            log_fill: INSET,
            track_fill: INSET,
            header_fill: PAPER,
            header_title_color: INK,
            header_sub_color: MUTED,
            logo_size: 40.0,
            wordmark_size: 24.0,
            show_version: true,
            medallion_ring: false,
            header_rule: false,
            header_pad_y: SPACE_M,
            page_title_size: 26.0,
            body_size: 15.0,
            button_radius: RADIUS_BUTTON,
            button_height: 38.0,
            button_gradient: false,
            button_press_deep: false,
            field_radius: RADIUS_FIELD,
            field_pad_y: 8.0,
            pin_w: 38.0,
            pin_h: 50.0,
            pin_fill: FIELD,
            pin_stroke: BORDER,
            pin_stroke_width: 1.0,
            pin_inset_line: false,
            section_gap: SPACE_L,
            page_margin_x: SPACE_XL,
            section_rule: false,
            qr_caption_mark: false,
            seg_text: MUTED,
        };
        match variant {
            Variant::Current => {}
            Variant::Rich => {
                // Deeper craft: two-layer cards, gradient buttons,
                // inset PIN boxes, medallion header, looser rhythm.
                p.card_highlight = true;
                p.shadow_blur = 14.0;
                p.shadow_alpha = 32;
                p.shadow_offset_y = 3.0;
                p.card_padding = 20.0;
                p.log_fill = INSET_DEEP;
                p.medallion_ring = true;
                p.header_rule = true;
                p.logo_size = 44.0;
                p.wordmark_size = 30.0;
                p.header_pad_y = 14.0;
                p.button_gradient = true;
                p.button_press_deep = true;
                p.pin_h = 58.0;
                p.pin_fill = INSET;
                p.pin_inset_line = true;
                p.section_gap = SPACE_XL;
                p.section_rule = true;
                p.qr_caption_mark = true;
            }
            Variant::Bold => {
                // Stronger presence: ink header band, bigger type,
                // chunkier components, flat cards, strong hairlines.
                p.header_fill = INK;
                p.header_title_color = CLAY_BRIGHT;
                p.header_sub_color = CREAM;
                p.track_fill = PAPER;
                p.seg_text = INK;
                p.border = BORDER_STRONG;
                p.border_width = 1.5;
                p.shadow_blur = 0.0;
                p.shadow_alpha = 0;
                p.page_title_size = 28.0;
                p.body_size = 16.0;
                p.button_radius = 12.0;
                p.button_height = 44.0;
                p.field_radius = 12.0;
                p.field_pad_y = 11.0;
                p.logo_size = 44.0;
                p.wordmark_size = 27.0;
                p.pin_stroke = INK;
                p.pin_stroke_width = 1.5;
            }
            Variant::Airy => {
                // Lighter and calmer: whitespace, soft hairlines,
                // faded surfaces, a single quiet header row.
                p.card_fill = CARD_SOFT;
                p.border = BORDER_SOFT;
                p.log_fill = PAPER;
                p.track_fill = INSET_SOFT;
                p.shadow_blur = 8.0;
                p.shadow_alpha = 16;
                p.shadow_offset_y = 1.0;
                p.section_gap = SPACE_XXL;
                p.card_padding = SPACE_XL;
                p.page_margin_x = SPACE_XXL;
                p.page_title_size = 22.0;
                p.body_size = 14.5;
                p.button_height = 34.0;
                p.logo_size = 28.0;
                p.wordmark_size = 20.0;
                p.show_version = false;
                p.header_pad_y = SPACE_S;
            }
        }
        p
    }
}

/// The active parameter set (detected once, on first use).
pub fn params() -> &'static Params {
    static PARAMS: std::sync::OnceLock<Params> = std::sync::OnceLock::new();
    PARAMS.get_or_init(|| Params::for_variant(Variant::detect()))
}

/// The active variant.
pub fn variant() -> Variant {
    params().variant
}

// ---------------------------------------------------------------------------
// Elevation

/// The card shadow for the active variant: a soft warm drop,
/// barely there (flat — alpha 0 — in the Bold variant).
pub fn card_shadow() -> egui::Shadow {
    let p = params();
    egui::Shadow {
        offset: egui::vec2(0.0, p.shadow_offset_y),
        blur: p.shadow_blur,
        spread: 0.0,
        color: Color32::from_rgba_unmultiplied(0x1D, 0x14, 0x0D, p.shadow_alpha),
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

/// The AppShell wordmark: Fraunces, in the active variant's header
/// title colour (ink on paper; bright clay on the Bold ink band).
pub fn header_title(size: f32, text: impl Into<String>) -> egui::RichText {
    egui::RichText::new(text.into())
        .family(display_family())
        .size(size)
        .color(params().header_title_color)
}

/// The AppShell subtitle line, in the variant's header sub colour.
pub fn header_sub(size: f32, text: impl Into<String>) -> egui::RichText {
    egui::RichText::new(text.into())
        .size(size)
        .color(params().header_sub_color)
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
        egui::FontId::proportional(params().body_size),
    );
    style.text_styles.insert(
        egui::TextStyle::Button,
        egui::FontId::proportional(params().body_size),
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn current_params_reproduce_the_v2_6_0_constants() {
        let p = Params::for_variant(Variant::Current);
        assert_eq!(p.card_fill, CARD);
        assert_eq!(p.border, BORDER);
        assert_eq!(p.card_radius, RADIUS_CARD);
        assert_eq!(p.card_padding, SPACE_L);
        assert_eq!(p.section_gap, SPACE_L);
        assert_eq!(p.page_title_size, 26.0);
        assert_eq!(p.body_size, 15.0);
        assert_eq!(p.button_height, 38.0);
        assert_eq!(p.pin_h, 50.0);
        assert_eq!(p.header_fill, PAPER);
        assert!(!p.card_highlight && !p.button_gradient && !p.qr_caption_mark);
    }

    #[test]
    fn variants_move_only_their_named_parameters() {
        let rich = Params::for_variant(Variant::Rich);
        assert!(rich.card_highlight && rich.button_gradient && rich.qr_caption_mark);
        assert_eq!(rich.section_gap, SPACE_XL);
        assert_eq!(rich.pin_h, 58.0);
        assert_eq!(rich.header_fill, PAPER); // Rich keeps the paper header

        let bold = Params::for_variant(Variant::Bold);
        assert_eq!(bold.header_fill, INK);
        assert_eq!(bold.header_title_color, CLAY_BRIGHT);
        assert_eq!(bold.shadow_alpha, 0); // flat cards
        assert_eq!(bold.pin_stroke, INK);
        assert_eq!(bold.body_size, 16.0);

        let airy = Params::for_variant(Variant::Airy);
        assert_eq!(airy.section_gap, SPACE_XXL);
        assert_eq!(airy.card_padding, SPACE_XL);
        assert!(!airy.show_version);
        assert_eq!(airy.button_height, 34.0);
    }
}
