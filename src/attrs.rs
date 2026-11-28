//! Feature `attrs`: outer/inner attributes and `#[deser(...)]` meta lists.

use crate::*;

/// A parsed `#[path(...)]` attribute.
#[derive(Debug, Clone)]
pub struct Attribute {
    pub path: SharedStr,
    pub meta: Vec<MetaItem>,
    pub span: Span,
}

/// One `flag` or `key = value` entry inside an attribute.
#[derive(Debug, Clone)]
pub struct MetaItem {
    pub name: Ident,
    pub value: Option<TokenStream>,
    /// Span covering the whole entry (`flag`, `key = value` or `key(...)`),
    /// not only the key.  Joins the first and last token when the compiler
    /// supports it and falls back to the first token's span otherwise.
    pub span: Span,
}

impl MetaItem {
    /// The value as an unquoted string, if it is a string literal.
    pub fn value_str(&self) -> Option<SharedStr> {
        let raw = self.value.as_ref()?;
        let mut iter = raw.clone().into_iter();
        match iter.next()? {
            TokenTree::Literal(lit) => {
                let s = lit.to_string();
                Some(SharedStr::Owned(
                    s.strip_prefix('"')
                        .and_then(|s| s.strip_suffix('"'))
                        .unwrap_or(&s)
                        .to_string(),
                ))
            }
            _ => None,
        }
    }

    /// Like `value_str`, but also understands raw strings and escapes.
    pub fn unquoted(&self) -> Option<SharedStr> {
        unquote(self.value.as_ref()?)
    }

    /// The value as a decoded character, for forms like `short = 'o'`.
    pub fn as_char(&self) -> Option<char> {
        unquote_char(self.value.as_ref()?)
    }

    /// The value as a parenthesised, comma-separated list of string literals,
    /// for forms like `alias("a", "b")`.  Returns `None` unless every element
    /// is a string literal; a trailing comma is allowed.
    pub fn value_str_list(&self) -> Option<Vec<SharedStr>> {
        string_list_tokens(self.value.as_ref()?)
    }

    /// Span covering all tokens of this entry, not just the key.
    pub fn full_span(&self) -> Span {
        self.span
    }

    /// Syn-style alias of [`MetaItem::full_span`].
    ///
    /// Note: `error::Spanned::span` still reports the key's span for
    /// compatibility; use `Spanned::span(&item)` explicitly to get that.
    pub fn span(&self) -> Span {
        self.span
    }
}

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
            other => {
                out.push('\\');
                out.push(other);
                i += 1;
            }
        }
    }
    out
}

/// Unquote a string literal token stream: raw strings and common escapes are
/// handled, including `\xNN` and `\u{...}`; an unknown escape is preserved
/// verbatim.  Shared with `meta` for doc text and nested meta values; no
/// `expr` feature needed.
pub fn unquote(tokens: &TokenStream) -> Option<SharedStr> {
    let raw = tokens.to_string();
    if let Some(rest) = raw.strip_prefix('r') {
        let hashes = rest.chars().take_while(|c| *c == '#').count();
        let inner = &rest[hashes + 1..];
        let suffix = format!("\"{}", "#".repeat(hashes));
        if let Some(value) = inner.strip_suffix(&suffix) {
            return Some(SharedStr::Owned(value.to_string()));
        }
    }
    if raw.starts_with('"') && raw.ends_with('"') && raw.len() >= 2 {
        return Some(SharedStr::Owned(unescape(&raw[1..raw.len() - 1])));
    }
    None
}

/// Decode a character literal token stream such as `'o'`, `'\n'`, `'\x6F'`
/// or `'\u{1F600}'`.  Returns `None` for anything that is not exactly one
/// decoded character.
pub fn unquote_char(tokens: &TokenStream) -> Option<char> {
    let raw = tokens.to_string();
    let body = raw.strip_prefix('\'')?.strip_suffix('\'')?;
    if body.is_empty() {
        return None;
    }
    let decoded = unescape(body);
    let mut chars = decoded.chars();
    let ch = chars.next()?;
    chars.next().is_none().then_some(ch)
}

fn is_string_literal_text(text: &str) -> bool {
    text.starts_with('"') || text.starts_with("r\"") || text.starts_with("r#")
}

