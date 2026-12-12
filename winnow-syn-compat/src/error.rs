use std::fmt::{self, Display};

use proc_macro2::{Delimiter, Group, LexError, Literal, Span, TokenStream};
use quote::{quote_spanned, ToTokens};

/// The result of a syn-style parser.
pub type Result<T> = std::result::Result<T, Error>;

/// One or more error messages, each with a span.
#[derive(Debug, Clone)]
pub struct Error {
    /// Never empty.
    messages: Vec<Message>,
}

#[derive(Debug, Clone)]
struct Message {
    start: Span,
    end: Span,
    text: String,
}

impl Error {
    /// An error at `span`.
    pub fn new(span: Span, message: impl Display) -> Self {
        Self::from_message(span, span, message.to_string())
    }

    /// An error from the first to the last token of `tokens`.
    pub fn new_spanned(tokens: impl ToTokens, message: impl Display) -> Self {
        let mut spans = tokens.into_token_stream().into_iter().map(|t| t.span());
        let start = spans.next().unwrap_or_else(Span::call_site);
        let end = spans.last().unwrap_or(start);
        Self::from_message(start, end, message.to_string())
    }

    fn from_message(start: Span, end: Span, text: String) -> Self {
        Self {
            messages: vec![Message { start, end, text }],
        }
    }

    /// The span of the first message.  Only its first token if the compiler
    /// cannot join spans.
    pub fn span(&self) -> Span {
        let Message { start, end, .. } = self.messages[0];
        start.join(end).unwrap_or(start)
    }

    /// One `compile_error!` for each message.
    pub fn to_compile_error(&self) -> TokenStream {
        self.messages
            .iter()
            .map(Message::to_compile_error)
            .collect()
    }

    /// Like [`Error::to_compile_error`], by value.
    pub fn into_compile_error(self) -> TokenStream {
        self.to_compile_error()
    }

    /// Adds the messages of `another` after the ones in `self`.
    pub fn combine(&mut self, another: Error) {
        self.messages.extend(another.messages);
    }
}

impl Message {
    /// rustc underlines from the path, at `start`, to the braces, at `end`.
    fn to_compile_error(&self) -> TokenStream {
        let mut text = Literal::string(&self.text);
        text.set_span(self.end);
        let mut braces = Group::new(Delimiter::Brace, text.into_token_stream());
        braces.set_span(self.end);
        quote_spanned!(self.start=> ::core::compile_error! #braces)
    }
}

impl Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.messages[0].text)
    }
}

impl std::error::Error for Error {}

impl From<LexError> for Error {
    fn from(error: LexError) -> Self {
        Self::new(error.span(), error)
    }
}

impl Extend<Error> for Error {
    fn extend<T: IntoIterator<Item = Error>>(&mut self, errors: T) {
        for error in errors {
            self.combine(error);
        }
    }
}

impl IntoIterator for Error {
    type Item = Error;
    type IntoIter = IntoIter;

    fn into_iter(self) -> IntoIter {
        IntoIter(self.messages.into_iter())
    }
}

/// Iterates over the messages of an [`Error`], each as its own error.
pub struct IntoIter(std::vec::IntoIter<Message>);

impl Iterator for IntoIter {
    type Item = Error;

    fn next(&mut self) -> Option<Error> {
        let message = self.0.next()?;
        Some(Error {
            messages: vec![message],
        })
    }
}

impl<'a> IntoIterator for &'a Error {
    type Item = Error;
    type IntoIter = Iter<'a>;

    fn into_iter(self) -> Iter<'a> {
        Iter(self.messages.iter())
    }
}

/// Iterates over the messages of an [`Error`], each as its own error.
pub struct Iter<'a>(std::slice::Iter<'a, Message>);

impl Iterator for Iter<'_> {
    type Item = Error;

    fn next(&mut self) -> Option<Error> {
        let message = self.0.next()?.clone();
        Some(Error {
            messages: vec![message],
        })
    }
}
