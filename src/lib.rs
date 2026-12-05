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
use std::ops::Deref;
use winnow::error::{AddContext, ModalError, ParserError};
use winnow::stream::Stream;
use winnow::token::any;
use winnow::Parser;

pub type Input<'a> = &'a [TokenTree];
pub type Result<T, E = SpanError> = winnow::Result<T, E>;

/// Whether `ident` is written `text`, without the `String` that `ident == text` makes
/// in a proc macro.  A raw identifier is written with its `r#`.
pub fn ident_is(ident: &Ident, text: &str) -> bool {
    struct Rest<'a>(&'a str);
    impl std::fmt::Write for Rest<'_> {
        fn write_str(&mut self, part: &str) -> std::fmt::Result {
            self.0 = self.0.strip_prefix(part).ok_or(std::fmt::Error)?;
            Ok(())
        }
    }
    let mut rest = Rest(text);
    std::fmt::Write::write_fmt(&mut rest, format_args!("{ident}")).is_ok() && rest.0.is_empty()
}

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
    /// Where the error ends, when it covers more than `span`.
    end: Option<Span>,
    /// The input ended, so `span` is only a fallback.
    #[cfg(feature = "attrs")]
    at_end: bool,
    /// No other parser can match instead.
    cut: bool,
}

impl SpanError {
    pub fn new(span: Span, expected: &'static str) -> Self {
        Self {
            span,
            expected,
            message: None,
            end: None,
            #[cfg(feature = "attrs")]
            at_end: false,
            cut: false,
        }
    }

    /// An owned diagnostic that underlines everything from `start` to `end`.
    pub fn ranged(start: Span, end: Span, message: impl Into<String>) -> Self {
        Self {
            end: Some(end),
            ..Self::new_owned(start, message)
        }
    }

    /// Where a [`ranged`](Self::ranged) error ends.
    pub fn end(&self) -> Option<Span> {
        self.end
    }

    /// Whether the error is committed: `opt`, `alt` and repetitions pass it on instead of trying something else.
    pub fn is_cut(&self) -> bool {
        self.cut
    }

    /// An error with a formatted, owned diagnostic. `expected` keeps a generic
    /// static label for callers that only read that field.
    pub fn new_owned(span: Span, message: impl Into<String>) -> Self {
        Self {
            message: Some(SharedStr::Owned(message.into())),
            ..Self::new(span, "error")
        }
    }

    /// Points an error at the end of its input to `end`, which comes next.
    #[cfg(feature = "attrs")]
    pub(crate) fn or_at(mut self, end: Span) -> Self {
        if std::mem::take(&mut self.at_end) {
            self.span = end;
        }
        self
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
        Self {
            #[cfg(feature = "attrs")]
            at_end: input.is_empty(),
            ..Self::new(span, expected)
        }
    }
}

impl<I: Stream + Deref<Target = [TokenTree]>> ParserError<I> for SpanError {
    type Inner = Self;

    fn from_input(input: &I) -> Self {
        Self::at(&&**input, "token")
    }

    fn is_backtrack(&self) -> bool {
        !self.cut
    }

    fn into_inner(self) -> Result<Self::Inner, Self> {
        Ok(self)
    }
}

/// Commits without `ErrMode`, which callers would have to unwrap.
impl ModalError for SpanError {
    fn cut(self) -> Self {
        Self { cut: true, ..self }
    }

    fn backtrack(self) -> Self {
        Self { cut: false, ..self }
    }
}

impl<I: Stream> AddContext<I> for SpanError {
    /// Says what was expected, unless the error is from after the start.
    fn add_context(self, input: &I, start: &I::Checkpoint, expected: &'static str) -> Self {
        if input.offset_from(start) == 0 {
            Self { expected, ..self }
        } else {
            self
        }
    }
}

/// Parse a single identifier.
pub fn ident(input: &mut Input<'_>) -> Result<Ident> {
    any.verify_map(|tt: TokenTree| match tt {
        TokenTree::Ident(i) => Some(i),
        _ => None,
    })
    .parse_next(input)
}

/// Parse a single punctuation character (spacing ignored).
pub fn punct<'a>(c: char) -> impl Parser<Input<'a>, (), SpanError> + Clone {
    move |input: &mut Input<'_>| {
        any.verify_map(move |tt: TokenTree| match tt {
            TokenTree::Punct(p) if p.as_char() == c => Some(()),
            _ => None,
        })
        .parse_next(input)
    }
}

/// Parse a literal.
pub fn literal(input: &mut Input<'_>) -> Result<Literal> {
    any.verify_map(|tt: TokenTree| match tt {
        TokenTree::Literal(l) => Some(l),
        _ => None,
    })
    .parse_next(input)
}

/// Match a keyword identifier.
pub fn keyword<'a>(kw: &'static str) -> impl Parser<Input<'a>, Ident, SpanError> + Clone {
    move |input: &mut Input<'_>| {
        ident
            .verify_map(move |i: Ident| (i == kw).then_some(i))
            .parse_next(input)
    }
}

