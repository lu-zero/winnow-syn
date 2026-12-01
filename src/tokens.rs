//! Parsers that borrow their tokens.  `Input` clones every token it looks at.

use proc_macro2::Punct;
use winnow::combinator::{eof, terminated};
use winnow::error::ModalError;
use winnow::prelude::*;
use winnow::stream::{Stream, TokenSlice};
use winnow::token::any;

use crate::{token_vec, Delimiter, Group, Ident, Input, Result, Span, SpanError, TokenTree};

pub(crate) type Tokens<'t> = TokenSlice<'t, TokenTree>;

/// Punctuation, whatever its spacing.
#[derive(Clone, Copy)]
pub(crate) struct P(pub(crate) char);

impl<'t> Parser<Tokens<'t>, &'t Punct, SpanError> for P {
    fn parse_next(&mut self, input: &mut Tokens<'t>) -> Result<&'t Punct> {
        any.verify_map(|token: &'t TokenTree| match token {
            TokenTree::Punct(punct) if punct.as_char() == self.0 => Some(punct),
            _ => None,
        })
        .parse_next(input)
    }
}

pub(crate) fn path_sep(input: &mut Tokens<'_>) -> Result<()> {
    (P(':'), P(':')).void().parse_next(input)
}

pub(crate) fn ident<'t>(input: &mut Tokens<'t>) -> Result<&'t Ident> {
    any.verify_map(|token: &'t TokenTree| match token {
        TokenTree::Ident(ident) => Some(ident),
        _ => None,
    })
    .parse_next(input)
}

pub(crate) fn group<'t>(delimiter: Delimiter) -> impl Parser<Tokens<'t>, &'t Group, SpanError> {
    move |input: &mut Tokens<'t>| {
        any.verify_map(|token: &'t TokenTree| match token {
            TokenTree::Group(group) if group.delimiter() == delimiter => Some(group),
            _ => None,
        })
        .parse_next(input)
    }
}

/// Parses all of `tokens`, which are followed by `end`.  Its errors are
/// committed.
pub(crate) fn parse_inside<T>(
    tokens: &[TokenTree],
    end: Span,
    leftover: &'static str,
    parser: impl FnMut(&mut Tokens<'_>) -> Result<T>,
) -> Result<T> {
    terminated(parser, eof.context(leftover))
        .parse_next(&mut Tokens::new(tokens))
        .map_err(|error| error.or_at(end).cut())
}

/// A group whose contents are all read by `inner`.
pub(crate) fn inside<'t, T>(
    delimiter: Delimiter,
    leftover: &'static str,
    mut inner: impl FnMut(&mut Tokens<'_>) -> Result<T>,
) -> impl Parser<Tokens<'t>, T, SpanError> {
    move |input: &mut Tokens<'t>| {
        let group = group(delimiter).parse_next(input)?;
        let tokens = token_vec(group.stream());
        parse_inside(&tokens, group.span_close(), leftover, &mut inner)
    }
}

/// Runs a parser of borrowed tokens for a caller that still has an `Input`.
pub(crate) fn borrowed<'t, T>(
    input: &mut Input<'t>,
    mut parser: impl Parser<Tokens<'t>, T, SpanError>,
) -> Result<T> {
    let mut tokens = Tokens::new(input);
    let result = parser.parse_next(&mut tokens);
    *input = tokens.peek_finish();
    result
}
