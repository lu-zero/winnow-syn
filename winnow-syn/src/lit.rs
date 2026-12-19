//! String-literal decoding shared by the attribute and expression layers.

use crate::SharedStr;
#[cfg(any(feature = "attrs", feature = "expr"))]
use crate::TokenStream;

/// The value of an ASCII digit in `radix`, if it is one.
pub(crate) fn digit(b: u8, radix: u32) -> Option<u32> {
    let value = match b {
        b'0'..=b'9' => u32::from(b - b'0'),
        b'a'..=b'f' => u32::from(b - b'a') + 10,
        b'A'..=b'F' => u32::from(b - b'A') + 10,
        _ => return None,
    };
    if value < radix {
        Some(value)
    } else {
        None
    }
}

/// Decode Rust escapes in the body of a string or character literal.
///
/// `\n`, `\r`, `\t`, `\0`, `\\`, `\"` and `\'` are decoded alongside `\xNN`
/// and `\u{...}`.  Unknown or malformed escapes are preserved verbatim, so
/// callers can still see the original spelling.
pub fn unescape(body: &str) -> String {
    let bytes = body.as_bytes();
    let mut out = String::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        let b = bytes[i];
        i += 1;
        // rustc reads a CRLF line ending as `\n`.
        if b == b'\r' && bytes.get(i) == Some(&b'\n') {
            continue;
        }
        if b != b'\\' {
            // Copy the run of ordinary bytes. It ends on an ASCII byte, so it
            // holds whole characters.
            let start = i - 1;
            while i < bytes.len() && bytes[i] != b'\\' && bytes[i] != b'\r' {
                i += 1;
            }
            out.push_str(&body[start..i]);
            continue;
        }
        let Some(&next) = bytes.get(i) else {
            out.push('\\');
            break;
        };
        match next {
            b'n' => {
                out.push('\n');
                i += 1;
            }
            b'r' => {
                out.push('\r');
                i += 1;
            }
            b't' => {
                out.push('\t');
                i += 1;
            }
            b'0' => {
                out.push('\0');
                i += 1;
            }
            b'\\' => {
                out.push('\\');
                i += 1;
            }
            b'"' => {
                out.push('"');
                i += 1;
            }
            b'\'' => {
                out.push('\'');
                i += 1;
            }
            b'x' => {
                let hex = |offset: usize| -> Option<u32> {
                    bytes.get(i + offset).copied().and_then(|b| digit(b, 16))
                };
                if let (Some(hi), Some(lo)) = (hex(1), hex(2)) {
                    let value = hi * 16 + lo;
                    out.push(char::from_u32(value).unwrap_or('\u{FFFD}'));
                    i += 3;
                } else {
                    // Leave the `x` for the next iteration: `\xZZ` stays verbatim.
                    out.push('\\');
                }
            }
            b'u' => {
                let mut decoded = None;
                if bytes.get(i + 1) == Some(&b'{') {
                    let mut j = i + 2;
                    let mut value = 0u32;
                    let mut digits = 0;
                    while j < bytes.len() && bytes[j] != b'}' && digits < 6 {
                        match digit(bytes[j], 16) {
                            Some(digit) => {
                                value = value * 16 + digit;
                                digits += 1;
                                j += 1;
                            }
                            None => break,
                        }
                    }
                    if digits > 0 && bytes.get(j) == Some(&b'}') {
                        if let Some(ch) = char::from_u32(value) {
                            decoded = Some((ch, j + 1));
                        }
                    }
                }
                if let Some((ch, end)) = decoded {
                    out.push(ch);
                    i = end;
                } else {
                    // Leave the `u` for the next iteration: malformed
                    // `\u{...}` stays verbatim.
                    out.push('\\');
                }
            }
            // A line continuation also swallows the next line's indentation.
            b'\n' | b'\r' => {
                while matches!(bytes.get(i), Some(b' ' | b'\t' | b'\n' | b'\r')) {
                    i += 1;
                }
            }
            _ => {
                // Unknown escape: keep the `\`, and let the next iteration
                // copy the character.
                out.push('\\');
            }
        }
    }
    out
}

/// Unquote a string literal token stream: raw strings and escapes are
/// handled, and an unknown escape is preserved verbatim.
#[cfg(any(feature = "attrs", feature = "expr"))]
pub fn unquote(tokens: &TokenStream) -> Option<SharedStr> {
    unquote_text(&tokens.to_string())
}

