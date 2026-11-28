//! WP8 — diagnostics helpers. Owned by the diagnostics agent.
//!
//! Three layers live here:
//!
//! * [`Spanned`] and the [`impl_spanned!`] macro give every AST node a single
//!   node-level span; [`token_spans`] reaches the nested tokens inside a `Type`
//!   or `Expr`, and [`spans_from_tokens`] does the same for `ToTokens` nodes.
//! * [`RenderedError`] turns a [`SpanError`] into a message plus an optional
//!   note, and emits it as a `compile_error!` token stream at the error span.
//! * [`render_policy_error`] / [`render_policy_diagnostics`] render WP7's
//!   derive-level policy errors at the offending node.
//! * Free helpers for finding the error inside a winnow `ErrMode` and for
//!   comparing/debug-printing spans without `Span: PartialEq`. [`same_span`]
//!   is token-exact when `proc-macro2`'s `span-locations` is available.
//!
//! The parse-fail corpus and the conformance harness live in `tests/`.

use proc_macro2::Punct;
use quote::quote_spanned;
use winnow::error::ErrMode;

use crate::{Group, Ident, Literal, SharedStr, Span, SpanError, TokenStream, TokenTree};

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
///
/// Nodes owned by other work packages should use this macro in their own
/// module instead of duplicating the trait impl.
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
impl_spanned!(crate::attrs::MetaItem => |this| this.name.span());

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
            crate::generics::GenericParam::Lifetime(i) => i.span(),
            crate::generics::GenericParam::Type { ident, .. }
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

#[cfg(feature = "deser-attrs")]
impl_spanned!(crate::deser_attrs::Name => |this| match this {
    crate::deser_attrs::Name::Lit(_) => Span::call_site(),
    crate::deser_attrs::Name::Expr(e) => e.span(),
});

#[cfg(feature = "deser-attrs")]
impl_spanned!(crate::deser_attrs::TypeDefault => |this| match this {
    crate::deser_attrs::TypeDefault::Implicit => Span::call_site(),
    crate::deser_attrs::TypeDefault::Explicit(e) => e.span(),
    crate::deser_attrs::TypeDefault::Verbatim(tokens) => tokens
        .clone()
        .into_iter()
        .next()
        .map(|tt| tt.span())
        .unwrap_or_else(Span::call_site),
});

// The rest of the AST surface. Every node below already stores a `span` field
// or exposes an inherent `span()`; these impls only give them one uniform
// trait so generic diagnostics can accept any of them.
#[cfg(feature = "derive")]
impl_spanned!(crate::derive::Visibility => span);
#[cfg(feature = "deser-attrs")]
impl_spanned!(crate::deser_attrs::Diagnostic => span);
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
#[cfg(feature = "meta")]
impl_spanned!(crate::meta::AttrPath => span);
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
impl_spanned!(crate::pat::StructField => |this| crate::pat::StructField::span(this));
#[cfg(feature = "paths")]
impl_spanned!(crate::path::QSelf => span);
#[cfg(feature = "paths")]
impl_spanned!(crate::path::Path => |this| crate::path::Path::span(this));
#[cfg(feature = "paths")]
impl_spanned!(crate::path::PathSegment => |this| crate::path::PathSegment::span(this));
#[cfg(feature = "paths")]
impl_spanned!(crate::path::GenericArg => |this| crate::path::GenericArg::span(this));
#[cfg(feature = "paths")]
impl_spanned!(crate::path::ConstArg => |this| crate::path::ConstArg::span(this));
#[cfg(feature = "paths")]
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
/// offsets compare unequal. Without that feature `proc-macro2` collapses every
/// span to `call_site()`, and this degrades to the historical debug-key
/// comparison performed by [`span_key`]. Use [`locations_available`] to tell
/// which mode is active.
pub fn same_span(a: Span, b: Span) -> bool {
    error_lex::same_span_with(a, b, locations_available())
}

/// A `SpanError` at the first token of `tokens` (or `call_site` when empty).
///
/// This mirrors the parser-local `err_at` helpers and gives diagnostics users
/// the same construction path without reaching into a parser module.
pub fn err_at(tokens: &[TokenTree], expected: &'static str) -> SpanError {
    SpanError::at(&tokens, expected)
}

/// Pull the `SpanError` out of a winnow parse failure, if it is not incomplete.
pub fn error_of(error: &ErrMode<SpanError>) -> Option<&SpanError> {
    match error {
        ErrMode::Backtrack(e) | ErrMode::Cut(e) => Some(e),
        ErrMode::Incomplete(_) => None,
    }
}

/// An error ready to be rendered as a compiler diagnostic.
#[derive(Debug, Clone)]
pub struct RenderedError {
    pub span: Span,
    pub expected: &'static str,
    pub note: Option<SharedStr>,
}

impl RenderedError {
    pub fn new(span: Span, expected: &'static str) -> Self {
        Self {
            span,
            expected,
            note: None,
        }
    }

    pub fn from_error(error: &SpanError) -> Self {
        Self::new(error.span, error.expected)
    }

