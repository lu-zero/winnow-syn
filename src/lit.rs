//! String-literal decoding shared by the attribute and expression layers.

use crate::{SharedStr, TokenStream};

/// Decode Rust escapes in the body of a string or character literal.
///
/// `\n`, `\r`, `\t`, `\0`, `\\`, `\"` and `\'` are decoded alongside `\xNN`
/// and `\u{...}`.  Unknown or malformed escapes are preserved verbatim, so
/// callers can still see the original spelling.
pub fn unescape(body: &str) -> String {
    let chars: Vec<char> = body.chars().collect();
    let mut out = String::new();
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        i += 1;
        // rustc reads a CRLF line ending as `\n`.
        if c == '\r' && chars.get(i) == Some(&'\n') {
            continue;
        }
        if c != '\\' {
            out.push(c);
            continue;
        }
        let Some(next) = chars.get(i).copied() else {
            out.push('\\');
            break;
        };
        match next {
            'n' => {
                out.push('\n');
                i += 1;
            }
            'r' => {
                out.push('\r');
                i += 1;
            }
            't' => {
                out.push('\t');
                i += 1;
            }
            '0' => {
                out.push('\0');
                i += 1;
            }
            '\\' => {
                out.push('\\');
                i += 1;
            }
            '"' => {
                out.push('"');
                i += 1;
            }
            '\'' => {
                out.push('\'');
                i += 1;
            }
            'x' => {
                let hi = chars.get(i + 1).and_then(|c| c.to_digit(16));
                let lo = chars.get(i + 2).and_then(|c| c.to_digit(16));
                if let (Some(hi), Some(lo)) = (hi, lo) {
                    let value = hi * 16 + lo;
                    out.push(char::from_u32(value).unwrap_or('\u{FFFD}'));
                    i += 3;
                } else {
                    // Leave the `x` for the next iteration: `\xZZ` stays verbatim.
                    out.push('\\');
                }
            }
            'u' => {
                let mut decoded = None;
                if chars.get(i + 1) == Some(&'{') {
                    let mut j = i + 2;
                    let mut value = 0u32;
                    let mut digits = 0;
                    while j < chars.len() && chars[j] != '}' && digits < 6 {
                        match chars[j].to_digit(16) {
                            Some(digit) => {
                                value = value * 16 + digit;
                                digits += 1;
                                j += 1;
                            }
                            None => break,
                        }
                    }
                    if digits > 0 && chars.get(j) == Some(&'}') {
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
            '\n' | '\r' => {
                while matches!(chars.get(i), Some(' ' | '\t' | '\n' | '\r')) {
                    i += 1;
                }
            }
            other => {
                out.push('\\');
                out.push(other);
                i += 1;
            }
        }
    }
    out
}

/// Unquote a string literal token stream: raw strings and escapes are
/// handled, and an unknown escape is preserved verbatim.
pub fn unquote(tokens: &TokenStream) -> Option<SharedStr> {
    unquote_text(&tokens.to_string())
}

pub(crate) fn unquote_text(raw: &str) -> Option<SharedStr> {
    if let Some(rest) = raw.strip_prefix('r') {
        let hashes = rest.chars().take_while(|c| *c == '#').count();
        let suffix = format!("\"{}", "#".repeat(hashes));
        let value = rest[hashes..].strip_prefix('"')?.strip_suffix(&suffix)?;
        return Some(SharedStr::Owned(value.to_string()));
    }
    let body = raw.strip_prefix('"')?.strip_suffix('"')?;
    Some(SharedStr::Owned(unescape(body)))
}

#[cfg(test)]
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
