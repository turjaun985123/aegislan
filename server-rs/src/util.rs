//! Small shared helpers — ports of the C++ `safe_types.hpp` utilities.

use sha2::{Digest, Sha256};

/// Fail-closed CSPRNG: fill the whole buffer from the OS RNG; false on any
/// failure. There is deliberately no weaker fallback.
pub fn csprng_bytes(out: &mut [u8]) -> bool {
    getrandom::fill(out).is_ok()
}

/// Lowercase hex encoding (high nibble first).
pub fn bytes_to_hex(bytes: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut s = String::with_capacity(bytes.len() * 2);
    for &b in bytes {
        s.push(HEX[(b >> 4) as usize] as char);
        s.push(HEX[(b & 0x0f) as usize] as char);
    }
    s
}

/// SHA-256 over the input bytes, rendered as 64 lowercase hex chars.
pub fn sha256_hex(data: &[u8]) -> String {
    let mut h = Sha256::new();
    h.update(data);
    bytes_to_hex(&h.finalize())
}

/// RFC 4648 §5 base64url, no padding.
pub fn base64url_encode(data: &[u8]) -> String {
    const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";
    let mut out = String::with_capacity((data.len() + 2) / 3 * 4);
    for chunk in data.chunks(3) {
        let b0 = chunk[0] as u32;
        let b1 = *chunk.get(1).unwrap_or(&0) as u32;
        let b2 = *chunk.get(2).unwrap_or(&0) as u32;
        let n = (b0 << 16) | (b1 << 8) | b2;
        out.push(ALPHABET[(n >> 18) as usize & 63] as char);
        out.push(ALPHABET[(n >> 12) as usize & 63] as char);
        if chunk.len() > 1 {
            out.push(ALPHABET[(n >> 6) as usize & 63] as char);
        }
        if chunk.len() > 2 {
            out.push(ALPHABET[n as usize & 63] as char);
        }
    }
    out
}

/// Constant-time equality, mirroring the C++ `ct_equal`: iterates
/// max(len) bytes, missing bytes treated as 0, length difference folded in.
pub fn ct_equal(a: &[u8], b: &[u8]) -> bool {
    let mut diff: u8 = if a.len() != b.len() { 1 } else { 0 };
    let n = a.len().max(b.len());
    for i in 0..n {
        let ca = if i < a.len() { a[i] } else { 0 };
        let cb = if i < b.len() { b[i] } else { 0 };
        diff |= ca ^ cb;
    }
    diff == 0
}

/// JSON string escaping, mirroring the C++ `json_escape`: short forms for
/// \b \f \n \r \t, \u00xx (lowercase hex) for other bytes < 0x20, everything
/// else passed through unchanged.
pub fn json_escape(input: &str) -> String {
    let mut out = String::with_capacity(input.len() + 2);
    for &b in input.as_bytes() {
        match b {
            b'"' => out.push_str("\\\""),
            b'\\' => out.push_str("\\\\"),
            0x08 => out.push_str("\\b"),
            0x0c => out.push_str("\\f"),
            b'\n' => out.push_str("\\n"),
            b'\r' => out.push_str("\\r"),
            b'\t' => out.push_str("\\t"),
            0x00..=0x1f => {
                out.push_str(&format!("\\u{b:04x}"));
            }
            _ => out.push(b as char),
        }
    }
    out
}

/// Wrap a string as a quoted JSON string literal.
pub fn json_str(input: &str) -> String {
    let mut s = String::with_capacity(input.len() + 2);
    s.push('"');
    s.push_str(&json_escape(input));
    s.push('"');
    s
}

/// `sanitize_log_text`: truncate to max_len bytes, replace bytes < 0x20 or
/// == 0x7F with '?', append "..." if the input was truncated.
pub fn sanitize_log_text(input: &str, max_len: usize) -> String {
    let bytes = input.as_bytes();
    let truncated = bytes.len() > max_len;
    let take = if truncated { max_len } else { bytes.len() };
    let mut out = String::with_capacity(take + 3);
    for &b in &bytes[..take] {
        if b < 0x20 || b == 0x7f {
            out.push('?');
        } else {
            out.push(b as char);
        }
    }
    if truncated {
        out.push_str("...");
    }
    out
}

/// ASCII-only lowercase (only A-Z fold), like the C++ `to_lower_ascii`.
pub fn to_lower_ascii(s: &str) -> String {
    crate::config::to_lower_ascii(s)
}

