//! Procedural renderings of the shelf-bars mark (window icon) and of
//! the pairing QR code (an egui texture), both drawn from data the
//! server already owns: the logo geometry documented in
//! `docs/logo.svg` (the master vector) and the `qrcode`-backed module
//! matrix in `crate::qr`. No image files, no rasteriser dependency.

use crate::gui::theme;
use crate::qr::QrCode;
use eframe::egui;

/// The shelf-bars mark rasterised at `size` px from the master
/// logo's documented 64-grid geometry: ground #1D140D with 14-unit
/// corner radius; three book spines (clay, cream, tan) standing on
/// the plank. Shared by the window icon (64) and the header logo
/// texture (192) so the mark is identical everywhere.
fn render_mark_rgba(size: usize) -> Vec<u8> {
    let s = size;
    let k = s as f32 / 64.0;
    let mut rgba = vec![0u8; s * s * 4];
    let put = |rgba: &mut Vec<u8>, x: usize, y: usize, c: egui::Color32| {
        let i = (y * s + x) * 4;
        rgba[i] = c.r();
        rgba[i + 1] = c.g();
        rgba[i + 2] = c.b();
        rgba[i + 3] = c.a();
    };
    // Rounded-rect ground (radius 14 on the 64 grid).
    for y in 0..s {
        for x in 0..s {
            let (fx, fy) = ((x as f32 + 0.5) / k, (y as f32 + 0.5) / k);
            let cx = fx.clamp(14.0, 50.0);
            let cy = fy.clamp(14.0, 50.0);
            let d2 = (fx - cx) * (fx - cx) + (fy - cy) * (fy - cy);
            if d2 <= 14.0 * 14.0 {
                put(&mut rgba, x, y, theme::INK);
            }
        }
    }
    // One logo rect, in 64-grid units (books have a 1.92 corner radius
    // in the master; at icon sizes a square corner is indistinguishable).
    let rect = |rgba: &mut Vec<u8>, x0: f32, y0: f32, w: f32, h: f32, c: egui::Color32| {
        let xi = (x0 * k).round() as usize;
        let yi = (y0 * k).round() as usize;
        let xe = ((x0 + w) * k).round() as usize;
        let ye = ((y0 + h) * k).round() as usize;
        for y in yi..ye.min(s) {
            for x in xi..xe.min(s) {
                put(rgba, x, y, c);
            }
        }
    };
    rect(&mut rgba, 10.24, 17.92, 10.88, 33.28, theme::CLAY_BRIGHT);
    rect(&mut rgba, 23.68, 10.24, 10.88, 40.96, theme::CREAM);
    rect(&mut rgba, 37.12, 23.04, 10.88, 28.16, theme::TAN);
    rect(&mut rgba, 5.12, 51.20, 53.76, 5.76, theme::PLANK);
    rgba
}

/// The shelf-bars window icon (the mark at 64 px).
pub fn window_icon() -> egui::IconData {
    egui::IconData {
        rgba: render_mark_rgba(64),
        width: 64,
        height: 64,
    }
}

/// The shelf-bars mark as an egui image for the app header (the
/// mark at 192 px, shown small — crisp on hi-dpi).
pub fn logo_image() -> egui::ColorImage {
    egui::ColorImage::from_rgba_unmultiplied([192, 192], &render_mark_rgba(192))
}

/// Render a pairing payload as a crisp QR texture (ink modules on
/// white, 4-module quiet zone, nearest-neighbour scaling). `None`
/// when the payload cannot be encoded (the caller then falls back to
/// showing the bare URL + PIN, exactly like the terminal does).
pub fn qr_texture(ctx: &egui::Context, payload: &str) -> Option<egui::TextureHandle> {
    let code = QrCode::encode_text(payload)?;
    const QUIET: i32 = 4;
    const SCALE: usize = 6;
    let dim = (code.size() + QUIET * 2) as usize;
    let px = dim * SCALE;
    // RGBA bytes: ink modules in the Shelf ink colour, paper white.
    let mut rgba = Vec::with_capacity(px * px * 4);
    for y in 0..px {
        for x in 0..px {
            let mx = (x / SCALE) as i32 - QUIET;
            let my = (y / SCALE) as i32 - QUIET;
            if code.get(mx, my) {
                rgba.extend_from_slice(&[0x1D, 0x14, 0x0D, 0xFF]);
            } else {
                rgba.extend_from_slice(&[0xFF, 0xFF, 0xFF, 0xFF]);
            }
        }
    }
    let image = egui::ColorImage::from_rgba_unmultiplied([px, px], &rgba);
    Some(ctx.load_texture("aegislan-pair-qr", image, egui::TextureOptions::NEAREST))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn icon_has_logo_colours_and_transparent_corners() {
        let icon = window_icon();
        assert_eq!(icon.width, 64);
        assert_eq!(icon.height, 64);
        assert_eq!(icon.rgba.len(), 64 * 64 * 4);
        let px = |x: usize, y: usize| {
            let i = (y * 64 + x) * 4;
            (
                icon.rgba[i],
                icon.rgba[i + 1],
                icon.rgba[i + 2],
                icon.rgba[i + 3],
            )
        };
        // Corner: outside the rounded ground → fully transparent.
        assert_eq!(px(0, 0).3, 0);
        // Centre book is cream, left book is clay, ground is ink.
        assert_eq!(px(29, 30), (0xF7, 0xEB, 0xD8, 0xFF));
        assert_eq!(px(15, 30), (0xF0, 0x92, 0x4C, 0xFF));
        assert_eq!(px(60, 8), (0x1D, 0x14, 0x0D, 0xFF));
    }
}
