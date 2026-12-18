//! Feature `diagnostics`: errors as `compile_error!`, and spans.
//!
//! * [`render`] turns a [`SpanError`] into a [`RenderedError`], whose
//!   [`to_compile_error`](RenderedError::to_compile_error) is what a derive returns.
//! * [`compile_error_ranged`] underlines everything from one token to another, as
//!   syn's `Error::new_spanned` does.
//! * [`Spanned`] gives a node's span, and [`impl_spanned!`](crate::impl_spanned) implements it.
//! * [`same_span`] and [`span_key`] compare spans, which `proc_macro2::Span` cannot do.
//!   They only tell tokens apart with `proc-macro2`'s `span-locations` feature, so they are for tests.

use proc_macro2::{Punct, Spacing};
use quote::quote_spanned;

use crate::{
    Delimiter, ErrorKind, Group, Ident, Literal, SharedStr, Span, SpanError, TokenStream, TokenTree,
};

#[path = "error_lex.rs"]
mod error_lex;

pub use error_lex::{
    locations_available, span_source_text, spans_from_tokens, token_spans, TokenSpans,
};

/// An AST node (or token) that carries a source location.
///
/// This is deliberately narrower than syn's `Spanned`: it exposes the single
/// node-level span the subset parser stores. For nested token spans use
/// [`token_spans`] (or [`token_span`] for an individual token tree).
pub trait Spanned {
    /// Where the node is.
    fn span(&self) -> Span;
}

/// Declare a [`Spanned`] impl for one of this crate's AST types.
///
/// Two forms are accepted:
///
/// ```ignore
/// impl_spanned!(MyNode => span);                 // a `span: Span` field
/// impl_spanned!(MyNode => |this| this.name.span()); // derived from a child
/// ```
#[macro_export]
macro_rules! impl_spanned {
    ($ty:ty => $field:ident) => {
        impl $crate::error::Spanned for $ty {
            fn span(&self) -> $crate::Span {
                self.$field
            }
        }
    };
    ($ty:ty => |$this:ident| $expr:expr) => {
        impl $crate::error::Spanned for $ty {
            fn span(&self) -> $crate::Span {
                let $this = self;
                $expr
            }
        }
    };
}

impl Spanned for SpanError {
    fn span(&self) -> Span {
        self.span
    }
}

impl Spanned for TokenTree {
    fn span(&self) -> Span {
        TokenTree::span(self)
    }
}

impl Spanned for Group {
    fn span(&self) -> Span {
        Group::span(self)
    }
}

impl Spanned for Ident {
    fn span(&self) -> Span {
        Ident::span(self)
    }
}

impl Spanned for Punct {
    fn span(&self) -> Span {
        Punct::span(self)
    }
}

impl Spanned for Literal {
    fn span(&self) -> Span {
        Literal::span(self)
    }
}

impl Spanned for TokenStream {
    fn span(&self) -> Span {
        stream_span(self)
    }
}

#[cfg(feature = "attrs")]
impl Spanned for crate::attrs::Attribute {
    fn span(&self) -> Span {
        self.span
    }
}

#[cfg(feature = "attrs")]
impl_spanned!(crate::attrs::MetaItem => |this| this.path.span);

#[cfg(feature = "derive")]
impl Spanned for crate::derive::DeriveInput {
    fn span(&self) -> Span {
        self.span
    }
}

#[cfg(feature = "derive")]
impl Spanned for crate::derive::Field {
    fn span(&self) -> Span {
        self.span
    }
}

#[cfg(feature = "derive")]
impl Spanned for crate::derive::Variant {
    fn span(&self) -> Span {
        self.span
    }
}

#[cfg(feature = "types")]
impl Spanned for crate::ty::Type {
    fn span(&self) -> Span {
        crate::ty::Type::span(self)
    }
}

#[cfg(feature = "expr")]
impl Spanned for crate::expr::Expr {
    fn span(&self) -> Span {
        crate::expr::Expr::span(self)
    }
}

#[cfg(feature = "generics")]
impl Spanned for crate::generics::GenericParam {
    fn span(&self) -> Span {
        match self {
            crate::generics::GenericParam::Lifetime { ident, .. }
            | crate::generics::GenericParam::Type { ident, .. }
            | crate::generics::GenericParam::Const { ident, .. } => ident.span(),
        }
    }
}

#[cfg(feature = "generics")]
impl_spanned!(crate::generics::WhereClause => |this| this
    .predicates
    .first()
    .map(Spanned::span)
    .unwrap_or_else(Span::call_site));

#[cfg(feature = "generics")]
impl_spanned!(crate::generics::WherePredicate => |this| this.bounded.span());

#[cfg(feature = "generics")]
impl_spanned!(crate::generics::Generics => |this| this
    .params
    .first()
    .map(Spanned::span)
    .or_else(|| this.where_clause.as_ref().map(Spanned::span))
    .unwrap_or_else(Span::call_site));

