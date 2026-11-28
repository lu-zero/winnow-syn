//! `winnow-syn` — a pay-what-you-use Rust-syntax subset for derive macros.
//!
//! Unlike syn, this crate does not parse all of Rust.  It parses exactly the
//! shapes a derive like `deser-derive` needs, and each layer is behind a
//! Cargo feature so you only pay for what you use:
//!
//! ```text
//! tokens (always) -> attrs -> derive
//!                 -> types -> generics -> derive
//! ```
//!
//! Input is `&[proc_macro2::TokenTree]`: winnow's `Stream` is implemented for
//! any `&[T: Clone + Debug]`, so the generic combinators work on tokens without
//! byte-oriented machinery.  Errors carry a `Span` for diagnostics.

pub use proc_macro2::{Delimiter, Group, Ident, Literal, Span, TokenStream, TokenTree};

/// Owned-or-borrowed string storage for AST nodes.  Borrowed variants are
/// used for static names (styles, keywords); user literals are owned.
pub type SharedStr = std::borrow::Cow<'static, str>;
use winnow::error::{ErrMode, ParserError};
use winnow::token::any;
use winnow::{ModalParser, Parser};

pub type Input<'a> = &'a [TokenTree];
pub type PResult<T> = winnow::ModalResult<T, SpanError>;

/// A span-aware error.  `syn::Error`-like, but without the full grammar.
///
/// Parser combinators use the static `expected` form; derive-level errors can
/// carry a formatted `message` instead. Read [`SpanError::message`] to get
/// whichever diagnostic is present.
#[derive(Debug, Clone)]
pub struct SpanError {
    pub span: Span,
    pub expected: &'static str,
    pub message: Option<SharedStr>,
}

impl SpanError {
    pub fn new(span: Span, expected: &'static str) -> Self {
        Self {
            span,
            expected,
            message: None,
        }
    }

    /// An error with a formatted, owned diagnostic. `expected` keeps a generic
    /// static label for callers that only read that field.
    pub fn new_owned(span: Span, message: impl Into<String>) -> Self {
        Self {
            span,
            expected: "error",
            message: Some(SharedStr::Owned(message.into())),
        }
    }

    /// The diagnostic text: the owned message when present, else `expected`.
    pub fn message(&self) -> &str {
        match &self.message {
            Some(message) => message,
            None => self.expected,
        }
    }

    pub fn at(input: &Input<'_>, expected: &'static str) -> Self {
        let span = input
            .first()
            .map(TokenTree::span)
            .unwrap_or_else(Span::call_site);
        Self::new(span, expected)
    }
}

impl ParserError<Input<'_>> for SpanError {
    type Inner = Self;

    fn from_input(input: &Input<'_>) -> Self {
        Self::at(input, "token")
    }

    fn or(self, other: Self) -> Self {
        other
    }

    fn into_inner(self) -> Result<Self::Inner, Self> {
        Ok(self)
    }
}

/// Parse a single identifier.
pub fn ident(input: &mut Input<'_>) -> PResult<Ident> {
    any.verify_map(|tt: TokenTree| match tt {
        TokenTree::Ident(i) => Some(i),
        _ => None,
    })
    .parse_next(input)
}

/// Parse a single punctuation character (spacing ignored).
pub fn punct<'a>(c: char) -> impl ModalParser<Input<'a>, (), SpanError> + Clone {
    move |input: &mut Input<'_>| {
        any.verify_map(move |tt: TokenTree| match tt {
            TokenTree::Punct(p) if p.as_char() == c => Some(()),
            _ => None,
        })
        .parse_next(input)
    }
}

/// Parse a literal.
pub fn literal(input: &mut Input<'_>) -> PResult<Literal> {
    any.verify_map(|tt: TokenTree| match tt {
        TokenTree::Literal(l) => Some(l),
        _ => None,
    })
    .parse_next(input)
}

/// Match a keyword identifier.
pub fn keyword<'a>(kw: &'static str) -> impl ModalParser<Input<'a>, Ident, SpanError> + Clone {
    move |input: &mut Input<'_>| {
        ident
            .verify_map(move |i: Ident| (i == kw).then_some(i))
            .parse_next(input)
    }
}

