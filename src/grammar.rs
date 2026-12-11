//! Grammar helpers over [`Tokens`](crate::Tokens), without the attribute API.
//!
//! A derive's attribute grammar is written with these: keys and values,
//! groups, and parsers for identifiers and literals.  The attribute and meta
//! types are in [`attrs`](crate::attrs).

use proc_macro2::{Ident, Literal, Span, TokenStream, TokenTree};
use quote::ToTokens;
use winnow::combinator::{cut_err, preceded};
use winnow::prelude::*;
use winnow::stream::Stream;
use winnow::token::any;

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
    pub fn is(&self, name: &str) -> bool {
        self.ident()
            .is_some_and(|ident| crate::ident_is(ident, name))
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
        segments.push(cut_err(token_ident).parse_next(input)?.clone());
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
    value: impl Parser<Tokens<'t>, T, SpanError>,
) -> impl Parser<Tokens<'t>, T, SpanError> {
    preceded(P('=').context("`=`"), value)
}

/// `(...)`, all of it read by `inner`.  Its tokens are not the attribute's, so `inner` cannot return slices of them.
pub fn parens<'t, T>(
    inner: impl FnMut(&mut Tokens<'_>) -> Result<T>,
) -> impl Parser<Tokens<'t>, T, SpanError> {
    inside(Delimiter::Parenthesis, "`)`", inner)
}

/// A string literal, raw or not, unescaped.
pub fn lit_str(input: &mut Tokens<'_>) -> Result<SharedStr> {
    any.verify_map(|token: &TokenTree| match token {
        TokenTree::Literal(literal) => crate::lit::unquote_text(&literal.to_string()),
        _ => None,
    })
    .context("a string")
    .parse_next(input)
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
    any.verify_map(|token: &TokenTree| match token {
        TokenTree::Ident(ident) => Some(ident.clone()),
        _ => None,
    })
    .context("an identifier")
    .parse_next(input)
}

/// An identifier that is not a keyword.
pub fn ident(input: &mut Tokens<'_>) -> Result<Ident> {
    any_ident
        .verify(|ident: &Ident| !is_keyword(&ident.to_string()))
        .context("an identifier")
        .parse_next(input)
}

/// The strict and reserved keywords, and `_`.
fn is_keyword(name: &str) -> bool {
    matches!(
        name,
        "_" | "abstract"
            | "as"
            | "async"
            | "await"
            | "become"
            | "box"
            | "break"
            | "const"
            | "continue"
            | "crate"
            | "do"
            | "dyn"
            | "else"
            | "enum"
            | "extern"
            | "false"
            | "final"
            | "fn"
            | "for"
            | "if"
            | "impl"
            | "in"
            | "let"
            | "loop"
            | "macro"
            | "match"
            | "mod"
            | "move"
            | "mut"
            | "override"
            | "priv"
            | "pub"
            | "ref"
            | "return"
            | "Self"
            | "self"
            | "static"
            | "struct"
            | "super"
            | "trait"
            | "true"
            | "try"
            | "type"
            | "typeof"
            | "unsafe"
            | "unsized"
            | "use"
            | "virtual"
            | "where"
            | "while"
            | "yield"
    )
}

/// `true` or `false`.
pub fn lit_bool(input: &mut Tokens<'_>) -> Result<bool> {
    any.verify_map(|token: &TokenTree| match token {
        TokenTree::Ident(word) if crate::ident_is(word, "true") => Some(true),
        TokenTree::Ident(word) if crate::ident_is(word, "false") => Some(false),
        _ => None,
    })
    .context("`true` or `false`")
    .parse_next(input)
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
    any.verify_map(|token: &TokenTree| match token {
        TokenTree::Literal(literal) => {
            let text = literal.to_string();
            let (digits, suffix) = crate::lit::split_int(&text)?;
            Some(LitInt {
                token: literal.clone(),
                digits: digits.into(),
                suffix: SharedStr::Owned(suffix.to_owned()),
            })
        }
        _ => None,
    })
    .context("an integer")
    .parse_next(input)
}

/// `item (, item)* ,?`, as the options in `#[arg(skip, name = "x",)]` are.  An element that fails
/// before the end of the input is an error, with the element's own message.
pub fn list<'t, T>(
    mut item: impl Parser<Tokens<'t>, T, SpanError>,
) -> impl Parser<Tokens<'t>, Vec<T>, SpanError> {
    move |input: &mut Tokens<'t>| {
        let mut items = Vec::new();
        list_loop(input, &mut |input| Ok(items.push(item.parse_next(input)?)))?;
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
        let after = input.checkpoint();
        if P(',').parse_next(input).is_err() {
            input.reset(&after);
            return Ok(());
        }
    }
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