// The rest of the AST surface. Every node below already stores a `span` field
// or exposes an inherent `span()`; these impls only give them one uniform
// trait so generic diagnostics can accept any of them.
#[cfg(feature = "derive")]
impl_spanned!(crate::derive::Visibility => span);
#[cfg(feature = "expr")]
impl_spanned!(crate::expr::Stmt => span);
#[cfg(feature = "expr")]
impl_spanned!(crate::expr::Block => span);
#[cfg(feature = "expr")]
impl_spanned!(crate::expr::StructField => span);
#[cfg(feature = "expr")]
impl_spanned!(crate::expr::MatchArm => span);
#[cfg(feature = "expr")]
impl_spanned!(crate::expr::Member => |this| crate::expr::Member::span(this));
#[cfg(feature = "generics")]
impl_spanned!(crate::generics::Bound => |this| crate::generics::Bound::span(this));
#[cfg(feature = "item")]
impl_spanned!(crate::item::Item => span);
#[cfg(feature = "item")]
impl_spanned!(crate::item::UseTree => span);
#[cfg(feature = "item")]
impl_spanned!(crate::item::ModItem => span);
#[cfg(feature = "item")]
impl_spanned!(crate::item::ExternCrate => span);
#[cfg(feature = "item")]
impl_spanned!(crate::item::ForeignMod => span);
#[cfg(feature = "item")]
impl_spanned!(crate::item::ForeignItem => span);
#[cfg(feature = "item")]
impl_spanned!(crate::item::Signature => span);
#[cfg(feature = "item")]
impl_spanned!(crate::item::Abi => span);
#[cfg(feature = "item")]
impl_spanned!(crate::item::Receiver => span);
#[cfg(feature = "item")]
impl_spanned!(crate::item::TypedArg => span);
#[cfg(feature = "item")]
impl_spanned!(crate::item::FnItem => span);
#[cfg(feature = "item")]
impl_spanned!(crate::item::TraitItem => span);
#[cfg(feature = "item")]
impl_spanned!(crate::item::ImplItem => span);
#[cfg(feature = "item")]
impl_spanned!(crate::item::TypeItem => span);
#[cfg(feature = "item")]
impl_spanned!(crate::item::ConstItem => span);
#[cfg(feature = "item")]
impl_spanned!(crate::item::StaticItem => span);
#[cfg(feature = "item")]
impl_spanned!(crate::item::MacroItem => span);
#[cfg(feature = "item")]
impl_spanned!(crate::item::UsePath => |this| crate::item::UsePath::span(this));
#[cfg(feature = "grammar")]
impl_spanned!(crate::grammar::AttrPath => span);
#[cfg(feature = "meta")]
impl_spanned!(crate::meta::NestedMeta => span);
#[cfg(feature = "meta")]
impl_spanned!(crate::meta::CfgAttr => span);
#[cfg(feature = "meta")]
impl_spanned!(crate::meta::Attr => span);
#[cfg(feature = "meta")]
impl_spanned!(crate::meta::MetaValue => |this| crate::meta::MetaValue::span(this));
#[cfg(feature = "pat")]
impl_spanned!(crate::pat::Pat => |this| crate::pat::Pat::span(this));
#[cfg(feature = "pat")]
impl_spanned!(crate::pat::Binding => span);
#[cfg(feature = "pat")]
impl_spanned!(crate::pat::RefPat => span);
#[cfg(feature = "pat")]
impl_spanned!(crate::pat::StructPat => span);
#[cfg(feature = "pat")]
impl_spanned!(crate::pat::TupleStructPat => span);
#[cfg(feature = "pat")]
impl_spanned!(crate::pat::RangePat => span);
#[cfg(feature = "pat")]
impl_spanned!(crate::pat::MacroPat => span);
#[cfg(feature = "pat")]
impl_spanned!(crate::pat::Guard => span);
#[cfg(feature = "pat")]
impl_spanned!(crate::pat::PatWithGuard => span);
#[cfg(feature = "pat")]
impl_spanned!(crate::pat::FieldPat => |this| crate::pat::FieldPat::span(this));
#[cfg(feature = "types")]
impl_spanned!(crate::path::QSelf => span);
#[cfg(feature = "types")]
impl_spanned!(crate::path::Path => |this| crate::path::Path::span(this));
#[cfg(feature = "types")]
impl_spanned!(crate::path::PathSegment => |this| crate::path::PathSegment::span(this));
#[cfg(feature = "types")]
impl_spanned!(crate::path::GenericArg => |this| crate::path::GenericArg::span(this));
#[cfg(feature = "types")]
impl_spanned!(crate::path::ConstArg => |this| crate::path::ConstArg::span(this));
#[cfg(feature = "types")]
impl_spanned!(crate::path::Binding => |this| crate::path::Binding::span(this));
#[cfg(feature = "types")]
impl_spanned!(crate::ty::ArrayLen => |this| crate::ty::ArrayLen::span(this));

