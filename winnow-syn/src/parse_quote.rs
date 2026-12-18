//! Feature `parse-quote`: build a node from quoted tokens.
//!
//! [`ParseQuote`] is implemented for the AST nodes that have a whole-stream
//! parser.  It is the only whole-value parse trait: the per-module `parse_*`
//! functions stay the parsers, because a type can have several entry points
//! (generics has five) and they compose with winnow combinators.
//! [`parse_quote!`](crate::parse_quote!) infers the type from context:
//!
//! ```
//! use winnow_syn::parse_quote;
//! use winnow_syn::ty::Type;
//!
//! let ty: Type = parse_quote!(Vec<u8>);
//! assert_eq!(ty.idents()[0].to_string(), "Vec");
//! ```
//!
//! [`parse2`] and [`parse_str`] are the same without the panic.

use proc_macro2::TokenStream;

use crate::{Result, SpanError};

/// Builds a value by parsing quoted tokens, with `quote!`'s interpolation.
///
/// The type is inferred from context.  It panics if the tokens do not parse as
/// that type; [`parse2`] returns the error instead.
#[macro_export]
macro_rules! parse_quote {
    ($($tokens:tt)*) => {
        $crate::__private::parse_quote($crate::__private::quote::quote!($($tokens)*))
    };
}

/// Like [`parse_quote!`](crate::parse_quote!), with `quote_spanned!`'s `span=>`.
#[macro_export]
macro_rules! parse_quote_spanned {
    ($span:expr=> $($tokens:tt)*) => {
        $crate::__private::parse_quote(
            $crate::__private::quote::quote_spanned!($span=> $($tokens)*),
        )
    };
}

/// What [`parse_quote!`](crate::parse_quote!) can build.
pub trait ParseQuote: Sized {
    /// Parses the whole of `tokens`.
    fn parse_quote(tokens: TokenStream) -> Result<Self>;
}

/// Parses `tokens` as `T`, for the [`parse_quote!`](crate::parse_quote!) macro.
#[doc(hidden)]
#[track_caller]
pub fn parse_quote<T: ParseQuote>(tokens: TokenStream) -> T {
    match parse2(tokens) {
        Ok(value) => value,
        Err(error) => panic!("{}", error.message()),
    }
}

/// Parses a token stream as `T`.
pub fn parse2<T: ParseQuote>(tokens: TokenStream) -> Result<T> {
    T::parse_quote(tokens)
}

/// Parses source text as `T`.
pub fn parse_str<T: ParseQuote>(source: &str) -> Result<T> {
    let tokens: TokenStream = source.parse().map_err(|error: proc_macro2::LexError| {
        SpanError::new_owned(error.span(), error.to_string())
    })?;
    parse2(tokens)
}

impl ParseQuote for TokenStream {
    fn parse_quote(tokens: TokenStream) -> Result<Self> {
        Ok(tokens)
    }
}

impl ParseQuote for crate::Ident {
    fn parse_quote(tokens: TokenStream) -> Result<Self> {
        crate::parse_stream(tokens, crate::ident)
    }
}

#[cfg(feature = "types")]
impl ParseQuote for crate::ty::Type {
    fn parse_quote(tokens: TokenStream) -> Result<Self> {
        crate::ty::parse_type(tokens)
    }
}

#[cfg(feature = "types")]
impl ParseQuote for crate::path::Path {
    fn parse_quote(tokens: TokenStream) -> Result<Self> {
        crate::path::parse_path(tokens)
    }
}

#[cfg(feature = "generics")]
impl ParseQuote for crate::generics::Generics {
    fn parse_quote(tokens: TokenStream) -> Result<Self> {
        crate::generics::parse_generics(tokens)
    }
}

#[cfg(feature = "generics")]
impl ParseQuote for crate::generics::GenericsExt {
    fn parse_quote(tokens: TokenStream) -> Result<Self> {
        crate::generics::parse_generics_ext(tokens)
    }
}

#[cfg(feature = "generics")]
impl ParseQuote for Vec<crate::generics::Bound> {
    fn parse_quote(tokens: TokenStream) -> Result<Self> {
        crate::generics::parse_bounds_ext(tokens)
    }
}

#[cfg(feature = "generics")]
impl ParseQuote for crate::generics::GenericParam {
    fn parse_quote(tokens: TokenStream) -> Result<Self> {
        crate::generics::parse_generic_param(tokens)
    }
}

#[cfg(feature = "generics")]
impl ParseQuote for crate::generics::WhereClause {
    fn parse_quote(tokens: TokenStream) -> Result<Self> {
        crate::generics::parse_where_clause(tokens)
    }
}

#[cfg(feature = "generics")]
impl ParseQuote for crate::generics::WherePredicate {
    fn parse_quote(tokens: TokenStream) -> Result<Self> {
        crate::generics::parse_where_predicate(tokens)
    }
}

#[cfg(feature = "types")]
impl ParseQuote for crate::path::GenericArg {
    fn parse_quote(tokens: TokenStream) -> Result<Self> {
        crate::path::parse_generic_arg(tokens)
    }
}

#[cfg(feature = "expr")]
impl ParseQuote for crate::expr::Expr {
    fn parse_quote(tokens: TokenStream) -> Result<Self> {
        crate::expr::parse_expr(tokens)
    }
}

#[cfg(feature = "expr")]
impl ParseQuote for crate::expr::Block {
    fn parse_quote(tokens: TokenStream) -> Result<Self> {
        crate::expr::parse_block(tokens)
    }
}

#[cfg(feature = "pat")]
impl ParseQuote for crate::pat::Pat {
    fn parse_quote(tokens: TokenStream) -> Result<Self> {
        crate::pat::parse_pattern(tokens)
    }
}

