//! Grammar helpers over [`Tokens`], without the attribute API.
//!
//! A derive's attribute grammar is written with these: keys and values,
//! groups, and parsers for identifiers and literals.  The attribute and meta
//! types are in the `attrs` module.

use crate::tokens::advance;
use proc_macro2::{Ident, Literal, Spacing, Span, TokenStream, TokenTree};
use quote::ToTokens;
use winnow::prelude::*;
use winnow::stream::Stream;

use crate::lit::unescape;
use crate::tokens::{eat_path_sep, ident as token_ident, inside, Tokens, P};
use crate::{Delimiter, Result, SharedStr, SpanError};

/// A name that can be qualified: `skip`, `serde::rename` or `::a::b`.
#[derive(Debug, Clone)]
pub struct AttrPath {
    /// Whether it starts with `::`.
    pub leading_colon: bool,
    /// The names between the `::`s.
    pub segments: Vec<Ident>,
    /// The span of the first token.
    pub span: Span,
}

impl AttrPath {
    /// The name, if it is not qualified: `skip`, but not `foo::skip` or
    /// `::skip`.
    pub fn ident(&self) -> Option<&Ident> {
        match self.segments.as_slice() {
            [ident] if !self.leading_colon => Some(ident),
            _ => None,
        }
    }

    /// Whether this is exactly the unqualified `name`.
    ///
    /// A raw identifier matches its plain spelling: `r#on_error` is
    /// `on_error`, as syn normalizes it.
    pub fn is(&self, name: &str) -> bool {
        self.ident().is_some_and(|ident| {
            let written = ident.to_string();
            let written = written.strip_prefix("r#").unwrap_or(&written);
            let name = name.strip_prefix("r#").unwrap_or(name);
            written == name
        })
    }

    /// The first name, qualified or not.
    pub fn first(&self) -> Option<&Ident> {
        self.segments.first()
    }

    /// Every name, for code that has to check them all.
    pub fn idents(&self) -> Vec<Ident> {
        self.segments.clone()
    }
}

impl From<Ident> for AttrPath {
    fn from(ident: Ident) -> Self {
        Self {
            leading_colon: false,
            span: ident.span(),
            segments: vec![ident],
        }
    }
}

impl std::fmt::Display for AttrPath {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        for (index, segment) in self.segments.iter().enumerate() {
            if index > 0 || self.leading_colon {
                f.write_str("::")?;
            }
            write!(f, "{segment}")?;
        }
        Ok(())
    }
}

impl ToTokens for AttrPath {
    fn to_tokens(&self, tokens: &mut TokenStream) {
        for (index, segment) in self.segments.iter().enumerate() {
            if index > 0 || self.leading_colon {
                let span = segment.span();
                tokens.extend(quote::quote_spanned!(span=> ::));
            }
            segment.to_tokens(tokens);
        }
    }
}

/// `a::b::c`
pub(crate) fn segments(input: &mut Tokens<'_>) -> Result<Vec<Ident>> {
    let mut segments = vec![token_ident(input)?.clone()];
    while eat_path_sep(input) {
        segments.push(token_ident(input).map_err(SpanError::cut)?.clone());
    }
    Ok(segments)
}

/// A name that can be qualified, and can start with `::`.
pub(crate) fn name(input: &mut Tokens<'_>) -> Result<AttrPath> {
    let span = input.first().map_or_else(Span::call_site, TokenTree::span);
    Ok(AttrPath {
        leading_colon: eat_path_sep(input),
        segments: segments(input)?,
        span,
    })
}

/// An option's name in an attribute grammar, like `skip` or `xml::ns`.
pub fn key(input: &mut Tokens<'_>) -> Result<AttrPath> {
    name.context("an option").parse_next(input)
}

/// `= value`
pub fn eq<'t, T>(
    mut value: impl Parser<Tokens<'t>, T, SpanError>,
) -> impl Parser<Tokens<'t>, T, SpanError> {
    move |input: &mut Tokens<'t>| {
        match input.first() {
            Some(TokenTree::Punct(punct)) if punct.as_char() == '=' => advance(input),
            _ => return Err(SpanError::at(input, "`=`")),
        }
        value.parse_next(input)
    }
}