/// Parse a delimited group and parse its *entire* contents with `inner`.
pub fn group_with<O>(
    delim: Delimiter,
    mut inner: impl FnMut(&mut Input<'_>) -> Result<O>,
) -> impl FnMut(&mut Input<'_>) -> Result<O> {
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
            return Err(SpanError::at(&sub, "end of group"));
        }
        Ok(out)
    }
}

/// Angle-bracket depth for scans over type-like tokens.  The `>` of `->` closes
/// nothing, and a `<` after a literal is an operator (`1 << 2`).
#[derive(Default)]
pub(crate) struct Angles {
    pub(crate) depth: usize,
    prev: PrevToken,
}

#[derive(Default, PartialEq)]
enum PrevToken {
    #[default]
    Other,
    Literal,
    Dash,
    /// A `<` that opened nothing; a second one is the rest of `<<`.
    OperatorLt,
}

impl Angles {
    pub(crate) fn step(&mut self, tt: &TokenTree) {
        self.prev = match tt {
            TokenTree::Literal(_) => PrevToken::Literal,
            TokenTree::Punct(p) => match p.as_char() {
                '<' if matches!(self.prev, PrevToken::Literal | PrevToken::OperatorLt) => {
                    PrevToken::OperatorLt
                }
                '<' => {
                    self.depth += 1;
                    PrevToken::Other
                }
                '>' => {
                    if self.prev != PrevToken::Dash {
                        self.depth = self.depth.saturating_sub(1);
                    }
                    PrevToken::Other
                }
                '-' => PrevToken::Dash,
                _ => PrevToken::Other,
            },
            _ => PrevToken::Other,
        };
    }
}

fn is_comma(tt: &TokenTree) -> bool {
    matches!(tt, TokenTree::Punct(p) if p.as_char() == ',')
}

/// Consume a raw token stream up to a top-level comma or end of input.
/// Angle brackets and groups are tracked so generic arguments stay intact.
pub fn raw_until_comma(input: &mut Input<'_>) -> Result<TokenStream> {
    let mut out = TokenStream::new();
    let mut angles = Angles::default();
    while let Some(tt) = input.first() {
        if angles.depth == 0 && is_comma(tt) {
            break;
        }
        angles.step(tt);
        out.extend(std::iter::once(input[0].clone()));
        *input = &input[1..];
    }
    Ok(out)
}

/// Split tokens on top-level commas (respecting groups and angle brackets).
pub fn split_commas(tokens: &[TokenTree]) -> Vec<Vec<TokenTree>> {
    let mut parts = Vec::new();
    let mut current = Vec::new();
    let mut angles = Angles::default();
    for tt in tokens {
        if angles.depth == 0 && is_comma(tt) {
            parts.push(std::mem::take(&mut current));
            continue;
        }
        angles.step(tt);
        current.push(tt.clone());
    }
    if !current.is_empty() || !parts.is_empty() {
        parts.push(current);
    }
    parts
}

/// Consume a balanced `< ... >` sequence, returning its inner tokens.
pub fn angle_args(input: &mut Input<'_>) -> Result<Vec<TokenTree>> {
    let tokens = *input;
    punct('<').parse_next(input)?;
    let mut angles = Angles::default();
    angles.step(&tokens[0]);
    let mut out = Vec::new();
    while let Some(tt) = input.first() {
        angles.step(tt);
        *input = &input[1..];
        if angles.depth == 0 {
            return Ok(out);
        }
        out.push(tt.clone());
    }
    Err(SpanError::at(&*input, "`>`"))
}

/// Collect a `TokenStream` into the slice winnow parses.
pub fn token_vec(tokens: TokenStream) -> Vec<TokenTree> {
    tokens.into_iter().collect()
}

/// Convenience: parse a `TokenStream` with any function parser.
pub fn parse_stream<T>(
    tokens: TokenStream,
    parser: impl FnOnce(&mut Input<'_>) -> Result<T>,
) -> Result<T> {
    let all: Vec<TokenTree> = tokens.into_iter().collect();
    let mut input: Input<'_> = &all;
    let out = parser(&mut input)?;
    if !input.is_empty() {
        return Err(SpanError::at(&input, "end of input"));
    }
    Ok(out)
}

#[cfg(feature = "attrs")]
pub mod attrs;
#[cfg(feature = "derive")]
pub mod derive;
#[cfg(feature = "types")]
pub mod emit;
#[cfg(feature = "diagnostics")]
pub mod error;
#[cfg(feature = "expr")]
pub mod expr;
#[cfg(feature = "attr-values")]
mod extent;
#[cfg(feature = "generics")]
pub mod generics;
#[cfg(feature = "item")]
pub mod item;
#[cfg(any(feature = "attrs", feature = "expr"))]
mod lit;
#[cfg(feature = "meta")]
pub mod meta;
#[cfg(feature = "pat")]
pub mod pat;
#[cfg(feature = "paths")]
pub mod path;
#[cfg(feature = "attrs")]
mod tokens;
#[cfg(feature = "attrs")]
pub use tokens::{Tokens, P};
#[cfg(feature = "types")]
pub mod ty;
