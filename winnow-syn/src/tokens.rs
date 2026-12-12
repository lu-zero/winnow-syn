//! Parsers that borrow their tokens.  `Input` clones every token it looks at.

use proc_macro2::Punct;
use winnow::combinator::{eof, terminated};
use winnow::error::ModalError;
use winnow::prelude::*;
use winnow::stream::{Stream, TokenSlice};
use winnow::token::any;

#[cfg(feature = "attrs")]
use crate::Input;
use crate::{token_vec, Delimiter, Group, Ident, Result, Span, SpanError, TokenTree};

/// The input of parsers that borrow their tokens.
pub type Tokens<'t> = TokenSlice<'t, TokenTree>;

/// Punctuation, whatever its spacing.
#[derive(Clone, Copy)]
pub struct P(pub char);

impl<'t> Parser<Tokens<'t>, &'t Punct, SpanError> for P {
    fn parse_next(&mut self, input: &mut Tokens<'t>) -> Result<&'t Punct> {
        any.verify_map(|token: &'t TokenTree| match token {
            TokenTree::Punct(punct) if punct.as_char() == self.0 => Some(punct),
            _ => None,
        })
        .parse_next(input)
    }
}

/// What the next token is, for `dispatch!`.
#[cfg(feature = "attrs")]
#[derive(Clone, Copy, PartialEq)]
pub(crate) enum Next {
    Punct(char),
    Group(Delimiter),
    Other,
    End,
}

/// Looks at the next token.  This never fails, unlike `peek(any)`, so nothing
/// makes an error when a part of the grammar is missing.
#[cfg(feature = "attrs")]
pub(crate) fn next(input: &mut Tokens<'_>) -> Result<Next> {
    Ok(match input.first() {
        Some(TokenTree::Punct(punct)) => Next::Punct(punct.as_char()),
        Some(TokenTree::Group(group)) => Next::Group(group.delimiter()),
        Some(TokenTree::Ident(_) | TokenTree::Literal(_)) => Next::Other,
        None => Next::End,
    })
}

#[cfg(feature = "attrs")]
pub(crate) fn at(input: &Tokens<'_>, c: char) -> bool {
    matches!(input.first(), Some(TokenTree::Punct(punct)) if punct.as_char() == c)
}

/// Takes `c` if it comes next, where `opt(P(c))` would make an error first.
#[cfg(feature = "attrs")]
pub(crate) fn eat(input: &mut Tokens<'_>, c: char) -> bool {
    let found = at(input, c);
    if found {
        input.next_token();
    }
    found
}

/// The same for `::`.
pub(crate) fn eat_path_sep(input: &mut Tokens<'_>) -> bool {
    let found = matches!(&**input, [TokenTree::Punct(a), TokenTree::Punct(b), ..]
        if a.as_char() == ':' && b.as_char() == ':');
    if found {
        input.next_slice(2);
    }
    found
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
#[cfg(feature = "attrs")]
pub(crate) fn borrowed<'t, T>(
    input: &mut Input<'t>,
    mut parser: impl Parser<Tokens<'t>, T, SpanError>,
) -> Result<T> {
    let mut tokens = Tokens::new(input);
    let result = parser.parse_next(&mut tokens);
    *input = tokens.peek_finish();
    result
}
