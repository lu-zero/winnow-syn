//! The syn-style parsing interface.

use std::cell::Cell;
use std::fmt::{self, Debug, Display};
use std::rc::Rc;

use proc_macro2::{Delimiter, Group, Literal, Punct, Span, TokenStream, TokenTree};
use winnow::error::ErrMode;
use winnow::ModalParser;

use crate::buffer::{
    self, enter_invisible, first_span, leave_invisible, skip_token, Entry, Input, TokenBuffer,
    TokenError,
};
use crate::punctuated::Punctuated;
use crate::token::{Token, TokenMarker};
use crate::{Error, Result};

/// A type that can be parsed from tokens.
pub trait Parse: Sized {
    /// Parses a value and leaves the rest of the tokens in `input`.
    fn parse(input: ParseStream) -> Result<Self>;
}

/// The input of a syn-style parser.
pub type ParseStream<'a> = &'a ParseBuffer<'a>;

/// A position in a token buffer.
///
/// `ParseStream` uses one lifetime for both the reference and the buffer, so
/// this type must be covariant.  It is, because only an index is in a `Cell`.
pub struct ParseBuffer<'a> {
    tokens: Input<'a>,
    position: Cell<usize>,
    /// Where to report an unexpected end of input.
    scope: Span,
    /// The first token left over in any group of this parse.  `None` in a fork,
    /// which does not have to read everything.
    unexpected: Option<Rc<Cell<Option<Span>>>>,
}

impl Drop for ParseBuffer<'_> {
    fn drop(&mut self) {
        if let (Some(unexpected), Some(span)) = (&self.unexpected, leftover(self.rest())) {
            if unexpected.get().is_none() {
                unexpected.set(Some(span));
            }
        }
    }
}

/// The span of the first token that is not an empty invisible group.
fn leftover(input: Input<'_>) -> Option<Span> {
    match enter_invisible(input).first()? {
        Entry::Tree(token) => Some(token.span()),
        Entry::Open(group, _) => Some(group.span()),
        Entry::Close => None,
    }
}

impl Display for ParseBuffer<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        Display::fmt(&remaining_tokens(&mut self.rest()), f)
    }
}

impl Debug for ParseBuffer<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        Debug::fmt(&remaining_tokens(&mut self.rest()), f)
    }
}

fn remaining_tokens(input: &mut Input<'_>) -> TokenStream {
    std::iter::from_fn(|| buffer::token_tree(input).ok()).collect()
}

impl<'a> ParseBuffer<'a> {
    pub(crate) fn rest(&self) -> Input<'a> {
        &self.tokens[self.position.get()..]
    }

    /// Runs a winnow parser.  If it fails, the position does not change.
    pub fn winnow<O>(&self, mut parser: impl ModalParser<Input<'a>, O, TokenError>) -> Result<O> {
        let mut input = self.rest();
        match parser.parse_next(&mut input) {
            Ok(value) => {
                // A combinator such as `any` can stop before a `Close`.
                let rest = leave_invisible(input);
                self.position.set(self.tokens.len() - rest.len());
                Ok(value)
            }
            Err(ErrMode::Backtrack(error) | ErrMode::Cut(error)) => Err(match error.span {
                Some(span) => Error::new(span, error.message),
                None => self.end_of_input(error.message),
            }),
            Err(ErrMode::Incomplete(_)) => Err(self.error("unexpected token")),
        }
    }

    fn end_of_input(&self, message: impl Display) -> Error {
        Error::new(
            self.scope,
            format_args!("unexpected end of input, {message}"),
        )
    }

    /// Parses a `T`.
    pub fn parse<T: Parse>(&self) -> Result<T> {
        T::parse(self)
    }

    /// Calls a parser function.
    pub fn call<T>(&'a self, function: fn(ParseStream<'a>) -> Result<T>) -> Result<T> {
        function(self)
    }

    /// Whether the next token is a `token`, such as `Token![=]`.
    pub fn peek<T: Peek>(&self, token: T) -> bool {
        let _ = token;
        T::Token::peek(self.rest())
    }

    /// Whether the token after the next is a `token`.
    pub fn peek2<T: Peek>(&self, token: T) -> bool {
        let _ = token;
        skip_token(self.rest()).is_some_and(T::Token::peek)
    }

    /// Whether the third token from here is a `token`.
    pub fn peek3<T: Peek>(&self, token: T) -> bool {
        let _ = token;
        skip_token(self.rest())
            .and_then(skip_token)
            .is_some_and(T::Token::peek)
    }

    /// Parses everything left as values separated by `separator`, which can
    /// also follow the last one.
    pub fn parse_terminated<T, P>(
        &'a self,
        parser: fn(ParseStream<'a>) -> Result<T>,
        separator: P,
    ) -> Result<Punctuated<T, P::Token>>
    where
        P: Peek,
        P::Token: Parse,
    {
        let _ = separator;
        Punctuated::parse_terminated_with(self, parser)
    }

    /// Whether nothing is left.  An empty invisible group counts as something.
    pub fn is_empty(&self) -> bool {
        self.rest().is_empty()
    }

    /// A copy that can read ahead without moving this one.
    pub fn fork(&self) -> Self {
        ParseBuffer {
            tokens: self.tokens,
            position: self.position.clone(),
            scope: self.scope,
            unexpected: None,
        }
    }

    /// An error at the next token.
    pub fn error(&self, message: impl Display) -> Error {
        match first_span(self.rest()) {
            Some(span) => Error::new(span, message),
            None => self.end_of_input(message),
        }
    }

    /// The span of the next token, or where the input ends.
    pub fn span(&self) -> Span {
        first_span(self.rest()).unwrap_or(self.scope)
    }

    /// A buffer for the contents of a group of this one.
    pub(crate) fn nested(&self, tokens: Input<'a>, scope: Span) -> Self {
        ParseBuffer {
            tokens,
            position: Cell::new(0),
            scope,
            unexpected: self.unexpected.clone(),
        }
    }
}