/// `(...)`, all of it read by `inner`.  Its tokens are not the attribute's, so `inner` cannot return slices of them.
pub fn parens<'t, T>(
    inner: impl FnMut(&mut Tokens<'_>) -> Result<T>,
) -> impl Parser<Tokens<'t>, T, SpanError> {
    inside(Delimiter::Parenthesis, "`)`", inner)
}

/// A string literal, with its token, decoded value, suffix and span.
#[derive(Debug, Clone)]
pub struct LitStr {
    token: Literal,
    value: SharedStr,
    suffix: SharedStr,
    span: Span,
}

impl LitStr {
    /// A new string literal token for `value`, at `span`.
    pub fn new(value: impl Into<SharedStr>, span: Span) -> Self {
        let value = value.into();
        let mut token = Literal::string(&value);
        token.set_span(span);
        Self {
            token,
            value,
            suffix: SharedStr::Borrowed(""),
            span,
        }
    }

    /// The token as written, raw or escaped.
    pub fn token(&self) -> &Literal {
        &self.token
    }

    /// The decoded value.
    pub fn value(&self) -> &str {
        &self.value
    }

    /// The suffix, empty without one.
    pub fn suffix(&self) -> &str {
        &self.suffix
    }

    /// The span of the literal.
    pub fn span(&self) -> Span {
        self.span
    }
}

impl ToTokens for LitStr {
    fn to_tokens(&self, tokens: &mut TokenStream) {
        self.token.to_tokens(tokens);
    }
}

/// A string literal, keeping its token, suffix and span.
pub fn lit_str_token(input: &mut Tokens<'_>) -> Result<LitStr> {
    let Some(TokenTree::Literal(literal)) = input.first() else {
        return Err(SpanError::at(input, "a string"));
    };
    let text = literal.to_string();
    let suffix = quoted_suffix(&text);
    let Some(value) = crate::lit::unquote_text(&text[..text.len() - suffix.len()]) else {
        return Err(SpanError::at(input, "a string"));
    };
    let lit = LitStr {
        token: literal.clone(),
        value,
        suffix: SharedStr::Owned(suffix.to_owned()),
        span: literal.span(),
    };
    advance(input);
    Ok(lit)
}

/// A string literal, raw or not, unescaped.
pub fn lit_str(input: &mut Tokens<'_>) -> Result<SharedStr> {
    Ok(lit_str_token(input)?.value)
}

/// A `{ ... }` group whose contents are all read by `inner`.
pub fn braces<'t, T>(
    inner: impl FnMut(&mut Tokens<'_>) -> Result<T>,
) -> impl Parser<Tokens<'t>, T, SpanError> {
    inside(Delimiter::Brace, "`}`", inner)
}

/// A `[ ... ]` group whose contents are all read by `inner`.
pub fn brackets<'t, T>(
    inner: impl FnMut(&mut Tokens<'_>) -> Result<T>,
) -> impl Parser<Tokens<'t>, T, SpanError> {
    inside(Delimiter::Bracket, "`]`", inner)
}

/// An identifier, keywords and `_` included.
pub fn any_ident(input: &mut Tokens<'_>) -> Result<Ident> {
    let Some(TokenTree::Ident(ident)) = input.first() else {
        return Err(SpanError::at(input, "an identifier"));
    };
    let ident = ident.clone();
    advance(input);
    Ok(ident)
}

/// An identifier that is not a keyword.
pub fn ident(input: &mut Tokens<'_>) -> Result<Ident> {
    let Some(TokenTree::Ident(ident)) = input.first() else {
        return Err(SpanError::at(input, "an identifier"));
    };
    if is_keyword(&ident.to_string()) {
        return Err(SpanError::at(input, "an identifier"));
    }
    let ident = ident.clone();
    advance(input);
    Ok(ident)
}

/// The strict and reserved keywords, and `_`.
fn is_keyword(name: &str) -> bool {
    // Sorted: one binary search instead of a comparison per keyword.
    const KEYWORDS: &[&str] = &[
        "Self", "_", "abstract", "as", "async", "await", "become", "box", "break", "const",
        "continue", "crate", "do", "dyn", "else", "enum", "extern", "false", "final", "fn", "for",
        "if", "impl", "in", "let", "loop", "macro", "match", "mod", "move", "mut", "override",
        "priv", "pub", "ref", "return", "self", "static", "struct", "super", "trait", "true",
        "try", "type", "typeof", "unsafe", "unsized", "use", "virtual", "where", "while", "yield",
    ];
    KEYWORDS.binary_search(&name).is_ok()
}

