use proc_macro2::{Span, TokenStream};
use quote::ToTokens;
use std::fmt::Display;
use winnow_syn::SpanError;

/// One or more errors, each over a range of tokens, as `syn::Error` combines them.
pub struct Error(Vec<(Span, Span, String)>);

pub type Result<T> = std::result::Result<T, Error>;

impl Error {
    pub fn new(span: Span, message: impl Display) -> Self {
        Error(vec![(span, span, message.to_string())])
    }

    /// From the first to the last token of `tokens`.
    pub fn new_spanned(tokens: impl ToTokens, message: impl Display) -> Self {
        let mut tokens = tokens.into_token_stream().into_iter();
        let start = tokens
            .next()
            .map_or_else(Span::call_site, |token| token.span());
        let end = tokens.last().map_or(start, |token| token.span());
        Error(vec![(start, end, message.to_string())])
    }

    pub fn combine(&mut self, other: Error) {
        self.0.extend(other.0);
    }

    pub fn to_compile_error(&self) -> TokenStream {
        self.0
            .iter()
            .map(|(start, end, message)| {
                winnow_syn::error::compile_error_ranged(*start, *end, message.clone(), None)
            })
            .collect()
    }
}

impl From<SpanError> for Error {
    fn from(error: SpanError) -> Self {
        let rendered = winnow_syn::error::render(&error);
        let end = rendered.end.unwrap_or(rendered.span);
        Error(vec![(rendered.span, end, rendered.message())])
    }
}
