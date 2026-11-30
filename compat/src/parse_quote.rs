use proc_macro2::TokenStream;

use crate::parse::{Parse, ParseStream, Parser};
use crate::punctuated::Punctuated;
use crate::Result;

/// Builds a value by parsing quoted tokens, with `quote!`'s interpolation.
///
/// # Panics
///
/// If the tokens do not parse as the expected type.
#[macro_export]
macro_rules! parse_quote {
    ($($tokens:tt)*) => {
        $crate::__private::parse_quote($crate::__private::quote::quote!($($tokens)*))
    };
}

/// Like [`parse_quote!`], with `quote_spanned!`'s `span=>`.
#[macro_export]
macro_rules! parse_quote_spanned {
    ($span:expr=> $($tokens:tt)*) => {
        $crate::__private::parse_quote(
            $crate::__private::quote::quote_spanned!($span=> $($tokens)*),
        )
    };
}

/// What [`parse_quote!`] can build: every [`Parse`] type, and some types that
/// have more than one way to be parsed.
pub trait ParseQuote: Sized {
    fn parse(input: ParseStream) -> Result<Self>;
}

impl<T: Parse> ParseQuote for T {
    fn parse(input: ParseStream) -> Result<Self> {
        T::parse(input)
    }
}

impl<T: Parse, P: Parse> ParseQuote for Punctuated<T, P> {
    fn parse(input: ParseStream) -> Result<Self> {
        Self::parse_terminated(input)
    }
}

#[doc(hidden)]
#[track_caller]
pub fn parse<T: ParseQuote>(tokens: TokenStream) -> T {
    match Parser::parse2(T::parse, tokens) {
        Ok(value) => value,
        Err(error) => panic!("{error}"),
    }
}