/// Span of the first token in a stream, or `Span::call_site()` if empty.
pub fn stream_span(tokens: &TokenStream) -> Span {
    tokens
        .clone()
        .into_iter()
        .next()
        .map(|tt| tt.span())
        .unwrap_or_else(Span::call_site)
}

/// Span of a token tree (a thin wrapper so callers need not import the trait).
pub fn token_span(tt: &TokenTree) -> Span {
    tt.span()
}

/// First node span in an iterator, if there is one.
pub fn first_span<'a, T: Spanned + 'a>(nodes: impl IntoIterator<Item = &'a T>) -> Option<Span> {
    nodes.into_iter().next().map(Spanned::span)
}

/// Span of an optional node, falling back to `Span::call_site()`.
pub fn span_or_call_site<T: Spanned>(node: Option<&T>) -> Span {
    node.map(Spanned::span).unwrap_or_else(Span::call_site)
}

/// A comparable/debug-printable representation of a span.
///
/// `proc_macro2::Span` intentionally implements neither `PartialEq` nor a
/// stable `Debug` byte range unless the `span-locations` feature is enabled.
/// This helper yields `bytes(a..b)` when that feature is on (so tests can pin
/// the offending token) and the opaque `"Span"` otherwise.
///
/// For token-exact comparison use [`same_span`], which augments this key with
/// the token's source text when `proc-macro2` can supply it.
pub fn span_key(span: Span) -> String {
    error_lex::debug_span_key(span)
}

/// Whether two spans point at the same token.
///
/// With `proc-macro2`'s `span-locations` feature this compares the byte range
/// *and* the source text of the token, so two equal-looking tokens at different
/// offsets compare unequal. Without it `proc-macro2` collapses every span to
/// `call_site()`, and this degrades to [`span_key`]'s comparison;
/// [`locations_available`] says which mode is active.
pub fn same_span(a: Span, b: Span) -> bool {
    error_lex::same_span_with(a, b, locations_available())
}

/// A `SpanError` at the first token of `tokens` (or `call_site` when empty).
///
/// This mirrors the parser-local `err_at` helpers and gives diagnostics users
/// the same construction path without reaching into a parser module.
pub fn err_at(tokens: &[TokenTree], expected: &'static str) -> SpanError {
    SpanError::at(tokens, expected)
}

/// A message for [`compile_error_tokens`]: a static `expected` form or an
/// owned diagnostic that is rendered verbatim.
#[derive(Debug, Clone)]
pub enum DiagnosticMessage {
    /// Rendered as "expected ...".
    Expected(&'static str),
    /// Rendered as it is.
    Owned(SharedStr),
}

impl From<&'static str> for DiagnosticMessage {
    fn from(expected: &'static str) -> Self {
        Self::Expected(expected)
    }
}

impl From<String> for DiagnosticMessage {
    fn from(message: String) -> Self {
        Self::Owned(SharedStr::Owned(message))
    }
}

impl From<SharedStr> for DiagnosticMessage {
    fn from(message: SharedStr) -> Self {
        Self::Owned(message)
    }
}

impl From<&SpanError> for DiagnosticMessage {
    fn from(error: &SpanError) -> Self {
        match &error.message {
            Some(message) => Self::Owned(message.clone()),
            None => Self::Expected(error.expected),
        }
    }
}

/// An error ready to be rendered as a compiler diagnostic.
#[derive(Debug, Clone)]
pub struct RenderedError {
    /// Where it points, or where it starts.
    pub span: Span,
    /// What was expected, when there is no `message`.
    pub expected: &'static str,
    /// The derive's own words.
    pub message: Option<SharedStr>,
    /// A line after the message, as `note: ...`.
    pub note: Option<SharedStr>,
    /// Where the diagnostic ends, when it covers more than `span`.
    pub end: Option<Span>,
    /// Diagnostics combined into the error, each rendered on its own.
    pub related: Vec<RenderedError>,
    /// Whether the syntax is invalid or merely unsupported.
    pub kind: ErrorKind,
    /// Whether the error commits, so alternatives are not tried.
    pub cut: bool,
    /// Whether the input ended here, so `span` is only a fallback.
    #[cfg(feature = "grammar")]
    pub at_end: bool,
}

impl RenderedError {
    /// "expected `expected`" at `span`.
    pub fn new(span: Span, expected: &'static str) -> Self {
        Self {
            span,
            expected,
            message: None,
            note: None,
            end: None,
            related: Vec::new(),
            kind: ErrorKind::Invalid,
            cut: false,
            #[cfg(feature = "grammar")]
            at_end: false,
        }
    }

    /// Render an owned diagnostic verbatim instead of prefixing `expected`.
    pub fn new_owned(span: Span, message: impl Into<String>) -> Self {
        Self {
            message: Some(SharedStr::Owned(message.into())),
            ..Self::new(span, "error")
        }
    }