/// `true` or `false`.
pub fn lit_bool(input: &mut Tokens<'_>) -> Result<bool> {
    let value = match input.first() {
        Some(TokenTree::Ident(word)) if crate::ident_is(word, "true") => true,
        Some(TokenTree::Ident(word)) if crate::ident_is(word, "false") => false,
        _ => return Err(SpanError::at(input, "`true` or `false`")),
    };
    advance(input);
    Ok(value)
}

/// An integer literal: its token, base 10 digits and suffix.
#[derive(Debug, Clone)]
pub struct LitInt {
    token: Literal,
    digits: SharedStr,
    suffix: SharedStr,
}

impl LitInt {
    /// The token as written.
    pub fn token(&self) -> &Literal {
        &self.token
    }

    /// The span of the literal.
    pub fn span(&self) -> Span {
        self.token.span()
    }

    /// The suffix, empty without one: `u8` in `1u8`.
    pub fn suffix(&self) -> &str {
        &self.suffix
    }

    /// The value in base 10, without a suffix or underscores.
    pub fn base10_digits(&self) -> &str {
        &self.digits
    }

    /// The value, parsed as `T`.
    pub fn base10_parse<T: std::str::FromStr>(&self) -> std::result::Result<T, T::Err> {
        self.digits.parse()
    }
}

/// An integer literal, in any radix, with underscores and an optional suffix.
/// A float is not an integer, and a sign is not part of the literal: `-1` is
/// rejected, where syn's `LitInt` accepts it.
pub fn lit_int(input: &mut Tokens<'_>) -> Result<LitInt> {
    let Some(TokenTree::Literal(literal)) = input.first() else {
        return Err(SpanError::at(input, "an integer"));
    };
    let text = literal.to_string();
    let Some((digits, suffix)) = crate::lit::split_int(&text) else {
        return Err(SpanError::at(input, "an integer"));
    };
    let lit = LitInt {
        token: literal.clone(),
        digits: digits.into(),
        suffix: SharedStr::Owned(suffix.to_owned()),
    };
    advance(input);
    Ok(lit)
}

/// `item (, item)* ,?`, as the options in `#[arg(skip, name = "x",)]` are.  An element that fails
/// before the end of the input is an error, with the element's own message.
pub fn list<'t, T>(
    mut item: impl Parser<Tokens<'t>, T, SpanError>,
) -> impl Parser<Tokens<'t>, Vec<T>, SpanError> {
    move |input: &mut Tokens<'t>| {
        let mut items = Vec::new();
        list_loop(input, &mut |input| {
            items.push(item.parse_next(input)?);
            Ok(())
        })?;
        Ok(items)
    }
}

/// [`list`]'s loop, not generic, so that each grammar does not compile its own copy.
fn list_loop<'t>(
    input: &mut Tokens<'t>,
    item: &mut dyn FnMut(&mut Tokens<'t>) -> Result<()>,
) -> Result<()> {
    loop {
        if input.is_empty() {
            return Ok(());
        }
        item(input).map_err(SpanError::cut)?;
        if !matches!(input.first(), Some(TokenTree::Punct(punct)) if punct.as_char() == ',') {
            return Ok(());
        }
        advance(input);
    }
}

/// Decode a character literal token stream such as `'o'`, `'\n'`, `'\x6F'`
/// or `'\u{1F600}'`.  Returns `None` for anything that is not exactly one
/// decoded character.
pub fn unquote_char(tokens: &TokenStream) -> Option<char> {
    unquote_char_text(&tokens.to_string())
}

/// [`unquote_char`] on text that is already written out.
fn unquote_char_text(raw: &str) -> Option<char> {
    let body = raw.strip_prefix('\'')?.strip_suffix('\'')?;
    if body.is_empty() {
        return None;
    }
    let decoded = unescape(body);
    let mut chars = decoded.chars();
    let ch = chars.next()?;
    chars.next().is_none().then_some(ch)
}

/// The span of the first token, or the call site when there is none.
fn first_span(input: Tokens<'_>) -> Span {
    input.first().map_or_else(Span::call_site, TokenTree::span)
}

