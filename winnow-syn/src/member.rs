//! Feature `types`: field names and tuple indices.
//!
//! [`Member`] is a struct field's accessor, `x` or `.0`, and [`Index`] is the
//! tuple index alone.  Both are [`ToTokens`], so generated
//! code can interpolate them.

use proc_macro2::{Literal, Span, TokenStream};
use quote::ToTokens;

use crate::Ident;

/// A tuple field index: the `0` of `tuple.0`.
#[derive(Debug, Clone, Copy)]
pub struct Index {
    /// The index.
    pub index: u32,
    /// The span of the literal.
    pub span: Span,
}

impl Index {
    /// An index with its span.
    pub fn new(index: u32, span: Span) -> Self {
        Self { index, span }
    }

    /// The span of the literal.
    pub fn span(&self) -> Span {
        self.span
    }
}

impl From<u32> for Index {
    fn from(index: u32) -> Self {
        Self::new(index, Span::call_site())
    }
}

impl std::fmt::Display for Index {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.index.fmt(f)
    }
}

impl ToTokens for Index {
    fn to_tokens(&self, tokens: &mut TokenStream) {
        let mut literal = Literal::u32_unsuffixed(self.index);
        literal.set_span(self.span);
        literal.to_tokens(tokens);
    }
}

/// A field accessor: `foo.bar` has a name, `foo.0` an index.
#[derive(Debug, Clone)]
pub enum Member {
    /// A named field.
    Named(Ident),
    /// A tuple field.
    Unnamed(Index),
}

impl Member {
    /// The name of a named field.
    pub fn as_ident(&self) -> Option<&Ident> {
        match self {
            Member::Named(ident) => Some(ident),
            Member::Unnamed(_) => None,
        }
    }

    /// The span of the name or of the index literal.
    pub fn span(&self) -> Span {
        match self {
            Member::Named(ident) => ident.span(),
            Member::Unnamed(index) => index.span,
        }
    }
}

impl From<Ident> for Member {
    fn from(ident: Ident) -> Self {
        Member::Named(ident)
    }
}

impl From<Index> for Member {
    fn from(index: Index) -> Self {
        Member::Unnamed(index)
    }
}

impl ToTokens for Member {
    fn to_tokens(&self, tokens: &mut TokenStream) {
        match self {
            Member::Named(ident) => ident.to_tokens(tokens),
            Member::Unnamed(index) => index.to_tokens(tokens),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use quote::quote;

    #[test]
    fn index_keeps_its_value_and_span() {
        let index = Index::new(7, Span::call_site());
        assert_eq!(index.index, 7);
        assert_eq!(index.to_string(), "7");
        assert_eq!(quote!(#index).to_string(), "7");
        let member = Member::from(index);
        assert!(member.as_ident().is_none());
        assert!(matches!(member, Member::Unnamed(Index { index: 7, .. })));
    }

    #[test]
    fn member_emits_a_name_or_an_index() {
        let named = Member::Named(Ident::new("field", Span::call_site()));
        assert_eq!(quote!(#named).to_string(), "field");
        let unnamed = Member::Unnamed(Index::from(2));
        assert_eq!(quote!(#unnamed).to_string(), "2");
    }
}
