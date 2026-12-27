//! Parsers for the Rust syntax that derive macros read, built with winnow on
//! `proc_macro2` tokens.
//!
//! winnow-syn does not parse all of Rust: it parses derive input, the types
//! and generics in it, and the helper attributes a derive defines.  Each layer
//! is a Cargo feature, so a derive only compiles what it uses.
//!
//! | feature | module | adds |
//! |---|---|---|
//! | (always) | this one | [`SpanError`], [`Input`] and token parsers such as [`ident`] and [`punct`] |
//! | `grammar` | [`grammar`] | attribute grammars over [`Tokens`] |
//! | `attrs` | [`attrs`] | attributes and the `MetaItem` API, and [`grammar`] |
//! | `types` | [`ty`], [`path`](mod@path), [`emit`] | types, paths and generic arguments, and the functions that emit them |
//! | `generics` | [`generics`] | generic parameters, bounds and `where` clauses |
//! | `derive` | [`derive`](mod@derive) | [`derive::DeriveInput`]: structs, enums and unions, with fields and variants |
//! | `diagnostics` | [`error`] | `compile_error!` output, [`error::Spanned`] and span comparisons |
//! | `meta` | [`meta`] | `cfg_attr`, doc comments and the older nested-meta API |
//! | `meta-derive` | [`meta`] | a darling-style config layer: `FromAttributes`, `Flag`, `ConfigError` and `impl_from_meta!` (not in `full`) |
//! | `attr-values` | [`attrs::expr`] | where an expression in an attribute ends, without parsing it |
//! | `expr`, `pat`, `item` | [`expr`], [`pat`], [`item`] | expressions, patterns and items |
//! | `visit` | [`visit`], [`visit_mut`], [`fold`] | read-only, mutable and consuming traversal of the AST |
//! | `parse-quote` | [`parse_quote`](mod@parse_quote) | [`parse_quote!`] and [`ParseQuote`](parse_quote::ParseQuote) |
//! | `full` (default) | | all except `meta-derive` |
//!
//! A derive usually needs `derive` and `diagnostics`.
//!
//! # Writing a derive
//!
//! 1. Parse the input with [`derive::derive_input_with_helpers`], naming the helper attributes from
//!    `#[proc_macro_derive(..., attributes(...))]`.  A helper attribute is kept as tokens, and the
//!    derive reads it with its own grammar ([`attrs::Attribute::parse_args`]).
//! 2. Read each helper attribute with [`attrs::Attribute::parse_args`] and a
//!    grammar made of [`attrs::key`], [`attrs::eq`], [`attrs::list`],
//!    [`attrs::lit_str`], [`attrs::parens`] and winnow's combinators.
//!    [`attrs::Attribute::kind`] says whether it is `#[a]`, `#[a = v]` or `#[a(...)]`.
//! 3. Walk [`derive::Data`], [`derive::Fields`] and [`derive::Field`].
//! 4. Emit with `quote!`: [`ty::Type`] and [`attrs::Attribute`] are `ToTokens`, and
//!    [`emit::generics_for_impl`] splits the generics like syn's `split_for_impl`.
//! 5. Turn an error into `compile_error!` with [`error::render`], or with
//!    [`error::compile_error_ranged`] to underline several tokens.
//!
//! ```
//! # #[cfg(all(feature = "derive", feature = "diagnostics"))] {
//! use proc_macro2::TokenStream;
//! use quote::quote;
//! use winnow::prelude::*;
//! use winnow_syn::attrs::{eq, key, list, lit_str};
//! use winnow_syn::derive::{derive_input_with_helpers, Data};
//! use winnow_syn::{emit::generics_for_impl, error::render, Result, SharedStr, SpanError, Tokens};
//!
//! /// One option of `#[name(skip, rename = "x")]`.
//! enum Opt {
//!     Skip,
//!     Rename(SharedStr),
//! }
//!
//! fn opt(input: &mut Tokens<'_>) -> Result<Opt> {
//!     let key = key(input)?;
//!     if key.is("skip") {
//!         Ok(Opt::Skip)
//!     } else if key.is("rename") {
//!         eq(lit_str).map(Opt::Rename).parse_next(input)
//!     } else {
//!         // `cut`, so that `list` reports it instead of ending the list here.
//!         Err(SpanError::new_owned(key.span, format!("unknown option `{key}`")).cut())
//!     }
//! }
//!
//! /// `#[derive(Names)]` adds `fn names()`, with the names of the fields that are not skipped.
//! fn derive_names(tokens: TokenStream) -> Result<TokenStream> {
//!     let input = derive_input_with_helpers(tokens, &[])?;
//!     let Data::Struct(fields) = &input.data else {
//!         return Err(SpanError::new_owned(input.ident.span(), "expected a struct"));
//!     };
//!     let mut names = Vec::new();
//!     for (index, field) in fields.iter().enumerate() {
//!         let mut name = field.ident.as_ref().map_or(index.to_string(), ToString::to_string);
//!         let mut skip = false;
//!         for attr in field.attrs.iter().filter(|attr| attr.path() == "name") {
//!             for opt in attr.parse_args(list(opt))? {
//!                 match opt {
//!                     Opt::Skip => skip = true,
//!                     Opt::Rename(new) => name = new.into_owned(),
//!                 }
//!             }
//!         }
//!         if !skip {
//!             names.push(name);
//!         }
//!     }
//!     let ident = &input.ident;
//!     let (impl_generics, ty_generics, where_clause) = generics_for_impl(&input.generics);
//!     Ok(quote! {
//!         impl #impl_generics #ident #ty_generics #where_clause {
//!             pub fn names() -> &'static [&'static str] { &[#(#names),*] }
//!         }
//!     })
//! }
//!
//! /// What `#[proc_macro_derive(Names, attributes(name))]` calls.
//! fn expand(tokens: TokenStream) -> TokenStream {
//!     derive_names(tokens).unwrap_or_else(|error| render(&error).to_compile_error())
//! }
//!
//! let output = expand(quote! {
//!     struct S<'a, T: Clone> {
//!         #[name(rename = "first")]
//!         a: &'a T,
//!         #[name(skip)]
//!         b: u8,
//!         c: u8,
//!     }
//! });
//! assert_eq!(
//!     output.to_string(),
//!     quote! {
//!         impl<'a, T: Clone> S<'a, T> {
//!             pub fn names() -> &'static [&'static str] { &["first", "c"] }
//!         }
//!     }
//!     .to_string()
//! );
//!
//! let output = expand(quote! { struct S { #[name(skp)] a: u8 } });
//! assert_eq!(output.to_string(), quote! { compile_error! { "unknown option `skp`" } }.to_string());
//! # }
//! ```
//!
//! # Errors
//!
//! Parsers return [`Result`], whose error is a [`SpanError`]: a span and a
//! message.  winnow's `opt`, `alt` and repetitions take an error as "this did
//! not match" and try something else, unless it is committed with `cut`, as
//! above.  Commit once the tokens can only mean this rule, or the derive's
//! message is lost.
//!
//! # Two input types
//!
//! [`Tokens`] is the input of every parser inside this crate: a `TokenSlice`
//! that lends its tokens.  [`Input`] is the older `&[TokenTree]` input, which
//! clones each token it reads.  It stays as a compatibility layer for callers
//! outside the crate, such as ports written against syn's API: the public entry
//! points accept it, and `tokens::borrowed`, `tokens::with_tokens` and
//! `tokens::from_input` adapt between the two.