/// The identifier `text`, keywords and `_` included.
pub fn keyword<'t>(text: &'static str) -> impl Parser<Tokens<'t>, Ident, SpanError> {
    move |input: &mut Tokens<'t>| {
        let start = input.checkpoint();
        let word = any_ident(input)?;
        if crate::ident_is(&word, text) {
            Ok(word)
        } else {
            input.reset(&start);
            Err(SpanError::at(input, "token"))
        }
    }
}

/// The punctuation `text`, returning the span of all of it. Every character
/// but the last must be `Joint`, so `. .` is not `..`; a mismatch consumes
/// nothing.
pub fn punct<'t>(text: &'static str) -> impl Parser<Tokens<'t>, Span, SpanError> + Clone {
    move |input: &mut Tokens<'t>| {
        let mut rest = input.clone();
        let count = text.chars().count();
        let mut first: Option<Span> = None;
        let mut last = Span::call_site();
        for (i, ch) in text.chars().enumerate() {
            let punct = match P(ch).parse_next(&mut rest) {
                Ok(punct) => punct,
                Err(_) => {
                    let span = first.unwrap_or_else(|| first_span(input.clone()));
                    return Err(SpanError::new_owned(span, format!("expected `{text}`")));
                }
            };
            if i + 1 < count && punct.spacing() != Spacing::Joint {
                let span = first.unwrap_or_else(|| punct.span());
                return Err(SpanError::new_owned(span, format!("expected `{text}`")));
            }
            first.get_or_insert(punct.span());
            last = punct.span();
        }
        *input = rest;
        Ok(first.map_or_else(Span::call_site, |first| first.join(last).unwrap_or(first)))
    }
}

/// A lifetime: `'a`.
#[derive(Debug, Clone)]
pub struct Lifetime {
    /// The `'`.
    pub apostrophe: Span,
    /// The name, without the `'`.
    pub ident: Ident,
}

/// A lifetime. The name can be `'static` or `'_`; other keywords are errors.
pub fn lifetime(input: &mut Tokens<'_>) -> Result<Lifetime> {
    let mut rest = input.clone();
    let apostrophe = match rest.first() {
        Some(TokenTree::Punct(punct))
            if punct.as_char() == '\'' && punct.spacing() == Spacing::Joint =>
        {
            punct.span()
        }
        _ => return Err(SpanError::new(first_span(input.clone()), "a lifetime")),
    };
    advance(&mut rest);
    let ident = match rest.first() {
        Some(TokenTree::Ident(ident)) => ident.clone(),
        _ => {
            return Err(SpanError::at(&rest, "an identifier")
                .or_at(first_span(input.clone()))
                .cut())
        }
    };
    advance(&mut rest);
    let name = ident.to_string();
    if is_keyword(&name) && name != "static" && name != "_" {
        return Err(SpanError::new_owned(
            ident.span(),
            format!("unexpected keyword lifetime `'{name}`"),
        )
        .cut());
    }
    *input = rest;
    Ok(Lifetime { apostrophe, ident })
}

/// A character literal, decoded.
pub fn lit_char(input: &mut Tokens<'_>) -> Result<char> {
    let Some(TokenTree::Literal(literal)) = input.first() else {
        return Err(SpanError::at(input, "a character"));
    };
    let text = literal.to_string();
    let Some(ch) = unquote_char_text(&text) else {
        return Err(SpanError::at(input, "a character"));
    };
    advance(input);
    Ok(ch)
}

/// A literal, or `true`/`false`, by kind.
#[derive(Debug, Clone)]
pub enum Lit {
    /// A string literal, decoded.
    Str {
        /// The token as written.
        token: Literal,
        /// The decoded text.
        value: SharedStr,
        /// The suffix, empty without one.
        suffix: SharedStr,
        /// The span of the literal.
        span: Span,
    },
    /// A character literal, decoded.
    Char {
        /// The token as written.
        token: Literal,
        /// The decoded character.
        value: char,
        /// The suffix, empty without one.
        suffix: SharedStr,
        /// The span of the literal.
        span: Span,
    },
    /// An integer literal.
    Int(LitInt),
    /// `true` or `false`.
    Bool {
        /// The value.
        value: bool,
        /// The span of the word.
        span: Span,
    },
    /// Any other literal: a float, a byte string, ...
    Other {
        /// The token as written.
        token: Literal,
        /// The suffix, empty without one.
        suffix: SharedStr,
    },
}

