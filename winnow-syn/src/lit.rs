//! String-literal decoding shared by the attribute and expression layers.

use crate::SharedStr;
#[cfg(any(feature = "attrs", feature = "expr"))]
use crate::TokenStream;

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
                let hi = bytes.get(i + 1).and_then(|b| (*b as char).to_digit(16));
                let lo = bytes.get(i + 2).and_then(|b| (*b as char).to_digit(16));
                if let (Some(hi), Some(lo)) = (hi, lo) {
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
                        match (bytes[j] as char).to_digit(16) {
                            Some(digit) => {
                                value = value * 16 + digit;
                                digits += 1;
                                j += 1;
                            }
                            None => break,
                        }
                    }
                    if digits > 0 && bytes.get(j) == Some(&b'}') {
                        decoded = char::from_u32(value).map(|ch| (ch, j + 1));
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
        let hashes = rest.bytes().take_while(|&b| b == b'#').count();
        let inner = rest[hashes..].strip_prefix('"')?;
        let trailing = inner.bytes().rev().take_while(|&b| b == b'#').count();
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
    let (radix, rest) = match text.get(..2) {
        Some("0x") => (16, &text[2..]),
        Some("0o") => (8, &text[2..]),
        Some("0b") => (2, &text[2..]),
        _ => (10, text),
    };
    let bytes = rest.as_bytes();
    let mut end = 0;
    while end < bytes.len() && (bytes[end] == b'_' || (bytes[end] as char).is_digit(radix)) {
        end += 1;
    }
    let (digits, suffix) = rest.split_at(end);
    if !digits.bytes().any(|b| b != b'_') || is_float(radix, suffix) {
        return None;
    }
    let value = match small_base10(digits, radix) {
        Some(value) => value.to_string(),
        None => to_base10(
            digits.bytes().filter_map(|b| (b as char).to_digit(radix)),
            radix,
        ),
    };
    Some((value, suffix))
}

/// Whether a candidate integer literal's text after its digits makes it a float.
fn is_float(radix: u32, suffix: &str) -> bool {
    if suffix.starts_with('.') || suffix == "f32" || suffix == "f64" {
        return true;
    }
    let bytes = suffix.as_bytes();
    if radix != 10 || !matches!(bytes.first(), Some(b'e' | b'E')) {
        return false;
    }
    let after = &bytes[1..];
    let sign = usize::from(matches!(after.first(), Some(b'+' | b'-')));
    let exponent = &after[sign..];
    let mut start = 0;
    while exponent.get(start) == Some(&b'_') {
        start += 1;
    }
    matches!(exponent.get(start), Some(b) if b.is_ascii_digit())
}

/// The value of `digits`, while it fits in a `u64`.
fn small_base10(digits: &str, radix: u32) -> Option<u64> {
    let mut value: u64 = 0;
    for b in digits.bytes().filter(|&b| b != b'_') {
        value = value
            .checked_mul(radix as u64)?
            .checked_add((b as char).to_digit(radix)? as u64)?;
    }
    Some(value)
}

/// Converts digits of any radix and length to base 10.
fn to_base10(digits: impl Iterator<Item = u32>, radix: u32) -> String {
    // Least significant digit first.
    let mut base10 = vec![0];
    for mut carry in digits {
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
    base10
        .iter()
        .rev()
        .filter_map(|&digit| char::from_digit(digit, 10))
        .collect()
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