#![warn(missing_docs)]

use crate::tokens::advance;
pub use proc_macro2::{Delimiter, Group, Ident, Literal, Span, TokenStream, TokenTree};

/// Owned-or-borrowed string storage for AST nodes.  Borrowed variants are
/// used for static names (styles, keywords); user literals are owned.
pub type SharedStr = std::borrow::Cow<'static, str>;
use std::ops::Deref;
use winnow::error::{AddContext, ModalError, ParserError};
use winnow::stream::Stream;
use winnow::Parser;

/// The input of parsers that clone each token they read.  [`Tokens`] lends them instead.
pub type Input<'a> = &'a [TokenTree];
/// What every parser here returns.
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

/// Why a parse failed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum ErrorKind {
    /// The tokens are not valid Rust for the grammar.
    #[default]
    Invalid,
    /// The tokens are valid Rust, but this crate does not parse them.
    Unsupported,
}

/// A span-aware error.  `syn::Error`-like, but without the full grammar.
///
/// Parser combinators use the static `expected` form; derive-level errors can
/// carry a formatted `message` instead. Read [`SpanError::message`] to get
/// whichever diagnostic is present.
#[derive(Debug, Clone)]
pub struct SpanError {
    /// Where the error points, or where it starts when it is [`ranged`](Self::ranged).
    pub span: Span,
    /// What was expected, rendered as "expected ..." when there is no `message`.
    pub expected: &'static str,
    /// The derive's own words, rendered as they are.
    pub message: Option<SharedStr>,
    /// A line after the message, as `note: ...`.
    note: Option<SharedStr>,
    /// Where the error ends, when it covers more than `span`.
    end: Option<Span>,
    /// The input ended, so `span` is only a fallback.
    #[cfg(feature = "grammar")]
    at_end: bool,
    /// No other parser can match instead.
    cut: bool,
    /// Whether the syntax is invalid or merely unsupported.
    kind: ErrorKind,
    /// Other diagnostics, kept with their own spans.
    related: Option<Box<Related>>,
}