impl Lit {
    /// The span of the literal.
    pub fn span(&self) -> Span {
        match self {
            Lit::Str { span, .. } | Lit::Char { span, .. } | Lit::Bool { span, .. } => *span,
            Lit::Int(int) => int.span(),
            Lit::Other { token, .. } => token.span(),
        }
    }

    /// The suffix after the literal, empty without one.
    pub fn suffix(&self) -> &str {
        match self {
            Lit::Str { suffix, .. } | Lit::Char { suffix, .. } | Lit::Other { suffix, .. } => {
                suffix
            }
            Lit::Int(int) => int.suffix(),
            Lit::Bool { .. } => "",
        }
    }
}

impl ToTokens for LitInt {
    fn to_tokens(&self, tokens: &mut TokenStream) {
        self.token.to_tokens(tokens);
    }
}

impl ToTokens for Lit {
    fn to_tokens(&self, tokens: &mut TokenStream) {
        match self {
            Lit::Str { token, .. } | Lit::Char { token, .. } | Lit::Other { token, .. } => {
                token.to_tokens(tokens)
            }
            Lit::Int(int) => int.to_tokens(tokens),
            Lit::Bool { value, span } => {
                Ident::new(if *value { "true" } else { "false" }, *span).to_tokens(tokens)
            }
        }
    }
}

/// Any literal, or `true`/`false`. A leading `-` is not part of a literal and
/// is rejected, where syn's `Lit` accepts it.
pub fn lit(input: &mut Tokens<'_>) -> Result<Lit> {
    let lit = match input.first() {
        Some(TokenTree::Ident(word)) if crate::ident_is(word, "true") => Lit::Bool {
            value: true,
            span: word.span(),
        },
        Some(TokenTree::Ident(word)) if crate::ident_is(word, "false") => Lit::Bool {
            value: false,
            span: word.span(),
        },
        Some(TokenTree::Literal(literal)) => match literal_lit(literal) {
            Some(lit) => lit,
            None => return Err(SpanError::at(input, "a literal")),
        },
        _ => return Err(SpanError::at(input, "a literal")),
    };
    advance(input);
    Ok(lit)
}

fn literal_lit(literal: &Literal) -> Option<Lit> {
    let text = literal.to_string();
    if let Some((digits, suffix)) = crate::lit::split_int(&text) {
        return Some(Lit::Int(LitInt {
            token: literal.clone(),
            digits: digits.into(),
            suffix: SharedStr::Owned(suffix.to_owned()),
        }));
    }
    if let Some(value) = unquote_char_text(&text) {
        return Some(Lit::Char {
            token: literal.clone(),
            value,
            suffix: SharedStr::Owned(quoted_suffix(&text).to_owned()),
            span: literal.span(),
        });
    }
    if let Some(value) = crate::lit::unquote_text(&text) {
        return Some(Lit::Str {
            token: literal.clone(),
            value,
            suffix: SharedStr::Owned(quoted_suffix(&text).to_owned()),
            span: literal.span(),
        });
    }
    Some(Lit::Other {
        token: literal.clone(),
        suffix: SharedStr::Owned(lit_suffix(&text).to_owned()),
    })
}

/// The text after the closing quote and any raw hashes.
fn quoted_suffix(text: &str) -> &str {
    let bytes = text.as_bytes();
    let mut close = bytes.len();
    while close > 0 && !matches!(bytes[close - 1], b'"' | b'\'') {
        close -= 1;
    }
    if close == 0 {
        return "";
    }
    let mut end = close;
    while bytes.get(end) == Some(&b'#') {
        end += 1;
    }
    &text[end..]
}