    /// Attach an explanatory note (e.g. deser's "use an adapter instead").
    pub fn with_note(mut self, note: impl Into<String>) -> Self {
        self.note = Some(SharedStr::Owned(note.into()));
        self
    }

    /// The human-readable message: the expected form plus an optional note.
    pub fn message(&self) -> String {
        match &self.note {
            Some(note) => format!("expected {}\nnote: {}", self.expected, note),
            None => format!("expected {}", self.expected),
        }
    }

    /// Back to the parser's error type, losing the note.
    pub fn into_error(self) -> SpanError {
        SpanError::new(self.span, self.expected)
    }

    /// `compile_error! { "..." }` spanned at the offending token.
    pub fn to_compile_error(&self) -> TokenStream {
        let msg = self.message();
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

/// Build a `compile_error!` token stream directly.
pub fn compile_error_tokens(span: Span, expected: &'static str, note: Option<&str>) -> TokenStream {
    let mut rendered = RenderedError::new(span, expected);
    if let Some(note) = note {
        rendered = rendered.with_note(note);
    }
    rendered.to_compile_error()
}

/// Emit a derive-level policy error at the offending AST node's span.
///
/// WP7's attribute/derive checks collect [`crate::deser_attrs::Diagnostic`]s
/// with the span of the node they reject. Call this with that node when the
/// rejection is discovered at a single place, so the `compile_error!` points
/// at the offending field/variant/attribute rather than the whole item.
#[cfg(feature = "deser-attrs")]
pub fn render_policy_error(node: &impl Spanned, message: impl Into<String>) -> TokenStream {
    let span = node.span();
    let message = message.into();
    quote_spanned! {span=> compile_error!(#message); }
}

/// Render WP7's collected derive-policy errors as `compile_error!` tokens.
///
/// Delegates to WP7's own renderer so both entry points stay in sync; each
/// diagnostic already carries the offending node's span.
#[cfg(feature = "deser-attrs")]
pub fn render_policy_diagnostics(diagnostics: &crate::deser_attrs::Diagnostics) -> TokenStream {
    diagnostics.to_compile_error()
}

/// Render a winnow failure, keeping the error's span and expected form.
pub fn render_result<T>(result: Result<T, ErrMode<SpanError>>) -> Result<T, RenderedError> {
    result.map_err(|e| match error_of(&e) {
        Some(error) => render(error),
        None => RenderedError::new(Span::call_site(), "more input"),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{parse_stream, token_vec, PResult, SharedStr};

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
        let broken: ErrMode<SpanError> = ErrMode::Backtrack(err.clone());
        assert_eq!(error_of(&broken).unwrap().expected, "field name");
        let cut: ErrMode<SpanError> = ErrMode::Cut(err);
        assert_eq!(error_of(&cut).unwrap().expected, "field name");
    }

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
            parsed.attrs[0].meta[0].name.span()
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
        let rendered = render(&err);
        assert_eq!(rendered.expected, "unsupported deser attribute");
        assert_eq!(rendered.message(), "expected unsupported deser attribute");
        assert!(rendered.note.is_none());

        let with_note = render_with_note(&err, "use `as` instead");
        assert_eq!(
            with_note.message(),
            "expected unsupported deser attribute\nnote: use `as` instead"
        );
        assert_eq!(with_note.clone().into_error().expected, err.expected);
        assert!(same_span(with_note.span, err.span));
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
    fn render_result_preserves_or_falls_back() {
        fn ok(input: &mut crate::Input<'_>) -> PResult<Ident> {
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

    #[cfg(feature = "deser-attrs")]
    #[test]
    fn policy_errors_point_at_the_offending_node() {
        let parsed = crate::derive::derive_input("struct S { f: u8 }".parse().unwrap()).unwrap();
        let crate::derive::Data::Struct(crate::derive::Fields::Named(fields)) = &parsed.data else {
            panic!("named fields");
        };
        let field = &fields[0];

        let tokens = render_policy_error(field, "field has no effect");
        let emitted = tokens.to_string();
        assert!(emitted.starts_with("compile_error !"), "{emitted}");
        assert!(emitted.contains("field has no effect"), "{emitted}");
        let err_ident = tokens
            .into_iter()
            .find_map(|tt| match tt {
                TokenTree::Ident(i) if i == "compile_error" => Some(i),
                _ => None,
            })
            .expect("compile_error ident");
        assert!(same_span(err_ident.span(), field.span()));

        let mut diagnostics = crate::deser_attrs::Diagnostics::new();
        diagnostics.error(field.span(), "first policy error");
        diagnostics.error(parsed.ident.span(), "second policy error");
        let all = render_policy_diagnostics(&diagnostics);
        let text = all.to_string();
        assert!(text.contains("first policy error"), "{text}");
        assert!(text.contains("second policy error"), "{text}");
        let spans: Vec<_> = all
            .into_iter()
            .filter_map(|tt| match tt {
                TokenTree::Ident(i) if i == "compile_error" => Some(i.span()),
                _ => None,
            })
            .collect();
        assert_eq!(spans.len(), 2);
        assert!(same_span(spans[0], field.span()));
        assert!(same_span(spans[1], parsed.ident.span()));
    }
}