    /// The same as [`render`].
    pub fn from_error(error: &SpanError) -> Self {
        Self {
            span: error.span,
            expected: error.expected,
            message: error.message.clone(),
            note: error.note.clone(),
            end: error.end(),
            related: error.related().iter().map(Self::from_error).collect(),
            kind: error.kind(),
            cut: error.is_cut(),
            #[cfg(feature = "grammar")]
            at_end: error.at_end(),
        }
    }

    /// Adds a note, such as "use an adapter instead".
    pub fn with_note(mut self, note: impl Into<String>) -> Self {
        self.note = Some(SharedStr::Owned(note.into()));
        self
    }

    /// The human-readable message: the owned message verbatim when present,
    /// otherwise the expected form, plus an optional note.
    pub fn message(&self) -> String {
        match (&self.message, &self.note) {
            (Some(message), Some(note)) => format!("{message}\nnote: {note}"),
            (Some(message), None) => message.to_string(),
            (None, Some(note)) => format!("expected {}\nnote: {}", self.expected, note),
            (None, None) => format!("expected {}", self.expected),
        }
    }

    /// Back to the parser's error type, preserving every field.
    pub fn into_error(self) -> SpanError {
        let mut error = SpanError {
            message: self.message,
            end: self.end,
            ..SpanError::new(self.span, self.expected)
        };
        error.note = self.note;
        error.kind = self.kind;
        error.cut = self.cut;
        #[cfg(feature = "grammar")]
        {
            error.at_end = self.at_end;
        }
        error.extend_errors(self.related.into_iter().map(RenderedError::into_error));
        error
    }