/// The suffix of a numeric literal, after its digits, fraction and exponent.
fn numeric_suffix(text: &str) -> &str {
    let prefix = text.as_bytes();
    let (radix, rest, offset) = if prefix.starts_with(b"0x") {
        (16, &text[2..], 2)
    } else if prefix.starts_with(b"0o") {
        (8, &text[2..], 2)
    } else if prefix.starts_with(b"0b") {
        (2, &text[2..], 2)
    } else {
        (10, text, 0)
    };
    let bytes = rest.as_bytes();
    let mut end = 0;
    while end < bytes.len()
        && (bytes[end] == b'_' || crate::lit::digit(bytes[end], radix).is_some())
    {
        end += 1;
    }
    if radix == 10 {
        if bytes.get(end) == Some(&b'.') {
            let after = &bytes[end + 1..];
            let mut digits = 0;
            while digits < after.len() && (after[digits] == b'_' || after[digits].is_ascii_digit())
            {
                digits += 1;
            }
            end += 1 + digits;
        }
        if matches!(bytes.get(end), Some(b'e' | b'E')) {
            let after = &bytes[end + 1..];
            let sign = usize::from(matches!(after.first(), Some(b'+' | b'-')));
            let exponent = &after[sign..];
            let mut digits = 0;
            while digits < exponent.len()
                && (exponent[digits] == b'_' || exponent[digits].is_ascii_digit())
            {
                digits += 1;
            }
            if digits > 0 {
                end += 1 + sign + digits;
            }
        }
    }
    &text[offset + end..]
}

