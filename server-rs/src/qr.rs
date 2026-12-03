//! QR encoding for the terminal printout and /api/qr.svg.
//!
//! The C++ server hand-rolls a byte-mode, EC-level-L encoder limited to
//! versions 1–6 (max payload 134 bytes). This port uses the `qrcode` crate
//! constrained to the same versions and EC level; the rendered terminal
//! and SVG formats replicate `qr.cpp` byte-for-byte given the module
//! matrix (matrix mask choice follows the standard penalty rules in the
//! crate; the payload carried is identical).

use qrcode::{Color, EcLevel, QrCode as LibQr, Version};

pub struct QrCode {
    code: LibQr,
    size: i32,
}

impl QrCode {
    pub fn encode_text(text: &str) -> Option<QrCode> {
        if text.is_empty() {
            return None;
        }
        for v in 1..=6i16 {
            if let Ok(code) = LibQr::with_version(text.as_bytes(), Version::Normal(v), EcLevel::L) {
                let size = code.width() as i32;
                return Some(QrCode { code, size });
            }
        }
        None
    }

    pub fn size(&self) -> i32 {
        self.size
    }

    pub fn get(&self, x: i32, y: i32) -> bool {
        if x < 0 || y < 0 || x >= self.size || y >= self.size {
            return false;
        }
        self.code[(x as usize, y as usize)] == Color::Dark
    }

    pub fn to_terminal_utf8(&self, ansi_color: bool, quiet_zone: i32) -> String {
        let mut out = String::new();
        let mut y = -quiet_zone;
        while y < self.size + quiet_zone {
            out.push_str("  ");
            if ansi_color {
                out.push_str("\x1b[30;107m");
            }
            let mut x = -quiet_zone;
            while x < self.size + quiet_zone {
                let top = self.get(x, y);
                let bottom = if y + 1 >= self.size + quiet_zone {
                    false
                } else {
                    self.get(x, y + 1)
                };
                let glyph = if ansi_color {
                    match (top, bottom) {
                        (true, true) => "█",
                        (true, false) => "▀",
                        (false, true) => "▄",
                        (false, false) => " ",
                    }
                } else {
                    match (top, bottom) {
                        (false, false) => "█",
                        (false, true) => "▀",
                        (true, false) => "▄",
                        (true, true) => " ",
                    }
                };
                out.push_str(glyph);
                x += 1;
            }
            if ansi_color {
                out.push_str("\x1b[0m");
            }
            out.push('\n');
            y += 2;
        }
        out
    }

    pub fn to_svg(&self, quiet_zone: i32) -> String {
        let dim = self.size + quiet_zone * 2;
        let mut out = String::new();
        out.push_str(&format!(
            "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 {dim} {dim}\" shape-rendering=\"crispEdges\"><rect width=\"100%\" height=\"100%\" fill=\"#ffffff\"/><path fill=\"#0b101b\" d=\""
        ));
        for y in 0..self.size {
            for x in 0..self.size {
                if self.get(x, y) {
                    out.push_str(&format!("M{},{}h1v1h-1z", x + quiet_zone, y + quiet_zone));
                }
            }
        }
        out.push_str("\"/></svg>");
        out
    }
}