pub(crate) fn unquote_text(raw: &str) -> Option<SharedStr> {
    if let Some(rest) = raw.strip_prefix('r') {
        let bytes = rest.as_bytes();
        let mut hashes = 0;
        while hashes < bytes.len() && bytes[hashes] == b'#' {
            hashes += 1;
        }
        let inner = rest[hashes..].strip_prefix('"')?;
        let inner_bytes = inner.as_bytes();
        let mut trailing = 0;
        while trailing < inner_bytes.len() && inner_bytes[inner_bytes.len() - 1 - trailing] == b'#'
        {
            trailing += 1;
        }
        if trailing != hashes {
            return None;
        }
        let value = inner[..inner.len() - hashes].strip_suffix('"')?;
        return Some(SharedStr::Owned(value.to_string()));
    }
    let body = raw.strip_prefix('"')?.strip_suffix('"')?;
    Some(SharedStr::Owned(unescape(body)))
}

/// Splits an integer literal into its base 10 digits and its suffix.
///
/// `None` for anything that is not an integer, a float among them.
pub(crate) fn split_int(text: &str) -> Option<(String, &str)> {
    let prefix = text.as_bytes();
    let (radix, rest) = if prefix.starts_with(b"0x") {
        (16, &text[2..])
    } else if prefix.starts_with(b"0o") {
        (8, &text[2..])
    } else if prefix.starts_with(b"0b") {
        (2, &text[2..])
    } else {
        (10, text)
    };
    let bytes = rest.as_bytes();
    let mut end = 0;
    while end < bytes.len() && (bytes[end] == b'_' || digit(bytes[end], radix).is_some()) {
        end += 1;
    }
    let (digits, suffix) = rest.split_at(end);
    let mut has_digit = false;
    for &b in digits.as_bytes() {
        if b != b'_' {
            has_digit = true;
            break;
        }
    }
    if !has_digit || is_float(radix, suffix) {
        return None;
    }
    let value = match small_base10(digits, radix) {
        Some(value) => value.to_string(),
        None => to_base10(digits.as_bytes(), radix),
    };
    Some((value, suffix))
}

/// Whether a candidate integer literal's text after its digits makes it a float.
fn is_float(radix: u32, suffix: &str) -> bool {
    if suffix.starts_with('.') || suffix == "f32" || suffix == "f64" {
        return true;
    }
    if radix != 10 {
        return false;
    }
    let bytes = suffix.as_bytes();
    if !matches!(bytes.first(), Some(b'e' | b'E')) {
        return false;
    }
    let mut i = 1;
    if matches!(bytes.get(i), Some(b'+' | b'-')) {
        i += 1;
    }
    while bytes.get(i) == Some(&b'_') {
        i += 1;
    }
    matches!(bytes.get(i), Some(b) if b.is_ascii_digit())
}

/// The value of `digits`, while it fits in a `u64`.
fn small_base10(digits: &str, radix: u32) -> Option<u64> {
    let mut value: u64 = 0;
    for &b in digits.as_bytes() {
        if b == b'_' {
            continue;
        }
        value = value
            .checked_mul(u64::from(radix))?
            .checked_add(u64::from(digit(b, radix)?))?;
    }
    Some(value)
}

/// Converts digits of any radix and length to base 10.
fn to_base10(digits: &[u8], radix: u32) -> String {
    // Least significant digit first.
    let mut base10 = vec![0];
    for &b in digits {
        if b == b'_' {
            continue;
        }
        let mut carry = match digit(b, radix) {
            Some(digit) => digit,
            None => continue,
        };
        for digit in &mut base10 {
            carry += *digit * radix;
            *digit = carry % 10;
            carry /= 10;
        }
        while carry > 0 {
            base10.push(carry % 10);
            carry /= 10;
        }
    }
    let mut out = String::with_capacity(base10.len());
    for &digit in base10.iter().rev() {
        out.push(char::from_digit(digit, 10).unwrap_or('0'));
    }
    out
}

#[cfg(all(test, any(feature = "attrs", feature = "expr")))]
mod tests {
    use super::*;

    #[test]
    fn unquote_rejects_identifiers_that_look_like_raw_strings() {
        for source in ["r", "r#type", "rename"] {
            assert_eq!(unquote(&source.parse().unwrap()), None, "{source}");
        }
    }

    #[test]
    fn unquote_joins_continued_lines() {
        let tokens = "\"a\\\n    b\"".parse().unwrap();
        assert_eq!(unquote(&tokens).as_deref(), Some("ab"));
        // A file with CRLF line endings.
        let tokens = "\"a\\\r\n    b\r\nc\"".parse().unwrap();
        assert_eq!(unquote(&tokens).as_deref(), Some("ab\nc"));
    }
}