/// Decode a parenthesised (or bracketed) comma-separated list of string
/// literals into owned strings.  Nothing is coerced: a non-string element
/// makes the whole list fail, so callers get a structured result or `None`.
pub fn string_list_tokens(tokens: &TokenStream) -> Option<Vec<SharedStr>> {
    let mut iter = tokens.clone().into_iter();
    let group = match iter.next()? {
        TokenTree::Group(g)
            if matches!(g.delimiter(), Delimiter::Parenthesis | Delimiter::Bracket) =>
        {
            g
        }
        _ => return None,
    };
    if iter.next().is_some() {
        return None;
    }
    let inner: Vec<TokenTree> = group.stream().into_iter().collect();
    let parts = crate::split_commas(&inner);
    let mut out = Vec::new();
    for (index, part) in parts.iter().enumerate() {
        if part.is_empty() && index + 1 == parts.len() {
            continue; // trailing comma
        }
        if part.len() != 1 {
            return None;
        }
        let TokenTree::Literal(lit) = &part[0] else {
            return None;
        };
        let text = lit.to_string();
        if !is_string_literal_text(&text) {
            return None;
        }
        let mut stream = TokenStream::new();
        stream.extend(std::iter::once(TokenTree::Literal(lit.clone())));
        out.push(unquote(&stream).unwrap_or_else(|| SharedStr::Owned(text)));
    }
    Some(out)
}

/// Like [`crate::raw_until_comma`], but commas inside `|a, b|` closure
/// parameters do not end the value.  Used for meta values that may be
/// closures or lists of closures.
pub fn raw_until_comma_closure(input: &mut Input<'_>) -> TokenStream {
    let mut out = TokenStream::new();
    let mut angles = 0usize;
    // A leading `|` opens closure parameters; `||` closes them immediately.
    let mut closure_params = input.first().is_some_and(|tt| is_punct_tt(tt, '|'))
        && !input.get(1).is_some_and(|tt| is_punct_tt(tt, '|'));
    let mut used = 0;
    while let Some(tt) = input.first() {
        if let TokenTree::Punct(p) = tt {
            match p.as_char() {
                ',' if angles == 0 && !closure_params => break,
                '<' => angles += 1,
                '>' if angles > 0 => angles -= 1,
                '|' if closure_params && used > 0 => closure_params = false,
                _ => {}
            }
        }
        out.extend(std::iter::once(tt.clone()));
        *input = &input[1..];
        used += 1;
    }
    out
}

fn is_punct_tt(tt: &TokenTree, c: char) -> bool {
    matches!(tt, TokenTree::Punct(p) if p.as_char() == c)
}

/// Span covering every token in `tokens`, joining the ends when the compiler
/// supports it.  An empty slice yields `Span::call_site()`.
pub fn span_over(tokens: &[TokenTree]) -> Span {
    match (tokens.first(), tokens.last()) {
        (Some(first), Some(last)) => first
            .span()
            .join(last.span())
            .unwrap_or_else(|| first.span()),
        _ => Span::call_site(),
    }
}

/// Span covering the tokens consumed between `start` and `rest`.
pub fn consumed_span(start: &[TokenTree], rest: &[TokenTree]) -> Span {
    span_over(&start[..start.len().saturating_sub(rest.len())])
}

impl Attribute {
    /// True for `#[doc = "..."]` (including `///` comments).
    pub fn is_doc(&self) -> bool {
        self.path == "doc" && self.meta.first().is_some_and(|m| m.value.is_some())
    }

    /// The unquoted text of a `#[doc = "..."]` attribute.
    pub fn doc_text(&self) -> Option<SharedStr> {
        self.is_doc()
            .then(|| self.meta.first()?.unquoted())
            .flatten()
    }
}

/// Unquoted text of every `#[doc = "..."]` attribute, in source order.
pub fn doc_texts(attrs: &[Attribute]) -> Vec<SharedStr> {
    attrs.iter().filter_map(Attribute::doc_text).collect()
}

fn is_colon_colon(input: &[TokenTree]) -> bool {
    input.len() >= 2
        && matches!(&input[0], TokenTree::Punct(p) if p.as_char() == ':')
        && matches!(&input[1], TokenTree::Punct(p) if p.as_char() == ':')
}

