use crate::buffer::{self, Input};
use crate::parse::{Parse, ParseStream};
use crate::token::{Token, TokenMarker};
use crate::{Result, Token};

/// Lets `peek(Ident)` name the type as a value.
#[doc(hidden)]
#[allow(non_snake_case)]
pub fn Ident(marker: TokenMarker) -> proc_macro2::Ident {
    match marker {}
}

/// `_` and the strict and reserved keywords, which are not identifiers.
pub(crate) fn is_keyword(name: &str) -> bool {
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

impl Parse for proc_macro2::Ident {
    fn parse(input: ParseStream) -> Result<Self> {
        input.winnow(buffer::ident)
    }
}

impl Token for proc_macro2::Ident {
    fn peek(mut input: Input<'_>) -> bool {
        buffer::ident(&mut input).is_ok()
    }
}

macro_rules! ident_from_token {
    ($($token:tt)*) => {$(
        impl From<Token![$token]> for proc_macro2::Ident {
            fn from(token: Token![$token]) -> Self {
                Self::new(stringify!($token), token.span)
            }
        }
    )*};
}

ident_from_token!(self Self super crate extern _);