    /// Every message, the main one first.
    pub fn messages(&self) -> impl Iterator<Item = String> + '_ {
        let main = self.message();
        std::iter::once(main).chain(self.related.iter().map(RenderedError::message))
    }

    /// `compile_error! { "..." }` spanned at the offending token, once per
    /// combined diagnostic.
    pub fn to_compile_error(&self) -> TokenStream {
        let mut tokens = self.single_compile_error();
        for related in &self.related {
            tokens.extend(related.to_compile_error());
        }
        tokens
    }

    fn single_compile_error(&self) -> TokenStream {
        let msg = self.message();
        if let Some(end) = self.end {
            return compile_error_ranged(
                self.span,
                end,
                DiagnosticMessage::Owned(msg.into()),
                None,
            );
        }
        let span = self.span;
        quote_spanned! {span=> compile_error! { #msg }}
    }
}

/// Render a parser error for diagnostics.
pub fn render(error: &SpanError) -> RenderedError {
    RenderedError::from_error(error)
}

/// Render a parser error with a note, in one call.
pub fn render_with_note(error: &SpanError, note: impl Into<String>) -> RenderedError {
    render(error).with_note(note)
}

/// Build a `compile_error!` token stream directly. A static `expected` form is
/// rendered as `expected ...`; an owned message is rendered verbatim.
pub fn compile_error_tokens(
    span: Span,
    message: impl Into<DiagnosticMessage>,
    note: Option<&str>,
) -> TokenStream {
    let mut rendered = match message.into() {
        DiagnosticMessage::Expected(expected) => RenderedError::new(span, expected),
        DiagnosticMessage::Owned(message) => RenderedError {
            message: Some(message),
            ..RenderedError::new(span, "error")
        },
    };
    if let Some(note) = note {
        rendered = rendered.with_note(note);
    }
    rendered.to_compile_error()
}

/// Build a `compile_error!` token stream that highlights a source range.
///
/// This mirrors syn's `Error::to_compile_error`: every token of the
/// `::core::compile_error!` path carries `start`, while the brace group and its
/// message literal carry `end`. rustc uses the two ends to underline the whole
/// offending item (e.g. `key = value`) instead of only its first token.
pub fn compile_error_ranged(
    start: Span,
    end: Span,
    message: impl Into<DiagnosticMessage>,
    note: Option<&str>,
) -> TokenStream {
    let mut rendered = match message.into() {
        DiagnosticMessage::Expected(expected) => RenderedError::new(start, expected),
        DiagnosticMessage::Owned(message) => RenderedError {
            message: Some(message),
            ..RenderedError::new(start, "error")
        },
    };
    if let Some(note) = note {
        rendered = rendered.with_note(note);
    }
    let msg = rendered.message();

    // syn's `PunctExt::new_spanned` is `Punct::new` followed by `set_span`;
    // keep that exact construction (including the joint/alone spacing of `::`).
    fn spanned_punct(ch: char, spacing: Spacing, span: Span) -> TokenTree {
        let mut punct = Punct::new(ch, spacing);
        punct.set_span(span);
        TokenTree::Punct(punct)
    }

    let mut tokens = TokenStream::new();
    tokens.extend([
        spanned_punct(':', Spacing::Joint, start),
        spanned_punct(':', Spacing::Alone, start),
        TokenTree::Ident(Ident::new("core", start)),
        spanned_punct(':', Spacing::Joint, start),
        spanned_punct(':', Spacing::Alone, start),
        TokenTree::Ident(Ident::new("compile_error", start)),
        spanned_punct('!', Spacing::Alone, start),
    ]);

    let mut string = Literal::string(&msg);
    string.set_span(end);
    let mut group = Group::new(
        Delimiter::Brace,
        TokenStream::from(TokenTree::Literal(string)),
    );
    group.set_span(end);
    tokens.extend(std::iter::once(TokenTree::Group(group)));
    tokens
}

/// Render a parse failure, keeping the error's span and message.
pub fn render_result<T>(result: crate::Result<T>) -> Result<T, RenderedError> {
    result.map_err(|error| render(&error))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{parse_stream, token_vec, Result, SharedStr};

    #[test]
    fn spanned_tokens_and_errors() {
        let tt = TokenTree::Ident(Ident::new("field", Span::call_site()));
        assert!(same_span(tt.span(), token_span(&tt)));
        let TokenTree::Group(group) = "({ a })"
            .parse::<TokenStream>()
            .unwrap()
            .into_iter()
            .next()
            .unwrap()
        else {
            panic!("expected a group");
        };
        let inner = group.stream();
        assert!(same_span(stream_span(&inner), stream_span(&inner)));
        assert!(same_span(
            stream_span(&TokenStream::new()),
            Span::call_site()
        ));

        let err = SpanError::new(tt.span(), "field name");
        assert!(same_span(Spanned::span(&err), tt.span()));
    }

    #[cfg(all(feature = "derive", feature = "expr"))]
    #[test]
    fn spanned_ast_nodes() {
        let parsed = crate::derive::derive_input(
            "#[deser(rename = \"x\")] struct S { #[deser(default)] f: Vec<u8> }"
                .parse()
                .unwrap(),
        )
        .unwrap();
        assert!(same_span(Spanned::span(&parsed), parsed.ident.span()));
        let crate::derive::Data::Struct(crate::derive::Fields::Named(fields)) = &parsed.data else {
            panic!("named fields");
        };
        assert!(same_span(
            Spanned::span(&fields[0]),
            fields[0].ident.as_ref().unwrap().span()
        ));
        assert!(same_span(Spanned::span(&fields[0].ty), fields[0].ty.span()));
        assert!(same_span(
            Spanned::span(&parsed.attrs[0]),
            parsed.attrs[0].span
        ));
        assert!(same_span(
            Spanned::span(&parsed.attrs[0].meta[0]),
            parsed.attrs[0].meta[0].path.span
        ));

        let ty = crate::ty::parse_type("Option<Vec<u8>>".parse().unwrap()).unwrap();
        assert!(same_span(Spanned::span(&ty), ty.span()));
        let expr = crate::expr::parse_expr("concat!(\"a\", \"b\")".parse().unwrap()).unwrap();
        assert!(same_span(
            Spanned::span(&expr),
            crate::expr::Expr::span(&expr)
        ));
    }

    #[test]
    fn spanned_collections_and_generics() {
        let items = ["one", "two"].map(|s| Ident::new(s, Span::call_site()));
        assert_eq!(
            first_span(items.iter()).map(span_key),
            Some(span_key(items[0].span()))
        );
        assert!(first_span(Vec::<Ident>::new().iter()).is_none());
        assert!(same_span(
            span_or_call_site(Some(&items[1])),
            items[1].span()
        ));
        assert!(same_span(
            span_or_call_site::<Ident>(None),
            Span::call_site()
        ));

        #[cfg(feature = "generics")]
        spanned_generics();
    }

    #[cfg(feature = "expr")]
    #[test]
    fn lit_token_spans_follow_the_token_carrying_variants() {
        use crate::expr::Lit;
        let span = token_vec("x".parse().unwrap())[0].span();
        let literal = |mut token: Literal, span: Span| {
            token.set_span(span);
            token
        };
        for tokens in [
            Lit::ByteStr {
                bytes: vec![b'x'],
                token: literal(Literal::byte_string(b"x"), span),
            },
            Lit::Byte {
                value: b'x',
                token: literal(Literal::byte_character(b'x'), span),
            },
            Lit::CStr {
                bytes: vec![b'x'],
                token: literal(Literal::byte_string(b"x"), span),
            },
        ] {
            let spans = token_spans(&tokens);
            assert_eq!(spans.len(), 1);
            assert!(same_span(spans[0], span));
        }
        for value in [
            Lit::Str("s".into()),
            Lit::Int("1".into()),
            Lit::Float("1.0".into()),
            Lit::Char("'c'".into()),
            Lit::Bool(true),
        ] {
            assert!(token_spans(&value).is_empty());
        }
        assert_eq!(token_spans(&Lit::Other("a b".parse().unwrap())).len(), 2);
    }

    #[cfg(feature = "generics")]
    fn spanned_generics() {
        let generics =
            crate::generics::parse_generics("<'a, T: Clone> where T: Send".parse().unwrap())
                .unwrap();
        assert!(same_span(
            Spanned::span(&generics),
            generics.params[0].span()
        ));
        let wc = generics.where_clause.as_ref().unwrap();
        assert!(same_span(
            Spanned::span(wc),
            wc.predicates[0].bounded.span()
        ));
        assert!(same_span(
            Spanned::span(&wc.predicates[0]),
            wc.predicates[0].bounded.span()
        ));
    }

    #[test]
    fn span_key_is_comparable_and_same_span_is_reflexive() {
        let span = Ident::new("x", Span::call_site()).span();
        let key = span_key(span);
        assert!(!key.is_empty());
        assert_eq!(key, span_key(span));
        assert!(same_span(span, span));
        assert!(same_span(Span::call_site(), Span::call_site()));
    }

    #[test]
    fn same_span_is_token_exact_when_locations_exist() {
        let tokens: Vec<_> = "x x".parse::<TokenStream>().unwrap().into_iter().collect();
        assert_eq!(tokens.len(), 2);
        assert!(same_span(tokens[0].span(), tokens[0].span()));
        assert_eq!(
            same_span(tokens[0].span(), tokens[1].span()),
            !locations_available()
        );
        assert_eq!(
            span_source_text(tokens[0].span()).is_some(),
            locations_available()
        );
        assert!(same_span(
            err_at(&tokens[1..], "second token").span,
            tokens[1].span()
        ));
    }

    #[test]
    fn rendering_message_and_note() {
        let err = SpanError::new(Span::call_site(), "unsupported deser attribute");
        assert!(err.message.is_none());
        assert_eq!(err.message(), "unsupported deser attribute");
        let rendered = render(&err);
        assert_eq!(rendered.expected, "unsupported deser attribute");
        assert_eq!(rendered.message(), "expected unsupported deser attribute");
        assert!(rendered.note.is_none());
        assert!(rendered.message.is_none());

        let with_note = render_with_note(&err, "use `as` instead");
        assert_eq!(
            with_note.message(),
            "expected unsupported deser attribute\nnote: use `as` instead"
        );
        assert_eq!(with_note.clone().into_error().expected, err.expected);
        assert!(same_span(with_note.span, err.span));
    }

    #[test]
    fn combined_errors_keep_every_message_and_span() {
        let tokens: Vec<_> = "one two three"
            .parse::<TokenStream>()
            .unwrap()
            .into_iter()
            .collect();
        let mut error = SpanError::new_owned(tokens[0].span(), "first");
        error.combine(SpanError::new_owned(tokens[1].span(), "second"));
        error.combine(
            SpanError::new_owned(tokens[2].span(), "third")
                .combined(SpanError::new_owned(tokens[2].span(), "fourth")),
        );
        assert_eq!(error.message(), "first");
        assert_eq!(error.related().len(), 3);
        assert!(same_span(error.related()[0].span, tokens[1].span()));
        assert!(same_span(error.related()[2].span, tokens[2].span()));

        let rendered = render(&error);
        assert_eq!(
            rendered.messages().collect::<Vec<_>>(),
            ["first", "second", "third", "fourth"]
        );
        let output = rendered.to_compile_error().to_string();
        assert_eq!(output.matches("compile_error").count(), 4, "{output}");
        for message in ["first", "second", "third", "fourth"] {
            assert!(output.contains(message), "{message} missing from {output}");
        }

        let round_trip = rendered.into_error();
        assert_eq!(round_trip.related().len(), 3);
    }

    #[test]
    fn compile_error_tokens_are_spanned() {
        let err = SpanError::new(Span::call_site(), "unknown rename_all style");
        let tokens = render(&err).with_note("use camelCase").to_compile_error();
        assert_eq!(
            tokens.to_string(),
            "compile_error ! { \"expected unknown rename_all style\\nnote: use camelCase\" }"
        );
        let direct = compile_error_tokens(err.span, err.expected, None);
        assert_eq!(
            direct.to_string(),
            "compile_error ! { \"expected unknown rename_all style\" }"
        );
    }

    #[test]
    fn owned_message_is_rendered_verbatim_at_the_original_span() {
        let name = "field";
        let other = "other";
        let message = format!("`{name}` is already used by `{other}`");
        let tokens: TokenStream = "field".parse().unwrap();
        let span = stream_span(&tokens);

        let err = SpanError::new_owned(span, message.clone());
        assert_eq!(err.expected, "error");
        assert_eq!(err.message(), message);
        assert_eq!(err.message.as_deref(), Some(message.as_str()));
        assert!(same_span(Spanned::span(&err), span));

        let rendered = render(&err);
        assert_eq!(rendered.message(), message);
        let output = rendered.to_compile_error();
        assert_eq!(
            output.to_string(),
            "compile_error ! { \"`field` is already used by `other`\" }"
        );
        let compile_error_span = output.into_iter().find_map(|tt| match tt {
            TokenTree::Ident(i) if i == "compile_error" => Some(i.span()),
            _ => None,
        });
        assert!(same_span(compile_error_span.unwrap(), span));
    }

    #[test]
    fn owned_message_note_and_round_trip() {
        let err = SpanError::new_owned(Span::call_site(), "duplicate field");
        let rendered = render_with_note(&err, "rename one of them");
        assert_eq!(
            rendered.message(),
            "duplicate field\nnote: rename one of them"
        );
        let back = rendered.into_error();
        assert!(same_span(back.span, err.span));
        assert_eq!(back.message(), "duplicate field");
        assert!(back.message.is_some());

        let annotated = RenderedError::new_owned(err.span, "duplicate field")
            .with_note("rename one of them")
            .to_compile_error();
        assert_eq!(
            annotated.to_string(),
            "compile_error ! { \"duplicate field\\nnote: rename one of them\" }"
        );
    }

    #[test]
    fn rendered_error_round_trip_keeps_every_field() {
        use winnow::error::ModalError;

        let error = SpanError::unsupported(Span::call_site(), "not supported")
            .cut()
            .combined(SpanError::new_owned(Span::call_site(), "related"));
        let rendered = render_with_note(&error, "try another form");
        let back = rendered.clone().into_error();
        assert_eq!(back.kind(), ErrorKind::Unsupported);
        assert!(back.is_cut());
        assert_eq!(back.note(), Some("try another form"));
        assert_eq!(back.message(), "not supported");
        assert_eq!(back.related().len(), 1);
        assert_eq!(back.related()[0].message(), "related");
        // Rendering the round-tripped error gives the same diagnostic.
        assert_eq!(render(&back).message(), rendered.message());
    }

    #[cfg(feature = "grammar")]
    #[test]
    fn rendered_error_round_trip_keeps_at_end() {
        let empty: crate::Input<'_> = &[];
        let error = SpanError::at(&empty, "token");
        assert!(error.at_end());
        assert!(render(&error).into_error().at_end());
    }

    #[test]
    fn compile_error_tokens_accept_static_and_owned_messages() {
        let span = Span::call_site();
        assert_eq!(
            compile_error_tokens(span, "bad style", None).to_string(),
            "compile_error ! { \"expected bad style\" }"
        );
        assert_eq!(
            compile_error_tokens(span, String::from("`x` is already used"), Some("rename it"))
                .to_string(),
            "compile_error ! { \"`x` is already used\\nnote: rename it\" }"
        );
        let err = SpanError::new_owned(span, "dynamic diagnostic");
        assert_eq!(
            compile_error_tokens(err.span, &err, None).to_string(),
            "compile_error ! { \"dynamic diagnostic\" }"
        );
        let owned: SharedStr = SharedStr::Owned(String::from("owned cow"));
        assert_eq!(
            compile_error_tokens(span, owned, None).to_string(),
            "compile_error ! { \"owned cow\" }"
        );
    }

    /// First `Literal` inside a (possibly nested) token stream.
    fn find_literal(tokens: TokenStream) -> Option<Literal> {
        for tt in tokens {
            match tt {
                TokenTree::Literal(literal) => return Some(literal),
                TokenTree::Group(group) => {
                    if let Some(literal) = find_literal(group.stream()) {
                        return Some(literal);
                    }
                }
                _ => {}
            }
        }
        None
    }

    #[test]
    fn compile_error_ranged_matches_syn_token_shape() {
        let start = Span::call_site();
        let end = Span::call_site();
        assert_eq!(
            compile_error_ranged(start, end, "bad style", None).to_string(),
            ":: core :: compile_error ! { \"expected bad style\" }"
        );
        assert_eq!(
            compile_error_ranged(start, end, "bad style", Some("use camelCase")).to_string(),
            ":: core :: compile_error ! { \"expected bad style\\nnote: use camelCase\" }"
        );
    }

    #[test]
    fn compile_error_ranged_puts_start_on_path_and_end_on_group() {
        // Two real, distinct token spans: `default_if` and `"--json"`.
        let source: TokenStream = "default_if = \"--json\"".parse().unwrap();
        let tokens: Vec<_> = source.into_iter().collect();
        let start = tokens[0].span();
        let end = tokens[2].span();
        if locations_available() {
            assert_ne!(span_key(start), span_key(end));
        }

        let note = Some("use an adapter instead");
        let message = "expected unknown deser attribute\nnote: use an adapter instead";
        let output = compile_error_ranged(start, end, "unknown deser attribute", note);
        let trees: Vec<_> = output.into_iter().collect();
        assert_eq!(trees.len(), 8, "{trees:?}");

        // `::core::compile_error!` — all seven path tokens carry `start`.
        for (index, tt) in trees.iter().take(7).enumerate() {
            assert_eq!(
                span_key(tt.span()),
                span_key(start),
                "path token {index} (`{tt}`) lost the start span"
            );
        }
        assert_eq!(trees[0].to_string(), ":");
        assert_eq!(trees[1].to_string(), ":");
        assert_eq!(trees[2].to_string(), "core");
        assert_eq!(trees[3].to_string(), ":");
        assert_eq!(trees[4].to_string(), ":");
        assert_eq!(trees[5].to_string(), "compile_error");
        assert_eq!(trees[6].to_string(), "!");

        // The brace group and its message literal carry `end`.
        let TokenTree::Group(group) = &trees[7] else {
            panic!("last token must be the message group");
        };
        assert_eq!(group.delimiter(), Delimiter::Brace);
        assert_eq!(span_key(group.span()), span_key(end));
        let inner: Vec<_> = group.stream().into_iter().collect();
        assert_eq!(inner.len(), 1);
        let TokenTree::Literal(literal) = &inner[0] else {
            panic!("group must contain the message literal");
        };
        assert_eq!(span_key(literal.span()), span_key(end));
        assert_eq!(literal.to_string(), format!("{message:?}"));
    }

    #[test]
    fn compile_error_ranged_renders_messages_like_compile_error_tokens() {
        let start = Span::call_site();
        let end = Span::call_site();

        // Static strings keep the `expected ` prefix; owned messages do not.
        for note in [None, Some("note text")] {
            assert_eq!(
                find_literal(compile_error_ranged(start, end, "bad style", note))
                    .unwrap()
                    .to_string(),
                find_literal(compile_error_tokens(start, "bad style", note))
                    .unwrap()
                    .to_string()
            );
        }
        let owned = String::from("`x` is already used");
        assert_eq!(
            find_literal(compile_error_ranged(
                start,
                end,
                owned.clone(),
                Some("rename it")
            ))
            .unwrap()
            .to_string(),
            find_literal(compile_error_tokens(start, owned, Some("rename it")))
                .unwrap()
                .to_string()
        );

        let shared: SharedStr = SharedStr::Owned(String::from("owned cow"));
        assert_eq!(
            find_literal(compile_error_ranged(start, end, shared.clone(), None))
                .unwrap()
                .to_string(),
            find_literal(compile_error_tokens(start, shared, None))
                .unwrap()
                .to_string()
        );

        let owned_err = SpanError::new_owned(start, "dynamic diagnostic");
        assert_eq!(
            find_literal(compile_error_ranged(start, end, &owned_err, None))
                .unwrap()
                .to_string(),
            find_literal(compile_error_tokens(start, &owned_err, None))
                .unwrap()
                .to_string()
        );
        let static_err = SpanError::new(start, "static expected");
        assert_eq!(
            find_literal(compile_error_ranged(start, end, &static_err, Some("hint")))
                .unwrap()
                .to_string(),
            find_literal(compile_error_tokens(start, &static_err, Some("hint")))
                .unwrap()
                .to_string()
        );
    }

    #[test]
    fn render_result_preserves_or_falls_back() {
        fn ok(input: &mut crate::Input<'_>) -> Result<Ident> {
            crate::ident(input)
        }
        let good: TokenStream = "name".parse().unwrap();
        let parsed = render_result(crate::parse_stream(good, ok));
        assert!(parsed.is_ok());

        let bad: TokenStream = "42".parse().unwrap();
        let literal_span = bad.clone().into_iter().next().unwrap().span();
        let failed = render_result(crate::parse_stream(bad, ok)).unwrap_err();
        assert_eq!(failed.expected, "token");
        // With source locations the error points at the offending literal;
        // without them every span is collapsed to `call_site()`.
        assert!(same_span(failed.span, literal_span));
        let empty = render_result(crate::parse_stream(TokenStream::new(), ok)).unwrap_err();
        assert!(same_span(empty.span, Span::call_site()));
    }

    #[test]
    fn macro_forms() {
        struct FieldLike {
            span: Span,
        }
        impl_spanned!(FieldLike => span);
        struct Named {
            name: Ident,
        }
        impl_spanned!(Named => |this| this.name.span());
        let id = Ident::new("x", Span::call_site());
        assert!(same_span(
            Spanned::span(&FieldLike { span: id.span() }),
            id.span()
        ));
        assert!(same_span(
            Spanned::span(&Named { name: id.clone() }),
            id.span()
        ));

        // Keep `parse_stream`/`token_vec` referenced for downstream users.
        let tokens = token_vec("x".parse::<TokenStream>().unwrap());
        assert!(parse_stream("x".parse().unwrap(), crate::ident).is_ok());
        assert_eq!(tokens.len(), 1);
    }
}