/// Parse a comma-separated meta list (`rename = "x", skip, default`).
pub fn meta_list(input: &mut Input<'_>) -> PResult<Vec<MetaItem>> {
    let mut items = Vec::new();
    while !input.is_empty() {
        let start = *input;
        // Qualified keys are common in list-shaped attributes, e.g.
        // `#[derive(Debug, serde::Serialize)]`.  `MetaItem` keeps the final
        // segment as `name` (its frozen shape has no path field); the richer
        // `meta::NestedMeta` keeps the whole path plus raw tokens.
        if is_colon_colon(input) {
            *input = &input[2..];
        }
        let mut name = ident(input)?;
        while is_colon_colon(input) {
            *input = &input[2..];
            name = ident(input)?;
        }
        let value = if input
            .first()
            .is_some_and(|tt| matches!(tt, TokenTree::Punct(p) if p.as_char() == '='))
        {
            *input = &input[1..];
            Some(raw_until_comma_closure(input))
        } else if input.first().is_some_and(
            |tt| matches!(tt, TokenTree::Group(g) if g.delimiter() == Delimiter::Parenthesis),
        ) {
            // Nested meta like `bound(T: Clone)`: keep the group as the value.
            let mut out = TokenStream::new();
            out.extend(std::iter::once(input[0].clone()));
            *input = &input[1..];
            Some(out)
        } else {
            None
        };
        let span = consumed_span(start, input);
        items.push(MetaItem { name, value, span });
        if input
            .first()
            .is_some_and(|tt| matches!(tt, TokenTree::Punct(p) if p.as_char() == ','))
        {
            *input = &input[1..];
        } else if !input.is_empty() {
            return Err(ErrMode::Backtrack(SpanError::at(&*input, "`,")));
        }
    }
    Ok(items)
}

/// Parse all leading `#` attributes, leaving the rest of the input untouched.
pub fn attributes(input: &mut Input<'_>) -> PResult<Vec<Attribute>> {
    let mut attrs = Vec::new();
    loop {
        // `#` optionally followed by `!`
        let Some(TokenTree::Punct(hash)) = input.first() else {
            break;
        };
        if hash.as_char() != '#' {
            break;
        }
        let span = hash.span();
        *input = &input[1..];
        if input
            .first()
            .is_some_and(|tt| matches!(tt, TokenTree::Punct(p) if p.as_char() == '!'))
        {
            *input = &input[1..];
        }
        let group: Group = any
            .verify_map(|tt: TokenTree| match tt {
                TokenTree::Group(g) if g.delimiter() == Delimiter::Bracket => Some(g),
                _ => None,
            })
            .parse_next(input)?;
        let inner: Vec<TokenTree> = group.stream().into_iter().collect();
        let mut sub: Input<'_> = &inner;
        let meta_start = sub;
        // path: `deser`, `serde`, `my::path`
        let mut last = ident(&mut sub)?;
        let mut path = SharedStr::Owned(last.to_string());
        while sub.len() >= 2
            && matches!(&sub[0], TokenTree::Punct(p) if p.as_char() == ':')
            && matches!(&sub[1], TokenTree::Punct(p) if p.as_char() == ':')
        {
            sub = &sub[2..];
            path.to_mut().push_str("::");
            last = ident(&mut sub)?;
            path.to_mut().push_str(&last.to_string());
        }
        let meta = if sub.is_empty() {
            Vec::new()
        } else if matches!(&sub[0], TokenTree::Punct(p) if p.as_char() == '=') {
            // `#[doc = "..."]` or a qualified helper `#[serde::rename = "..."]`:
            // the last path segment is the meta key.
            sub = &sub[1..];
            let value = raw_until_comma_closure(&mut sub);
            vec![MetaItem {
                name: last,
                value: Some(value),
                span: consumed_span(meta_start, sub),
            }]
        } else if matches!(&sub[0], TokenTree::Group(g) if g.delimiter() == Delimiter::Parenthesis)
        {
            let g = match &sub[0] {
                TokenTree::Group(g) => g.clone(),
                _ => unreachable!(),
            };
            sub = &sub[1..];
            let inner2: Vec<TokenTree> = g.stream().into_iter().collect();
            let mut sub2: Input<'_> = &inner2;
            let items = meta_list(&mut sub2)?;
            if !sub2.is_empty() {
                return Err(ErrMode::Backtrack(SpanError::at(&sub2, "end of attribute")));
            }
            items
        } else {
            meta_list(&mut sub)?
        };
        if !sub.is_empty() {
            return Err(ErrMode::Backtrack(SpanError::at(&sub, "end of attribute")));
        }
        attrs.push(Attribute { path, meta, span });
    }
    Ok(attrs)
}

/// Parse just the inner tokens of a `#[deser(...)]` attribute — the entry
/// point needed to replace `attr.rs`'s `ParseNestedMeta` code.
pub fn deser_meta(input: TokenStream) -> PResult<Vec<MetaItem>> {
    parse_stream(input, meta_list)
}