/// A token that can be peeked for: `Token![=]`, `Ident`, `LitStr`,
/// `token::Paren` or `Ident::peek_any`.
pub trait Peek: private::Sealed {
    #[doc(hidden)]
    type Token: Token;
}

impl<F: FnOnce(TokenMarker) -> T, T: Token> Peek for F {
    type Token = T;
}

pub(crate) mod private {
    use super::{Token, TokenMarker};

    pub trait Sealed {}

    impl<F: FnOnce(TokenMarker) -> T, T: Token> Sealed for F {}
}

impl<T: Parse> Parse for Box<T> {
    fn parse(input: ParseStream) -> Result<Self> {
        input.parse().map(Box::new)
    }
}

impl<T: Parse + Token> Parse for Option<T> {
    fn parse(input: ParseStream) -> Result<Self> {
        if T::peek(input.rest()) {
            input.parse().map(Some)
        } else {
            Ok(None)
        }
    }
}

impl Parse for TokenStream {
    fn parse(input: ParseStream) -> Result<Self> {
        input.winnow(|input: &mut Input<'_>| Ok(remaining_tokens(input)))
    }
}

impl Parse for TokenTree {
    fn parse(input: ParseStream) -> Result<Self> {
        input.winnow(buffer::token_tree)
    }
}

impl Parse for Group {
    fn parse(input: ParseStream) -> Result<Self> {
        input.winnow(buffer::any_group)
    }
}

impl Parse for Punct {
    fn parse(input: ParseStream) -> Result<Self> {
        input.winnow(buffer::punct)
    }
}

impl Parse for Literal {
    fn parse(input: ParseStream) -> Result<Self> {
        input.winnow(buffer::literal)
    }
}

/// A parser function, which must parse all of its tokens.
pub trait Parser: Sized {
    /// What the parser returns.
    type Output;

    /// Parses all of `tokens`.
    fn parse2(self, tokens: TokenStream) -> Result<Self::Output> {
        self.__parse_scoped(Span::call_site(), tokens)
    }

    /// Parses all of `tokens`.
    #[cfg(feature = "proc-macro")]
    fn parse(self, tokens: proc_macro::TokenStream) -> Result<Self::Output> {
        self.parse2(tokens.into())
    }

    /// Parses all of `source`.
    fn parse_str(self, source: &str) -> Result<Self::Output> {
        self.parse2(source.parse()?)
    }

    /// `scope` is where to report an unexpected end of input.
    #[doc(hidden)]
    fn __parse_scoped(self, scope: Span, tokens: TokenStream) -> Result<Self::Output>;
}

impl<F: FnOnce(ParseStream) -> Result<T>, T> Parser for F {
    type Output = T;

    fn __parse_scoped(self, scope: Span, tokens: TokenStream) -> Result<T> {
        let buffer = TokenBuffer::new(tokens);
        let unexpected = Rc::new(Cell::new(None));
        let state = ParseBuffer {
            tokens: buffer.begin(),
            position: Cell::new(0),
            scope,
            unexpected: Some(Rc::clone(&unexpected)),
        };
        let value = self(&state)?;
        // Dropping the state also records what it did not read.
        drop(state);
        match unexpected.get() {
            Some(span) => Err(Error::new(span, "unexpected token")),
            None => Ok(value),
        }
    }
}

pub(crate) fn parse_delimited<'a>(
    input: &ParseBuffer<'a>,
    delimiter: Delimiter,
) -> Result<(proc_macro2::extra::DelimSpan, ParseBuffer<'a>)> {
    let (span, content) = input.winnow(buffer::group(delimiter))?;
    Ok((span, input.nested(content, span.close())))
}