fn lit_suffix(text: &str) -> &str {
    if text.as_bytes().first().is_some_and(u8::is_ascii_digit) {
        numeric_suffix(text)
    } else {
        quoted_suffix(text)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::token_vec;
    use winnow::combinator::{alt, opt};

    fn tokens(text: &str) -> Vec<TokenTree> {
        token_vec(text.parse().unwrap())
    }

    #[test]
    fn attr_paths_match_raw_identifiers_by_name() {
        let raw = AttrPath::from(Ident::new_raw("on_error", Span::call_site()));
        assert!(raw.is("on_error"));
        assert!(raw.is("r#on_error"));
        let plain = AttrPath::from(Ident::new("on_error", Span::call_site()));
        assert!(plain.is("on_error"));
        assert!(plain.is("r#on_error"));
        assert!(!plain.is("error"));
    }

    #[test]
    fn keyword_matches_whole_words() {
        let toks = tokens("pub type");
        let mut input = Tokens::new(&toks);
        assert!(keyword("pub").parse_next(&mut input).is_ok());
        assert!(keyword("pub").parse_next(&mut input).is_err());
        assert!(keyword("type").parse_next(&mut input).is_ok());
        let toks = tokens("_");
        assert!(keyword("_").parse_next(&mut Tokens::new(&toks)).is_ok());
    }

    #[test]
    fn punct_checks_spacing_like_syn() {
        for (text, wanted) in [
            ("..=", "..="),
            ("..", ".."),
            (". .", ".."),
            (".=.", ".."),
            ("::", "::"),
        ] {
            let toks = tokens(text);
            let ours = punct(wanted).parse_next(&mut Tokens::new(&toks)).is_ok();
            let theirs = match wanted {
                "..=" => syn::parse_str::<syn::Token![..=]>(text).is_ok(),
                ".." => syn::parse_str::<syn::Token![..]>(text).is_ok(),
                "::" => syn::parse_str::<syn::Token![::]>(text).is_ok(),
                _ => unreachable!(),
            };
            assert_eq!(ours, theirs, "{text} as {wanted}");
        }
    }

    #[test]
    fn punct_backtracks() {
        let toks = tokens(".. 1");
        let mut input = Tokens::new(&toks);
        assert!(opt(punct("::")).parse_next(&mut input).unwrap().is_none());
        assert_eq!(input.len(), toks.len());
        let included = alt((punct("..=").map(|_| true), punct("..").map(|_| false)))
            .parse_next(&mut input)
            .unwrap();
        assert!(!included);
    }

    #[test]
    fn lifetime_matches_syn() {
        for text in ["'a", "'static", "'_", "'fn", "a"] {
            let toks = tokens(text);
            let ours = lifetime(&mut Tokens::new(&toks))
                .ok()
                .map(|lifetime| lifetime.ident.to_string());
            let theirs = syn::parse_str::<syn::Lifetime>(text)
                .ok()
                .map(|lifetime| lifetime.ident.to_string());
            assert_eq!(ours, theirs, "{text}");
        }
    }

    #[test]
    fn lit_str_keeps_its_suffix() {
        for text in ["\"a\"", "r#\"a\"#", "\"a\"sfx", "r\"a\"suffix", "1u8"] {
            let toks = tokens(text);
            let ours = lit_str(&mut Tokens::new(&toks)).ok();
            let theirs = syn::parse_str::<syn::LitStr>(text)
                .ok()
                .map(|lit| lit.value());
            assert_eq!(ours.as_deref(), theirs.as_deref(), "{text}");
        }
    }

    #[test]
    fn lit_str_keeps_value_suffix_and_token() {
        for (text, value, suffix) in [
            ("\"a\\n\"", "a\n", ""),
            ("r#\"a\"#", "a", ""),
            ("\"a\"sfx", "a", "sfx"),
            ("r\"a\"suffix", "a", "suffix"),
        ] {
            let toks = tokens(text);
            let lit = lit_str_token(&mut Tokens::new(&toks)).unwrap();
            assert_eq!(lit.value(), value, "{text}");
            assert_eq!(lit.suffix(), suffix, "{text}");
            assert_eq!(lit.to_token_stream().to_string(), lit.token().to_string());
        }
    }

    #[test]
    fn lit_str_new_builds_a_token() {
        let lit = LitStr::new("a\nb", Span::call_site());
        assert_eq!(lit.value(), "a\nb");
        assert_eq!(lit.suffix(), "");
        let toks = token_vec(lit.to_token_stream());
        assert_eq!(
            lit_str_token(&mut Tokens::new(&toks)).unwrap().value(),
            "a\nb"
        );
    }

    #[test]
    fn lit_reemits_what_it_read() {
        for text in [
            "\"a\\n\"", "r#\"a\"#", "'x'", "'\\n'", "1u8", "0xff", "1.5", "b\"x\"", "true", "false",
        ] {
            let toks = tokens(text);
            let parsed = lit(&mut Tokens::new(&toks)).unwrap();
            let emitted = parsed.to_token_stream();
            let again = lit(&mut Tokens::new(&token_vec(emitted.clone()))).unwrap();
            assert_eq!(
                again.to_token_stream().to_string(),
                emitted.to_string(),
                "{text}"
            );
        }
    }

    #[test]
    fn lit_char_matches_syn() {
        for text in ["'a'", "'\\n'", "'\\u{1F600}'", "b'a'", "\"a\""] {
            let toks = tokens(text);
            let ours = lit_char(&mut Tokens::new(&toks)).ok();
            let theirs = syn::parse_str::<syn::LitChar>(text)
                .ok()
                .map(|lit| lit.value());
            assert_eq!(ours, theirs, "{text}");
        }
    }

    #[test]
    fn lit_matches_syn() {
        for text in [
            "\"a\"",
            "r#\"a\"#",
            "'a'",
            "'\\n'",
            "1",
            "0xff",
            "1u8",
            "1.5",
            "1e5",
            "b\"x\"",
            "true",
            "false",
            "1_000",
            "18446744073709551616",
        ] {
            let toks = tokens(text);
            let ours = lit(&mut Tokens::new(&toks));
            let theirs = syn::parse_str::<syn::Lit>(text);
            assert_eq!(ours.is_ok(), theirs.is_ok(), "{text}");
            let (Ok(ours), Ok(theirs)) = (ours, theirs) else {
                continue;
            };
            let ours_kind = match &ours {
                Lit::Str { .. } => "str",
                Lit::Char { .. } => "char",
                Lit::Int(_) => "int",
                Lit::Bool { .. } => "bool",
                Lit::Other { .. } => "other",
            };
            let theirs_kind = match &theirs {
                syn::Lit::Str(_) => "str",
                syn::Lit::Char(_) => "char",
                syn::Lit::Int(_) => "int",
                syn::Lit::Bool(_) => "bool",
                _ => "other",
            };
            assert_eq!(ours_kind, theirs_kind, "{text}");
            match (&ours, &theirs) {
                (Lit::Int(int), syn::Lit::Int(syn)) => {
                    assert_eq!(int.base10_digits(), syn.base10_digits(), "{text}");
                }
                (Lit::Str { suffix, .. }, syn::Lit::Str(syn)) => {
                    assert_eq!(suffix.as_ref(), syn.suffix(), "{text}");
                }
                _ => {}
            }
        }
        // syn reads `1f32` as an integer with an `f32` suffix; Rust reads it as a float.
        let toks = tokens("1f32");
        assert!(matches!(
            lit(&mut Tokens::new(&toks)),
            Ok(Lit::Other { .. })
        ));
    }
}