/// The richer attribute/nested-meta API lives behind `meta` (which depends on
/// `attrs`); re-export it here so callers only need one module path.
#[cfg(feature = "meta")]
pub use crate::meta::{
    attr, attr_path, attr_with_helpers, attrs, attrs_with_helpers, parse_attr, parse_attrs,
    parse_nested_meta, Attr, AttrForm, AttrPath, AttrStyle, CfgAttr, MetaAtom, MetaValue,
    MetaValueCursor, MetaValueKind, NestedMeta, NestedMetaKind,
};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn deser_meta_items() {
        let attrs = deser_meta(
            "rename_all = \"camelCase\", tag = \"kind\", skip, as = adapters::Wrap<u32, u8>"
                .parse()
                .unwrap(),
        )
        .unwrap();
        assert_eq!(attrs.len(), 4);
        assert_eq!(attrs[0].value_str().as_deref(), Some("camelCase"));
        assert!(attrs[2].value.is_none());
        assert_eq!(
            attrs[3].value.as_ref().unwrap().to_string(),
            "adapters :: Wrap < u32 , u8 >"
        );
    }

    #[test]
    fn outer_attributes() {
        let tokens: TokenStream =
            "#[derive(Debug, Clone)] #[deser(rename = \"x\", default)] struct X;"
                .parse()
                .unwrap();
        let all: Vec<TokenTree> = tokens.into_iter().collect();
        let mut input: Input<'_> = &all;
        let attrs = attributes(&mut input).unwrap();
        assert_eq!(attrs.len(), 2);
        assert_eq!(attrs[0].path, "derive");
        assert_eq!(attrs[1].path, "deser");
        assert_eq!(attrs[1].meta[0].value_str().as_deref(), Some("x"));
        assert_eq!(input[0].to_string(), "struct");
    }

    #[test]
    fn doc_comments_extracted() {
        let tokens: TokenStream = "#[doc = \" first \"] #[doc = \"second\\nline\"] \
                                  #[doc = r#\"raw \\\" text\"#] struct X;"
            .parse()
            .unwrap();
        let all: Vec<TokenTree> = tokens.into_iter().collect();
        let mut input: Input<'_> = &all;
        let attrs = attributes(&mut input).unwrap();
        assert_eq!(attrs.len(), 3);
        assert!(attrs.iter().all(Attribute::is_doc));
        assert_eq!(attrs[0].doc_text().as_deref(), Some(" first "));
        assert_eq!(attrs[1].doc_text().as_deref(), Some("second\nline"));
        assert_eq!(attrs[2].doc_text().as_deref(), Some("raw \\\" text"));
        assert_eq!(
            doc_texts(&attrs),
            vec![" first ", "second\nline", "raw \\\" text"]
        );
        assert_eq!(input[0].to_string(), "struct");
    }

    #[test]
    fn unquote_handles_escapes_and_raw_strings() {
        assert_eq!(
            unquote(&"\"a\\nb\\t\\\\c\"".parse().unwrap()).as_deref(),
            Some("a\nb\t\\c")
        );
        assert_eq!(
            unquote(&"r#\"a\\nb\"#".parse().unwrap()).as_deref(),
            Some("a\\nb")
        );
        assert_eq!(unquote(&"42".parse().unwrap()), None);
        let items = deser_meta("rename = r##\"raw \\\" name\"##".parse().unwrap()).unwrap();
        assert_eq!(items[0].unquoted().as_deref(), Some("raw \\\" name"));
    }

    #[test]
    fn qualified_meta_list_entries() {
        let items = deser_meta(
            "Debug, serde::Serialize, ::a::b = \"x\", serde::de::Deserialize"
                .parse()
                .unwrap(),
        )
        .unwrap();
        assert_eq!(items.len(), 4);
        assert_eq!(items[1].name.to_string(), "Serialize");
        assert!(items[1].value.is_none());
        assert_eq!(items[2].name.to_string(), "b");
        assert_eq!(items[2].value_str().as_deref(), Some("x"));
        assert_eq!(items[3].name.to_string(), "Deserialize");
    }

    #[test]
    fn derive_list_with_qualified_paths() {
        let tokens: TokenStream =
            "#[derive(Debug, serde::Serialize, serde::Deserialize)] struct X;"
                .parse()
                .unwrap();
        let all: Vec<TokenTree> = tokens.into_iter().collect();
        let mut input: Input<'_> = &all;
        let attrs = attributes(&mut input).unwrap();
        assert_eq!(attrs.len(), 1);
        assert_eq!(attrs[0].path, "derive");
        assert_eq!(attrs[0].meta.len(), 3);
        assert_eq!(attrs[0].meta[1].name.to_string(), "Serialize");
        assert_eq!(attrs[0].meta[2].name.to_string(), "Deserialize");
        assert_eq!(input[0].to_string(), "struct");
    }

    #[test]
    fn qualified_attribute_with_value() {
        let tokens: TokenStream = "#[serde::rename = \"x\"] struct X;".parse().unwrap();
        let all: Vec<TokenTree> = tokens.into_iter().collect();
        let mut input: Input<'_> = &all;
        let attrs = attributes(&mut input).unwrap();
        assert_eq!(attrs.len(), 1);
        assert_eq!(attrs[0].path, "serde::rename");
        assert_eq!(attrs[0].meta.len(), 1);
        assert_eq!(attrs[0].meta[0].name.to_string(), "rename");
        assert_eq!(attrs[0].meta[0].value_str().as_deref(), Some("x"));
    }

    #[test]
    fn unquote_decodes_hex_and_unicode_escapes() {
        assert_eq!(
            unquote(&"\"a\\x41b\\u{42}c\"".parse().unwrap()).as_deref(),
            Some("aAbBc")
        );
        assert_eq!(
            unquote(&"\"\\u{1F600}\"".parse().unwrap()).as_deref(),
            Some("😀")
        );
        // Malformed escapes keep their original spelling.  Checked on the
        // decoder directly: Rust's lexer rejects these inside literals.
        assert_eq!(unescape(r"\xZZ \u{zz} \q"), "\\xZZ \\u{zz} \\q");
        // Raw strings are still left alone.
        assert_eq!(
            unquote(&"r#\"\\x41\\u{42}\"#".parse().unwrap()).as_deref(),
            Some("\\x41\\u{42}")
        );
        let items = deser_meta("default_missing = \"\\u{0}\"".parse().unwrap()).unwrap();
        assert_eq!(items[0].unquoted().as_deref(), Some("\0"));
    }

    #[test]
    fn meta_item_char_and_string_list_accessors() {
        let items = deser_meta(
            "short = 'o', newline = '\\n', unicode = '\\u{1F600}', alias(\"a\", \"b\\x21\"), alias_hidden(\"c\",), skip"
                .parse()
                .unwrap(),
        )
        .unwrap();
        assert_eq!(items[0].as_char(), Some('o'));
        assert_eq!(items[1].as_char(), Some('\n'));
        assert_eq!(items[2].as_char(), Some('😀'));
        assert_eq!(items[3].as_char(), None);
        assert_eq!(
            items[3].value_str_list(),
            Some(vec!["a".into(), "b!".into()])
        );
        assert_eq!(items[4].value_str_list(), Some(vec!["c".into()]));
        assert_eq!(items[5].value_str_list(), None);
        assert_eq!(items[5].as_char(), None);
        assert_eq!(items[4].value_str(), None);
    }

    #[test]
    fn meta_item_spans_cover_the_whole_entry() {
        let items = deser_meta("rename = \"x\", alias(\"a\"), skip".parse().unwrap()).unwrap();
        let span_key = |span: Span| format!("{span:?}");
        for item in &items {
            assert_eq!(span_key(item.span()), span_key(item.full_span()));
        }
        // A bare flag covers exactly its identifier.
        assert_eq!(span_key(items[2].span), span_key(items[2].name.span()));
        // `key = value` covers the value token too, when joining is supported.
        let value_span = items[0]
            .value
            .as_ref()
            .unwrap()
            .clone()
            .into_iter()
            .next()
            .unwrap()
            .span();
        let expected = items[0]
            .name
            .span()
            .join(value_span)
            .unwrap_or_else(|| items[0].name.span());
        assert_eq!(span_key(items[0].span), span_key(expected));
        let attrs: Vec<TokenTree> = "#[serde::rename = \"x\"] struct X;"
            .parse::<TokenStream>()
            .unwrap()
            .into_iter()
            .collect();
        let mut input: Input<'_> = &attrs;
        let parsed = attributes(&mut input).unwrap();
        let TokenTree::Group(bracket) = &attrs[1] else {
            panic!("expected attribute bracket group")
        };
        let inner: Vec<TokenTree> = bracket.stream().into_iter().collect();
        let value_span = parsed[0].meta[0]
            .value
            .as_ref()
            .unwrap()
            .clone()
            .into_iter()
            .next()
            .unwrap()
            .span();
        // The qualified item spans from `serde`, not only from `rename`.
        let expected = inner[0]
            .span()
            .join(value_span)
            .unwrap_or_else(|| inner[0].span());
        assert_eq!(span_key(parsed[0].meta[0].span), span_key(expected));
    }
}