/// trim_ascii: strip leading/trailing ' ', '\t', '\r', '\n'.
pub fn trim_ascii(s: &str) -> &str {
    s.trim_matches(|c| c == ' ' || c == '\t' || c == '\r' || c == '\n')
}

/// IMF-fixdate for the Date header, GMT.
pub fn http_date_now() -> String {
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    http_date(secs as i64)
}

pub fn http_date(epoch_secs: i64) -> String {
    const DAYS: [&str; 7] = ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"];
    const MONTHS: [&str; 12] = [
        "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
    ];
    let days = epoch_secs.div_euclid(86400);
    let secs_of_day = epoch_secs.rem_euclid(86400);
    let (hh, mm, ss) = (secs_of_day / 3600, (secs_of_day % 3600) / 60, secs_of_day % 60);
    // Civil-from-days (Howard Hinnant's algorithm).
    let z = days + 719468;
    let era = z.div_euclid(146097);
    let doe = z.rem_euclid(146097);
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = if m <= 2 { y + 1 } else { y };
    let weekday = (days + 4).rem_euclid(7) as usize; // 1970-01-01 was a Thursday
    format!(
        "{}, {:02} {} {} {:02}:{:02}:{:02} GMT",
        DAYS[weekday],
        d,
        MONTHS[(m - 1) as usize],
        year,
        hh,
        mm,
        ss
    )
}

/// Parse an IMF-fixdate (the only format the C++ If-Modified-Since path
/// needs to compare); returns epoch seconds or None.
pub fn parse_http_date(s: &str) -> Option<i64> {
    // Format: "Sun, 06 Nov 1994 08:49:37 GMT" — parse fixed positions after
    // the weekday prefix; be lenient like a date parser: split on spaces.
    let parts: Vec<&str> = s.split_whitespace().collect();
    if parts.len() != 6 {
        return None;
    }
    let day: i64 = parts[1].parse().ok()?;
    let month = match parts[2] {
        "Jan" => 1,
        "Feb" => 2,
        "Mar" => 3,
        "Apr" => 4,
        "May" => 5,
        "Jun" => 6,
        "Jul" => 7,
        "Aug" => 8,
        "Sep" => 9,
        "Oct" => 10,
        "Nov" => 11,
        "Dec" => 12,
        _ => return None,
    };
    let year: i64 = parts[3].parse().ok()?;
    let t: Vec<&str> = parts[4].split(':').collect();
    if t.len() != 3 {
        return None;
    }
    let (hh, mm, ss): (i64, i64, i64) = (t[0].parse().ok()?, t[1].parse().ok()?, t[2].parse().ok()?);
    // Days-from-civil (Hinnant).
    let y = if month <= 2 { year - 1 } else { year };
    let era = y.div_euclid(400);
    let yoe = y.rem_euclid(400);
    let mp = if month > 2 { month - 3 } else { month + 9 };
    let doy = (153 * mp + 2) / 5 + day - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146097 + doe - 719468;
    Some(days * 86400 + hh * 3600 + mm * 60 + ss)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hex_and_sha() {
        assert_eq!(bytes_to_hex(&[0xde, 0xad, 0x00, 0x0f]), "dead000f");
        assert_eq!(
            sha256_hex(b"abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
    }

    #[test]
    fn b64url() {
        assert_eq!(base64url_encode(&[0u8; 16]).len(), 22);
        assert_eq!(base64url_encode(b"hello"), "aGVsbG8");
    }

    #[test]
    fn ct_eq() {
        assert!(ct_equal(b"abc", b"abc"));
        assert!(!ct_equal(b"abc", b"abd"));
        assert!(!ct_equal(b"abc", b"abcd"));
        assert!(ct_equal(b"", b""));
    }

    #[test]
    fn dates() {
        assert_eq!(http_date(784111777), "Sun, 06 Nov 1994 08:49:37 GMT");
        assert_eq!(parse_http_date("Sun, 06 Nov 1994 08:49:37 GMT"), Some(784111777));
        assert_eq!(parse_http_date("garbage"), None);
    }

    #[test]
    fn sanitize() {
        assert_eq!(sanitize_log_text("a\nb\x7fc", 100), "a?b?c");
        assert_eq!(sanitize_log_text("abcdef", 3), "abc...");
    }
}
