//! Extra methods for identifiers.

use crate::buffer::{self, Input};
use crate::parse::{private::Sealed, ParseStream, Peek};
use crate::token::Token;
use crate::{Ident, Result};

/// Extra methods for [`Ident`].
pub trait IdentExt: Sized {
    /// Parses an identifier, a keyword or `_`.
    fn parse_any(input: ParseStream) -> Result<Self>;

    /// Lets `peek(Ident::peek_any)` accept keywords and `_`.
    #[allow(non_upper_case_globals)]
    const peek_any: PeekAny = PeekAny(());

    /// The identifier without its `r#`.
    fn unraw(&self) -> Ident;
}

impl IdentExt for Ident {
    fn parse_any(input: ParseStream) -> Result<Self> {
        input.winnow(buffer::any_ident)
    }

    fn unraw(&self) -> Ident {
        match self.to_string().strip_prefix("r#") {
            Some(name) => Ident::new(name, self.span()),
            None => self.clone(),
        }
    }
}

/// The type of [`IdentExt::peek_any`].
#[derive(Clone, Copy)]
pub struct PeekAny(());

impl Sealed for PeekAny {}

impl Peek for PeekAny {
    type Token = AnyIdent;
}

#[doc(hidden)]
pub struct AnyIdent(());

impl Token for AnyIdent {
    fn peek(mut input: Input<'_>) -> bool {
        buffer::any_ident(&mut input).is_ok()
    }
}