/// Parse a delimited group and parse its *entire* contents with `inner`.
pub fn group_with<O>(
    delim: Delimiter,
    mut inner: impl FnMut(&mut Input<'_>) -> PResult<O>,
) -> impl FnMut(&mut Input<'_>) -> PResult<O> {
    move |input: &mut Input<'_>| {
        let group: Group = any
            .verify_map(|tt: TokenTree| match tt {
                TokenTree::Group(g) if g.delimiter() == delim => Some(g),
                _ => None,
            })
            .parse_next(input)?;
        let tokens: Vec<TokenTree> = group.stream().into_iter().collect();
        let mut sub: Input<'_> = &tokens;
        let out = inner(&mut sub)?;
        if !sub.is_empty() {
            return Err(ErrMode::Backtrack(SpanError::at(&sub, "end of group")));
        }
        Ok(out)
    }
}

/// Consume a raw token stream up to a top-level comma or end of input.
/// Angle brackets and groups are tracked so generic arguments stay intact.
pub fn raw_until_comma(input: &mut Input<'_>) -> PResult<TokenStream> {
    let mut out = TokenStream::new();
    let mut angles = 0usize;
    while let Some(tt) = input.first() {
        if let TokenTree::Punct(p) = tt {
            match p.as_char() {
                ',' if angles == 0 => break,
                '<' => angles += 1,
                '>' if angles > 0 => angles -= 1,
                _ => {}
            }
        }
        out.extend(std::iter::once(input[0].clone()));
        *input = &input[1..];
    }
    Ok(out)
}

/// Split tokens on top-level commas (respecting groups and angle brackets).
pub fn split_commas(tokens: &[TokenTree]) -> Vec<Vec<TokenTree>> {
    let mut parts = Vec::new();
    let mut current = Vec::new();
    let mut angles = 0usize;
    for tt in tokens {
        if let TokenTree::Punct(p) = tt {
            match p.as_char() {
                ',' if angles == 0 => {
                    parts.push(std::mem::take(&mut current));
                    continue;
                }
                '<' => angles += 1,
                '>' if angles > 0 => angles -= 1,
                _ => {}
            }
        }
        current.push(tt.clone());
    }
    if !current.is_empty() || !parts.is_empty() {
        parts.push(current);
    }
    parts
}

/// Consume a balanced `< ... >` sequence, returning its inner tokens.
pub fn angle_args(input: &mut Input<'_>) -> PResult<Vec<TokenTree>> {
    punct('<').parse_next(input)?;
    let mut out = Vec::new();
    let mut depth = 1usize;
    while let Some(tt) = input.first() {
        match tt {
            TokenTree::Punct(p) if p.as_char() == '<' => depth += 1,
            TokenTree::Punct(p) if p.as_char() == '>' => {
                depth -= 1;
                if depth == 0 {
                    *input = &input[1..];
                    return Ok(out);
                }
            }
            _ => {}
        }
        out.push(tt.clone());
        *input = &input[1..];
    }
    Err(ErrMode::Backtrack(SpanError::at(&*input, "`>`")))
}

/// Collect a `TokenStream` into the slice winnow parses.
pub fn token_vec(tokens: TokenStream) -> Vec<TokenTree> {
    tokens.into_iter().collect()
}

/// Convenience: parse a `TokenStream` with any function parser.
pub fn parse_stream<T>(
    tokens: TokenStream,
    parser: impl FnOnce(&mut Input<'_>) -> PResult<T>,
) -> PResult<T> {
    let all: Vec<TokenTree> = tokens.into_iter().collect();
    let mut input: Input<'_> = &all;
    let out = parser(&mut input)?;
    if !input.is_empty() {
        return Err(ErrMode::Backtrack(SpanError::at(&input, "end of input")));
    }
    Ok(out)
}

#[cfg(feature = "attrs")]
pub mod attrs;
#[cfg(feature = "derive")]
pub mod derive;
#[cfg(feature = "expr")]
pub mod emit;
#[cfg(feature = "diagnostics")]
pub mod error;
#[cfg(feature = "expr")]
pub mod expr;
#[cfg(feature = "generics")]
pub mod generics;
#[cfg(feature = "item")]
pub mod item;
#[cfg(feature = "meta")]
pub mod meta;
#[cfg(feature = "pat")]
pub mod pat;
#[cfg(feature = "paths")]
pub mod path;
#[cfg(feature = "types")]
pub mod ty;