/// The diagnostics combined into a [`SpanError`].
#[derive(Debug, Clone, Default)]
struct Related(Vec<SpanError>);

impl SpanError {
    /// "expected `expected`" at `span`.  It does not commit: see [`ModalError::cut`].
    pub fn new(span: Span, expected: &'static str) -> Self {
        Self {
            span,
            expected,
            message: None,
            note: None,
            end: None,
            #[cfg(feature = "grammar")]
            at_end: false,
            cut: false,
            related: None,
            kind: ErrorKind::Invalid,
        }
    }

    /// Why the parse failed.
    pub fn kind(&self) -> ErrorKind {
        self.kind
    }

    /// Whether this is valid Rust that the crate does not parse.
    pub fn is_unsupported(&self) -> bool {
        self.kind == ErrorKind::Unsupported
    }

    /// An error for valid Rust that the parser does not support.
    pub fn unsupported(span: Span, message: impl Into<String>) -> Self {
        Self {
            kind: ErrorKind::Unsupported,
            ..Self::new_owned(span, message)
        }
    }

    /// Appends another diagnostic, keeping its message and span.
    ///
    /// The receiver stays the main error; [`related`](Self::related) returns
    /// the others.
    pub fn combine(&mut self, other: SpanError) {
        let mut other = other;
        let nested = other.related.take();
        self.push_related(other);
        if let Some(nested) = nested {
            for error in nested.0 {
                self.push_related(error);
            }
        }
    }

    /// Appends every diagnostic in `errors`.
    pub fn extend_errors(&mut self, errors: impl IntoIterator<Item = SpanError>) {
        for error in errors {
            self.combine(error);
        }
    }

    /// This error and `other` as one.
    pub fn combined(mut self, other: SpanError) -> Self {
        self.combine(other);
        self
    }

    fn push_related(&mut self, error: SpanError) {
        self.related
            .get_or_insert_with(|| Box::new(Related(Vec::new())))
            .0
            .push(error);
    }

