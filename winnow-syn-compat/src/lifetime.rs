use std::cmp::Ordering;
use std::fmt::{self, Display};
use std::hash::{Hash, Hasher};

use proc_macro2::{Punct, Spacing, Span, TokenStream};
use quote::{ToTokens, TokenStreamExt};

use crate::buffer::{self, Input};
use crate::parse::{Parse, ParseStream};
use crate::token::{Token, TokenMarker};
use crate::{Ident, Result};

/// A lifetime: `'a`.  Comparisons only use the name.
#[derive(Debug, Clone)]
pub struct Lifetime {
    /// The span of the `'`.
    pub apostrophe: Span,
    /// The name, without the `'`.
    pub ident: Ident,
}

impl Lifetime {
    /// A lifetime from its name, including the `'`.
    ///
    /// # Panics
    ///
    /// If `symbol` is not a `'` and a valid identifier.
    pub fn new(symbol: &str, span: Span) -> Self {
        let Some(name) = symbol.strip_prefix('\'') else {
            panic!("a lifetime name must start with an apostrophe, got {symbol:?}");
        };
        Self {
            apostrophe: span,
            ident: Ident::new(name, span),
        }
    }

    /// The span of the whole lifetime, or of the `'` if the compiler cannot
    /// join spans.
    pub fn span(&self) -> Span {
        self.apostrophe
            .join(self.ident.span())
            .unwrap_or(self.apostrophe)
    }

    /// Sets the span of the `'` and the name.
    pub fn set_span(&mut self, span: Span) {
        self.apostrophe = span;
        self.ident.set_span(span);
    }

    /// Parses a lifetime, whose name can be a keyword.
    pub fn parse_any(input: ParseStream) -> Result<Self> {
        input.winnow(buffer::any_lifetime)
    }
}

impl Display for Lifetime {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "'{}", self.ident)
    }
}

impl PartialEq for Lifetime {
    fn eq(&self, other: &Self) -> bool {
        self.ident == other.ident
    }
}

impl Eq for Lifetime {}

impl PartialOrd for Lifetime {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for Lifetime {
    fn cmp(&self, other: &Self) -> Ordering {
        self.ident.cmp(&other.ident)
    }
}

impl Hash for Lifetime {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.ident.hash(state);
    }
}

impl ToTokens for Lifetime {
    fn to_tokens(&self, tokens: &mut TokenStream) {
        let mut apostrophe = Punct::new('\'', Spacing::Joint);
        apostrophe.set_span(self.apostrophe);
        tokens.append(apostrophe);
        self.ident.to_tokens(tokens);
    }
}

impl Parse for Lifetime {
    fn parse(input: ParseStream) -> Result<Self> {
        input.winnow(buffer::lifetime)
    }
}

impl Token for Lifetime {
    fn peek(mut input: Input<'_>) -> bool {
        buffer::any_lifetime(&mut input).is_ok()
    }
}

/// Lets `peek(Lifetime)` name the type as a value.
#[doc(hidden)]
#[allow(non_snake_case)]
pub fn Lifetime(marker: TokenMarker) -> Lifetime {
    match marker {}
}