#[cfg(feature = "pat")]
impl ParseQuote for crate::pat::PatWithGuard {
    fn parse_quote(tokens: TokenStream) -> Result<Self> {
        crate::pat::parse_pattern_with_guard(tokens)
    }
}

#[cfg(feature = "item")]
impl ParseQuote for crate::item::Item {
    fn parse_quote(tokens: TokenStream) -> Result<Self> {
        crate::item::parse_item_stream(tokens)
    }
}

#[cfg(feature = "item")]
impl ParseQuote for Vec<crate::item::Item> {
    fn parse_quote(tokens: TokenStream) -> Result<Self> {
        crate::item::parse_items(tokens)
    }
}

#[cfg(feature = "item")]
impl ParseQuote for crate::item::File {
    fn parse_quote(tokens: TokenStream) -> Result<Self> {
        crate::item::parse_file(tokens)
    }
}

#[cfg(feature = "attrs")]
impl ParseQuote for crate::attrs::Attribute {
    fn parse_quote(tokens: TokenStream) -> Result<Self> {
        crate::attrs::parse_attribute(tokens)
    }
}

#[cfg(feature = "meta")]
impl ParseQuote for Vec<crate::meta::Attr> {
    fn parse_quote(tokens: TokenStream) -> Result<Self> {
        crate::meta::parse_attrs(tokens)
    }
}

#[cfg(feature = "meta")]
impl ParseQuote for Vec<crate::meta::NestedMeta> {
    fn parse_quote(tokens: TokenStream) -> Result<Self> {
        crate::meta::parse_nested_meta(tokens)
    }
}

/// A fallback for a stream that must be empty, as in an optional tail.
impl ParseQuote for () {
    fn parse_quote(tokens: TokenStream) -> Result<Self> {
        match tokens.into_iter().next() {
            Some(token) => Err(SpanError::new_owned(token.span(), "unexpected token")),
            None => Ok(()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use quote::quote;

    #[test]
    fn token_stream_is_itself() {
        let tokens: TokenStream = quote!(a b c);
        let again: TokenStream = parse2(tokens.clone()).unwrap();
        assert_eq!(again.to_string(), "a b c");
    }

    #[test]
    fn ident_must_be_the_whole_stream() {
        let ident: crate::Ident = parse_str("name").unwrap();
        assert_eq!(ident.to_string(), "name");
        assert!(parse_str::<crate::Ident>("name more").is_err());
        assert!(parse_str::<()>("").is_ok());
        assert!(parse_str::<()>("more").is_err());
    }

    #[cfg(feature = "item")]
    #[test]
    fn a_file_parses_quote() {
        use crate::item::File;
        let file: File = parse2("#![no_std] fn f() {}".parse().unwrap()).unwrap();
        assert_eq!(file.attrs.len(), 1);
        assert_eq!(file.items.len(), 1);
    }

    #[cfg(feature = "attrs")]
    #[test]
    fn an_attribute_parses_quote() {
        use crate::attrs::Attribute;
        let attr: Attribute = parse_quote!(#[serde(rename = "x")]);
        assert_eq!(attr.path, "serde");
        let name = "renamed";
        let attr: Attribute = parse_quote!(#[doc = #name]);
        assert_eq!(attr.doc_text().as_deref(), Some("renamed"));
        assert!(parse_str::<Attribute>("struct S;").is_err());
    }

    #[cfg(feature = "types")]
    #[test]
    fn macro_infers_the_type_and_interpolates() {
        use crate::ty::Type;
        let inner: Type = parse_quote!(u8);
        let outer: Type = parse_quote!(Vec<#inner>);
        assert_eq!(
            outer
                .idents()
                .into_iter()
                .map(|i| i.to_string())
                .collect::<Vec<_>>(),
            ["Vec", "u8"]
        );
    }

    #[cfg(feature = "types")]
    #[test]
    fn spanned_macro_keeps_the_span() {
        use crate::path::Path;
        let span = proc_macro2::Span::call_site();
        let path: Path = crate::parse_quote_spanned!(span=> std::vec::Vec);
        assert_eq!(path.segments.len(), 3);
    }

    #[cfg(feature = "generics")]
    #[test]
    fn generic_nodes_parse_quote() {
        use crate::generics::{GenericParam, WhereClause, WherePredicate};
        let param: GenericParam = parse_quote!(T: Clone = u8);
        assert!(matches!(param, GenericParam::Type { .. }));
        let clause: WhereClause = parse_quote!(where T: Clone, U: Send);
        assert_eq!(clause.len(), 2);
        let clause: WhereClause = parse_quote!(T: Clone);
        assert_eq!(clause.len(), 1);
        let predicate: WherePredicate = parse_quote!(T: Clone);
        assert_eq!(predicate.bounds.len(), 1);
        assert!(parse_str::<GenericParam>("T, U").is_err());
        assert!(parse_str::<WherePredicate>("T: Clone, U: Send").is_err());
    }

    #[cfg(feature = "types")]
    #[test]
    fn generic_arg_parses() {
        use crate::path::GenericArg;
        assert!(matches!(parse_quote!('a), GenericArg::Lifetime(_)));
        assert!(matches!(parse_quote!(T), GenericArg::Type(_)));
        assert!(matches!(parse_quote!(3), GenericArg::Const(_)));
        assert!(matches!(parse_quote!(Item = u8), GenericArg::Binding(_)));
        assert!(matches!(parse_quote!(_), GenericArg::Infer(_)));
        assert!(parse_str::<GenericArg>("").is_err());
    }

    #[cfg(feature = "types")]
    #[test]
    fn a_bad_stream_is_an_error_not_a_value() {
        use crate::ty::Type;
        assert!(parse_str::<Type>("Vec<").is_err());
    }
}