    /// The other diagnostics, each with its own message and span.
    pub fn related(&self) -> &[SpanError] {
        self.related
            .as_deref()
            .map_or(&[], |related| related.0.as_slice())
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

    /// Whether the input ended here, so `span` is only a fallback.
    ///
    /// Parsers set this when they fail at the end of their input; a caller can
    /// use it to say "unexpected end of input" instead of naming a token.
    #[cfg(feature = "grammar")]
    pub fn at_end(&self) -> bool {
        self.at_end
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
    #[cfg(feature = "grammar")]
    pub(crate) fn or_at(mut self, end: Span) -> Self {
        if std::mem::take(&mut self.at_end) {
            self.span = end;
        }
        self
    }

    /// The error in syn's words for input that stopped early, at `end`:
    /// `unexpected end of input, expected X`, or with the derive's own message
    /// in place of `expected X` when it has one.
    ///
    /// An error that did not reach the end of its input is returned unchanged.
    #[cfg(feature = "grammar")]
    pub fn at_eof(mut self, end: Span) -> Self {
        if std::mem::take(&mut self.at_end) {
            self.span = end;
            let text = match &self.message {
                Some(message) => format!("unexpected end of input, {message}"),
                None => format!("unexpected end of input, expected {}", self.expected),
            };
            self.message = Some(SharedStr::Owned(text));
        }
        self
    }

    /// An error for tokens left after a grammar, in syn's words:
    /// `unexpected token, expected {expected}`.
    ///
    /// [`expected`](Self::expected) stays `expected`, so callers that read the
    /// field see the token the grammar wanted, not the whole sentence.
    pub fn unexpected(span: Span, expected: &'static str) -> Self {
        Self {
            message: Some(SharedStr::Owned(format!(
                "unexpected token, expected {expected}"
            ))),
            ..Self::new(span, expected)
        }
    }

    /// The diagnostic text: the owned message when present, else `expected`.
    pub fn message(&self) -> &str {
        match &self.message {
            Some(message) => message,
            None => self.expected,
        }
    }

    /// A line rendered after the message, as `note: ...`; [`message`](Self::message) does not include it.
    pub fn note(&self) -> Option<&str> {
        self.note.as_deref()
    }

    /// "expected `expected`" at the next token, or at the call site when there is none.
    ///
    /// Takes the remaining tokens of either input type: an [`Input`], or a
    /// [`Tokens`] cursor, which derefs to its remaining slice.
    pub fn at(tokens: &[TokenTree], expected: &'static str) -> Self {
        let span = tokens
            .first()
            .map(TokenTree::span)
            .unwrap_or_else(Span::call_site);
        Self {
            #[cfg(feature = "grammar")]
            at_end: tokens.is_empty(),
            ..Self::new(span, expected)
        }
    }
}

impl<I: Stream + Deref<Target = [TokenTree]>> ParserError<I> for SpanError {
    type Inner = Self;

    fn from_input(input: &I) -> Self {
        Self::at(input, "token")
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

/// Builds an [`Ident`] from a format string, like `quote::format_ident!`.
///
/// `format_ident!("field_{}", n)` uses the call site's span;
/// `format_ident!(span = span, "field_{}", n)` uses `span`.  A leading `r#`
/// makes a raw identifier.
///
/// ```
/// use winnow_syn::format_ident;
///
/// assert_eq!(format_ident!("field_{}", 1).to_string(), "field_1");
/// assert_eq!(format_ident!("r#type").to_string(), "r#type");
/// ```
#[macro_export]
macro_rules! format_ident {
    (span = $span:expr, $fmt:expr $(, $arg:expr)* $(,)?) => {
        $crate::__format_ident($span, ::std::format!($fmt $(, $arg)*))
    };
    ($fmt:expr $(, $arg:expr)* $(,)?) => {
        $crate::__format_ident(
            $crate::Span::call_site(),
            ::std::format!($fmt $(, $arg)*),
        )
    };
}

/// What [`format_ident!`](crate::format_ident!) expands to.
#[doc(hidden)]
pub fn __format_ident(span: Span, text: impl AsRef<str>) -> Ident {
    let text = text.as_ref();
    match text.strip_prefix("r#") {
        Some(raw) => Ident::new_raw(raw, span),
        None => Ident::new(text, span),
    }
}

/// Parse a single identifier.
pub fn ident(input: &mut Input<'_>) -> Result<Ident> {
    match input.first() {
        Some(TokenTree::Ident(ident)) => {
            let ident = ident.clone();
            *input = &input[1..];
            Ok(ident)
        }
        _ => Err(SpanError::at(input, "token")),
    }
}

/// Parse a single punctuation character (spacing ignored).
pub fn punct<'a>(c: char) -> impl Parser<Input<'a>, (), SpanError> + Clone {
    move |input: &mut Input<'_>| match input.first() {
        Some(TokenTree::Punct(p)) if p.as_char() == c => {
            *input = &input[1..];
            Ok(())
        }
        _ => Err(SpanError::at(input, "token")),
    }
}

/// Parse a literal.
pub fn literal(input: &mut Input<'_>) -> Result<Literal> {
    match input.first() {
        Some(TokenTree::Literal(literal)) => {
            let literal = literal.clone();
            *input = &input[1..];
            Ok(literal)
        }
        _ => Err(SpanError::at(input, "token")),
    }
}

/// Match a keyword identifier.
pub fn keyword<'a>(kw: &'static str) -> impl Parser<Input<'a>, Ident, SpanError> + Clone {
    move |input: &mut Input<'_>| match input.first() {
        Some(TokenTree::Ident(ident)) if ident == kw => {
            let ident = ident.clone();
            *input = &input[1..];
            Ok(ident)
        }
        _ => Err(SpanError::at(input, "token")),
    }
}

/// Parse a delimited group and parse its *entire* contents with `inner`.
pub fn group_with<O>(
    delim: Delimiter,
    mut inner: impl FnMut(&mut Input<'_>) -> Result<O>,
) -> impl FnMut(&mut Input<'_>) -> Result<O> {
    move |input: &mut Input<'_>| {
        let group: Group = match input.first() {
            Some(TokenTree::Group(group)) if group.delimiter() == delim => {
                let group = group.clone();
                *input = &input[1..];
                group
            }
            _ => return Err(SpanError::at(input, "token")),
        };
        // The group was opened on purpose, so it is no longer opaque: the
        // fragments `macro_rules!` wrapped in invisible groups are spliced in,
        // while visible groups and attribute contents stay as they are.
        let tokens: Vec<TokenTree> = group.stream().into_iter().collect();
        let tokens = flatten_invisible_owned(tokens);
        let mut sub: Input<'_> = &tokens;
        let out = inner(&mut sub)?;
        if !sub.is_empty() {
            return Err(SpanError::at(sub, "end of group"));
        }
        Ok(out)
    }
}

