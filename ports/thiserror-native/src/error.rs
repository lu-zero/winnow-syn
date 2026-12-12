use proc_macro2::{Span, TokenStream};
use quote::ToTokens;
use std::fmt::Display;
use winnow_syn::SpanError;

/// An error over a range of tokens.  rustc underlines from `start` to `end`.
pub struct Error {
    start: Span,
    end: Span,
    message: String,
}

pub type Result<T> = std::result::Result<T, Error>;

impl Error {
    pub fn new(span: Span, message: impl Display) -> Self {
        Error {
            start: span,
            end: span,
            message: message.to_string(),
        }
    }

    /// From the first to the last token of `tokens`.
    pub fn new_spanned(tokens: impl ToTokens, message: impl Display) -> Self {
        let mut tokens = tokens.into_token_stream().into_iter();
        let start = tokens
            .next()
            .map_or_else(Span::call_site, |token| token.span());
        let end = tokens.last().map_or(start, |token| token.span());
        Error {
            start,
            end,
            message: message.to_string(),
        }
    }

    pub fn new2(start: Span, end: Span, message: impl Display) -> Self {
        Error {
            start,
            end,
            message: message.to_string(),
        }
    }

    pub fn to_compile_error(&self) -> TokenStream {
        winnow_syn::error::compile_error_ranged(self.start, self.end, self.message.clone(), None)
    }
}

impl From<SpanError> for Error {
    fn from(error: SpanError) -> Self {
        Error::new(error.span, winnow_syn::error::render(&error).message())
    }
}