/// [`group_with`] for borrowed tokens.
#[cfg(feature = "types")]
pub(crate) fn group_with_tokens<'t, O>(
    delim: Delimiter,
    mut inner: impl FnMut(&mut Tokens<'_>) -> Result<O>,
) -> impl FnMut(&mut Tokens<'t>) -> Result<O> {
    move |input: &mut Tokens<'t>| {
        let tokens = take_group(input, delim)?;
        let mut sub = Tokens::new(&tokens);
        let out = match inner(&mut sub) {
            Ok(out) => out,
            Err(error) => return Err(error),
        };
        if !sub.is_empty() {
            return Err(SpanError::at(&sub, "end of group"));
        }
        Ok(out)
    }
}

/// The flattened contents of the next group, if it has `delim`.
#[cfg(feature = "types")]
fn take_group(input: &mut Tokens<'_>, delim: Delimiter) -> Result<Vec<TokenTree>> {
    let group = match input.peek_token() {
        Some(TokenTree::Group(group)) if group.delimiter() == delim => {
            advance(input);
            group
        }
        _ => return Err(SpanError::at(input, "token")),
    };
    let tokens: Vec<TokenTree> = group.stream().into_iter().collect();
    Ok(flatten_invisible_owned(tokens))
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

pub(crate) fn is_comma(tt: &TokenTree) -> bool {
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
    comma_ranges(tokens)
        .into_iter()
        .map(|range| tokens[range].to_vec())
        .collect()
}

/// The ranges [`split_commas`] would copy, so a parser can read each part in
/// place instead.
pub(crate) fn comma_ranges(tokens: &[TokenTree]) -> Vec<std::ops::Range<usize>> {
    let mut parts = Vec::new();
    let mut start = 0;
    let mut angles = Angles::default();
    for (index, tt) in tokens.iter().enumerate() {
        if angles.depth == 0 && is_comma(tt) {
            parts.push(start..index);
            start = index + 1;
            continue;
        }
        angles.step(tt);
    }
    if start < tokens.len() || !parts.is_empty() {
        parts.push(start..tokens.len());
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
    Err(SpanError::at(input, "`>`"))
}

/// Collect a `TokenStream` into the slice winnow parses.
pub fn token_vec(tokens: TokenStream) -> Vec<TokenTree> {
    tokens.into_iter().collect()
}

/// Splices out invisible (`Delimiter::None`) groups, which `macro_rules!`
/// inserts around substituted fragments, so a parser sees the fragment's
/// tokens in place.  Every token inside keeps its own span.  A visible group
/// whose contents change is rebuilt, and `proc-macro2` has no per-delimiter
/// span setter, so both of its delimiters get the original group's span.
///
/// Not every group is transparent:
///
/// - Brace groups (function bodies, blocks, const-generic expressions) are
///   kept by this walk: a parser that opens one splices its contents itself
///   with [`flatten_invisible_slice`], after this walk has flattened the
///   groups around it.
/// - Attribute contents are kept as they are: their values are emitted again,
///   and a fragment's group carries their precedence.  Invisible groups
///   between `#` (and `!`) and the attribute are spliced, but a `$meta:meta`
///   fragment is one group holding a path and an argument group, so what comes
///   out is `#`, the path and the group, which the attribute parsers reject.
/// - Visible delimiters are never removed.  A parenthesis or bracket group is
///   kept around its contents, which are flattened recursively.
///
/// This is the same rule as [`derive::visibility`](mod@derive) applies to a
/// `$vis:vis` fragment, generalized to a whole token stream.
pub fn flatten_invisible_groups(tokens: TokenStream) -> TokenStream {
    if !has_invisible_group(&tokens) {
        return tokens;
    }
    flatten_invisible_stream(tokens).0
}

/// [`flatten_invisible_groups`] for the tokens of a group that a parser has
/// deliberately opened.
pub fn flatten_invisible_slice(tokens: &[TokenTree]) -> Vec<TokenTree> {
    flatten_invisible_owned(tokens.to_vec())
}

/// [`flatten_invisible_slice`] for tokens the caller already owns: nothing is
/// copied when there is nothing to splice.
pub(crate) fn flatten_invisible_owned(tokens: Vec<TokenTree>) -> Vec<TokenTree> {
    if !has_invisible_slice(&tokens) {
        return tokens;
    }
    let stream: TokenStream = tokens.into_iter().collect();
    flatten_invisible_groups(stream).into_iter().collect()
}

/// Whether `token` is an invisible group, or holds one where
/// [`flatten_invisible_stream`] would splice it.  Brace groups and attribute
/// contents are opaque there, so their contents are not searched: a parser
/// that opens a brace flattens its contents itself, and attribute values are
/// emitted verbatim.
fn has_invisible_token(token: &TokenTree) -> bool {
    match token {
        TokenTree::Group(group) => {
            group.delimiter() == Delimiter::None
                || (group.delimiter() != Delimiter::Brace && has_invisible_stream(group.stream()))
        }
        _ => false,
    }
}

/// Whether any group in `tokens`, nested ones included where
/// [`flatten_invisible_stream`] would splice it, is invisible.
fn has_invisible_group(tokens: &TokenStream) -> bool {
    has_invisible_stream(tokens.clone())
}

/// [`has_invisible_group`] for a stream the caller owns, which is not cloned.
fn has_invisible_stream(tokens: TokenStream) -> bool {
    tokens.into_iter().any(|token| has_invisible_token(&token))
}

/// [`has_invisible_group`] for a slice.
fn has_invisible_slice(tokens: &[TokenTree]) -> bool {
    tokens.iter().any(has_invisible_token)
}

/// Flattens `tokens`, and says whether an invisible group was spliced.
fn flatten_invisible_stream(tokens: TokenStream) -> (TokenStream, bool) {
    let mut out = Vec::new();
    let mut changed = false;
    let mut tokens = tokens.into_iter().peekable();
    while let Some(token) = tokens.next() {
        match token {
            TokenTree::Group(group) if group.delimiter() == Delimiter::None => {
                let (inner, _) = flatten_invisible_stream(group.stream());
                out.extend(inner);
                changed = true;
            }
            TokenTree::Punct(punct) if punct.as_char() == '#' => {
                out.push(TokenTree::Punct(punct));
                // `#![...]` inner attributes have a `!` before the group.
                if matches!(tokens.peek(), Some(TokenTree::Punct(bang)) if bang.as_char() == '!') {
                    if let Some(bang) = tokens.next() {
                        out.push(bang);
                    }
                }
                // Invisible groups may sit between `#` and the attribute.
                while matches!(tokens.peek(), Some(TokenTree::Group(group)) if group.delimiter() == Delimiter::None)
                {
                    if let Some(TokenTree::Group(group)) = tokens.next() {
                        let (inner, _) = flatten_invisible_stream(group.stream());
                        out.extend(inner);
                        changed = true;
                    }
                }
                // The attribute itself is opaque: keep it verbatim.
                if let Some(attribute) = tokens.next() {
                    out.push(attribute);
                }
            }
            TokenTree::Group(group) if group.delimiter() == Delimiter::Brace => {
                out.push(TokenTree::Group(group));
            }
            TokenTree::Group(group) => {
                let (inner, inner_changed) = flatten_invisible_stream(group.stream());
                if inner_changed {
                    let mut flattened = Group::new(group.delimiter(), inner);
                    flattened.set_span(group.span());
                    out.push(TokenTree::Group(flattened));
                    changed = true;
                } else {
                    out.push(TokenTree::Group(group));
                }
            }
            other => out.push(other),
        }
    }
    (out.into_iter().collect(), changed)
}

/// Convenience: parse a `TokenStream` with any function parser.
///
/// Invisible groups are spliced out first: see [`flatten_invisible_groups`].
///
/// This is the compatibility form: the parser takes the cloning [`Input`].
/// Internal grammars use [`parse_stream_tokens`] instead.
pub fn parse_stream<T>(
    tokens: TokenStream,
    parser: impl FnOnce(&mut Input<'_>) -> Result<T>,
) -> Result<T> {
    let all = flatten_invisible_vec(tokens);
    let mut input: Input<'_> = &all;
    let out = parser(&mut input)?;
    if !input.is_empty() {
        return Err(SpanError::at(input, "end of input"));
    }
    Ok(out)
}

/// [`parse_stream`] for a parser of borrowed tokens.
#[cfg(feature = "attrs")]
pub(crate) fn parse_stream_tokens<T>(
    tokens: TokenStream,
    parser: impl FnOnce(&mut Tokens<'_>) -> Result<T>,
) -> Result<T> {
    let all = flatten_invisible_vec(tokens);
    let mut input = Tokens::new(&all);
    let out = parser(&mut input)?;
    if !input.is_empty() {
        return Err(SpanError::at(&input, "end of input"));
    }
    Ok(out)
}

/// [`flatten_invisible_groups`] for a caller that needs the tokens as a slice.
///
/// Collects the stream once, and checks the collected tokens for invisible
/// groups instead of walking a clone of the stream first.  When there is none,
/// the collected tokens are returned as they are.
pub(crate) fn flatten_invisible_vec(tokens: TokenStream) -> Vec<TokenTree> {
    let all: Vec<TokenTree> = tokens.into_iter().collect();
    if !has_invisible_slice(&all) {
        return all;
    }
    let stream: TokenStream = all.into_iter().collect();
    flatten_invisible_stream(stream).0.into_iter().collect()
}

#[cfg(feature = "attrs")]
pub mod attrs;
#[cfg(feature = "types")]
mod const_arg;
#[cfg(feature = "types")]
pub use const_arg::ConstArg;
#[cfg(feature = "derive")]
pub mod derive;
#[cfg(feature = "types")]
pub mod emit;
#[cfg(feature = "diagnostics")]
pub mod error;
#[cfg(feature = "visit")]
pub mod fold;
#[cfg(feature = "grammar")]
pub mod grammar;
#[cfg(feature = "visit")]
pub mod visit;
#[cfg(feature = "visit")]
pub mod visit_mut;
// The grammars of the syn facade (expr, pat, item): their nodes are named after syn's.
#[cfg(feature = "expr")]
#[allow(missing_docs)]
pub mod expr;
#[cfg(feature = "attr-values")]
mod extent;
#[cfg(feature = "generics")]
pub mod generics;
#[cfg(feature = "item")]
#[allow(missing_docs)]
pub mod item;
#[cfg(any(feature = "grammar", feature = "expr"))]
mod lit;
// The older attribute API, until the derives use only attribute grammars.
#[cfg(feature = "types")]
pub mod member;
#[cfg(feature = "meta")]
#[allow(missing_docs)]
pub mod meta;
#[cfg(feature = "parse-quote")]
pub mod parse_quote;
#[cfg(feature = "pat")]
#[allow(missing_docs)]
pub mod pat;
#[cfg(feature = "types")]
pub mod path;
pub mod punctuated;
#[cfg(feature = "grammar")]
pub mod tokens;
#[cfg(feature = "grammar")]
pub use tokens::{fold, rewrite, Tokens, P};
/// Width-aware pretty-printer: Oppen scan/print engine and the `Pretty` trait.
///
/// The formatting behavior follows prettyplease 0.3.0 by David Tolnay
/// (MIT OR Apache-2.0), adapted for winnow-syn's AST. This is a
/// behavior-compatible reimplementation, not copied code.
#[cfg(feature = "pretty")]
pub mod pretty;
#[cfg(feature = "types")]
pub mod ty;

/// Re-exports the `parse_quote!` macros expand to.
#[cfg(feature = "parse-quote")]
#[doc(hidden)]
pub mod __private {
    pub use crate::parse_quote::parse_quote;
    pub use quote;
}

/// Helpers shared by the unit tests in this crate.
#[cfg(test)]
pub(crate) mod test_support {
    use crate::{Delimiter, Group, TokenStream, TokenTree};

    /// `source` inside an invisible group, as `macro_rules!` passes a
    /// substituted fragment such as `$t:ty`.
    pub(crate) fn invisible(source: &str) -> TokenStream {
        TokenTree::Group(Group::new(Delimiter::None, source.parse().unwrap())).into()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn format_ident_makes_plain_and_raw_names() {
        assert_eq!(crate::format_ident!("field_{}", 1).to_string(), "field_1");
        assert_eq!(crate::format_ident!("r#type").to_string(), "r#type");
    }

    #[cfg(feature = "types")]
    #[test]
    fn const_arg_is_exported_at_the_root() {
        let arg: crate::ty::ConstArg = crate::ConstArg::Lit("1".parse().unwrap());
        fn takes_root(_: &crate::ConstArg) {}
        takes_root(&arg);
    }

    #[cfg(feature = "grammar")]
    #[test]
    fn at_end_reports_an_error_at_the_end_of_input() {
        let empty: Input<'_> = &[];
        assert!(SpanError::at(&empty, "token").at_end());
        let owned = token_vec("a".parse().unwrap());
        let tokens: Input<'_> = &owned;
        assert!(!SpanError::at(&tokens, "token").at_end());
    }

    #[test]
    fn flatten_invisible_groups_keeps_brace_and_attribute_contents() {
        // A brace group is opaque: it is parsed on its own.
        let fragment = test_support::invisible("N + 1");
        let tokens = token_vec(flatten_invisible_groups(quote::quote! { { #fragment } }));
        let [TokenTree::Group(brace)] = tokens.as_slice() else {
            panic!("expected one brace group, got {tokens:?}")
        };
        assert_eq!(brace.delimiter(), Delimiter::Brace);
        assert!(brace
            .stream()
            .into_iter()
            .any(|tt| matches!(tt, TokenTree::Group(g) if g.delimiter() == Delimiter::None)));

        // A visible group stays, and its contents are flattened.
        let fragment = test_support::invisible("& usize");
        let tokens = token_vec(flatten_invisible_groups(quote::quote! { ( #fragment ) }));
        let [TokenTree::Group(paren)] = tokens.as_slice() else {
            panic!("expected one parenthesis group, got {tokens:?}")
        };
        assert_eq!(paren.delimiter(), Delimiter::Parenthesis);
        assert!(!paren
            .stream()
            .into_iter()
            .any(|tt| matches!(tt, TokenTree::Group(g) if g.delimiter() == Delimiter::None)));

        // Attribute contents are opaque, but the attribute itself is found
        // through an invisible group.
        let inner = test_support::invisible("value");
        let mut tokens = TokenStream::new();
        tokens.extend([TokenTree::Punct(proc_macro2::Punct::new(
            '#',
            proc_macro2::Spacing::Alone,
        ))]);
        tokens.extend(test_support::invisible("outer"));
        tokens.extend(quote::quote! { [#inner] });
        let flat = token_vec(flatten_invisible_groups(tokens));
        assert_eq!(flat.len(), 3, "{flat:?}");
        assert!(matches!(&flat[1], TokenTree::Ident(i) if i == "outer"));
        let TokenTree::Group(attribute) = &flat[2] else {
            panic!("expected the attribute group, got {:?}", flat[2])
        };
        assert!(attribute
            .stream()
            .into_iter()
            .any(|tt| matches!(tt, TokenTree::Group(g) if g.delimiter() == Delimiter::None)));
    }

    #[test]
    fn group_with_splices_invisible_groups_in_the_contents_it_opens() {
        let fragment = test_support::invisible("b + c");
        let tokens = token_vec(quote::quote! { ( a #fragment ) });
        let mut input: Input<'_> = &tokens;

        // Without the flattening, `ident` would stop at the invisible group
        // after `a`.
        let parsed = group_with(Delimiter::Parenthesis, |sub| {
            let a: Ident = ident.parse_next(sub)?;
            let b: Ident = ident.parse_next(sub)?;
            punct('+').parse_next(sub)?;
            let c: Ident = ident.parse_next(sub)?;
            Ok((a, b, c))
        })(&mut input)
        .unwrap();

        assert_eq!(parsed.0, "a");
        assert_eq!(parsed.1, "b");
        assert_eq!(parsed.2, "c");
    }

    #[test]
    fn the_pre_scan_finds_no_group_and_a_nested_one() {
        let plain: TokenStream = "a ( b ) { c }".parse().unwrap();
        assert!(!has_invisible_group(&plain));
        assert_eq!(
            flatten_invisible_groups(plain.clone()).to_string(),
            plain.to_string()
        );

        let fragment = test_support::invisible("d");
        let nested: TokenStream = quote::quote! { a ( #fragment ) };
        assert!(has_invisible_group(&nested));

        // A brace group is opaque to the flattening, so the pre-scan does not
        // look inside it: its contents are flattened when a parser opens it.
        let in_brace: TokenStream = quote::quote! { a { #fragment } };
        assert!(!has_invisible_group(&in_brace));
        assert_eq!(
            flatten_invisible_groups(in_brace.clone()).to_string(),
            in_brace.to_string()
        );
    }

    #[cfg(feature = "diagnostics")]
    #[test]
    fn flatten_invisible_groups_keeps_token_spans_when_rebuilding() {
        let source: Vec<TokenTree> = "( a )"
            .parse::<TokenStream>()
            .unwrap()
            .into_iter()
            .collect();
        let TokenTree::Group(original) = &source[0] else {
            panic!("expected one parenthesis group")
        };
        let group_span = original.span();

        let inner_stream: TokenStream = "x".parse().unwrap();
        let inner_span = inner_stream.clone().into_iter().next().unwrap().span();
        let mut inner = TokenStream::new();
        inner.extend([TokenTree::Group(Group::new(Delimiter::None, inner_stream))]);
        // An invisible group inside makes the flattening rewrite the group.
        let mut group = Group::new(Delimiter::Parenthesis, inner);
        group.set_span(group_span);

        let flat = token_vec(flatten_invisible_groups(TokenTree::Group(group).into()));
        let [TokenTree::Group(flat)] = flat.as_slice() else {
            panic!("expected one parenthesis group, got {flat:?}")
        };
        // The contents keep their spans. The rebuilt delimiters get the
        // original group span: proc-macro2 cannot set them separately.
        let inner_token = flat.stream().into_iter().next().unwrap();
        assert!(crate::error::same_span(inner_token.span(), inner_span));
        assert!(crate::error::same_span(flat.span(), group_span));
    }

    #[cfg(feature = "diagnostics")]
    #[test]
    fn format_ident_keeps_the_given_span() {
        let span = "source"
            .parse::<TokenStream>()
            .unwrap()
            .into_iter()
            .next()
            .unwrap()
            .span();
        let ident = crate::format_ident!(span = span, "other");
        assert!(crate::error::same_span(ident.span(), span));
    }
}
