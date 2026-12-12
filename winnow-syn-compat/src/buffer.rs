//! The token buffer, and winnow parsers for single tokens.
//!
//! All tokens, including those inside groups, are in one slice, so the
//! contents of a group are a subslice with the same lifetime.
//!
//! Invisible groups (`Delimiter::None`) come from macro fragments such as
//! `$e:expr`. Parsers for identifiers, punctuation, literals and visible groups
//! look inside them. [`token_tree`], and [`group`] with [`Delimiter::None`],
//! take the whole group. A parser that reads the last token of an invisible
//! group also steps past the group's end, so an [`Input`] never starts with an
//! [`Entry::Close`].

use std::borrow::Cow;

use proc_macro2::extra::DelimSpan;
use proc_macro2::{Delimiter, Group, Literal, Punct, Spacing, Span, TokenStream, TokenTree};
use winnow::error::ParserError;
use winnow::Parser;

use crate::ident::is_keyword;
use crate::{Ident, Lifetime};

/// One entry of a token buffer.
#[derive(Debug, Clone)]
pub enum Entry {
    /// A token that is not a group.
    Tree(TokenTree),
    /// The start of a group, and how many entries later its `Close` is.
    Open(Group, usize),
    /// The end of a group.
    Close,
}

/// The input of every winnow parser in this crate.
pub type Input<'a> = &'a [Entry];

/// The result of a winnow parser in this crate.

/// What a parser expected, and where.
///
/// At the end of its input a parser does not know which group it is in, so it
/// leaves out the span and [`ParseBuffer`](crate::parse::ParseBuffer) adds it.
#[derive(Debug, Clone)]
pub struct TokenError {
    pub(crate) span: Option<Span>,
    pub(crate) message: Cow<'static, str>,
}

impl TokenError {
    /// An error at the first token of `input`.
    pub fn at(input: Input<'_>, message: impl Into<Cow<'static, str>>) -> Self {
        Self {
            span: first_span(input),
            message: message.into(),
        }
    }
}

impl<'a> ParserError<Input<'a>> for TokenError {
    type Inner = Self;

    fn from_input(input: &Input<'a>) -> Self {
        Self::at(input, "unexpected token")
    }

    fn into_inner(self) -> Result<Self, Self> {
        Ok(self)
    }
}

fn fail<T>(
    input: Input<'_>,
    message: impl Into<Cow<'static, str>>,
) -> winnow::Result<T, TokenError> {
    Err(TokenError::at(input, message))
}

pub(crate) struct TokenBuffer(Vec<Entry>);

impl TokenBuffer {
    pub(crate) fn new(tokens: TokenStream) -> Self {
        let mut entries = Vec::new();
        push_entries(tokens, &mut entries);
        Self(entries)
    }

    pub(crate) fn begin(&self) -> Input<'_> {
        &self.0
    }
}

fn push_entries(tokens: TokenStream, entries: &mut Vec<Entry>) {
    for token in tokens {
        let TokenTree::Group(group) = token else {
            entries.push(Entry::Tree(token));
            continue;
        };
        let open = entries.len();
        let content = group.stream();
        entries.push(Entry::Open(group, 0));
        push_entries(content, entries);
        let close = entries.len();
        if let Entry::Open(_, len) = &mut entries[open] {
            *len = close - open;
        }
        entries.push(Entry::Close);
    }
}

/// Steps out of every invisible group that ends at `input`.  Visible groups
/// are subslices without their `Close`, so any `Close` here is invisible.
pub(crate) fn leave_invisible(mut input: Input<'_>) -> Input<'_> {
    while let [Entry::Close, rest @ ..] = input {
        input = rest;
    }
    input
}

/// Steps into the invisible groups that start at `input`, and past empty ones.
pub(crate) fn enter_invisible(mut input: Input<'_>) -> Input<'_> {
    while let [Entry::Open(group, _), rest @ ..] = input {
        if group.delimiter() != Delimiter::None {
            break;
        }
        input = leave_invisible(rest);
    }
    input
}

/// The span of the first token: only the opening delimiter for a group.
pub(crate) fn first_span(input: Input<'_>) -> Option<Span> {
    match input.first()? {
        Entry::Tree(token) => Some(token.span()),
        Entry::Open(group, _) => Some(group.span_open()),
        Entry::Close => None,
    }
}

/// The first token that is not in a visible group, and the input after it.
fn next_token(input: Input<'_>) -> Option<(&TokenTree, Input<'_>)> {
    match enter_invisible(input) {
        [Entry::Tree(token), rest @ ..] => Some((token, leave_invisible(rest))),
        _ => None,
    }
}

fn next_punct(input: Input<'_>) -> Option<(&Punct, Input<'_>)> {
    match next_token(input)? {
        (TokenTree::Punct(punct), rest) if punct.as_char() != '\'' => Some((punct, rest)),
        _ => None,
    }
}

/// Skips one token for `peek2` and `peek3`.  A lifetime is one token.
pub(crate) fn skip_token(input: Input<'_>) -> Option<Input<'_>> {
    let rest = match enter_invisible(input) {
        [Entry::Tree(TokenTree::Punct(punct)), Entry::Tree(TokenTree::Ident(_)), rest @ ..]
            if is_apostrophe(punct) =>
        {
            rest
        }
        [Entry::Tree(_), rest @ ..] => rest,
        [Entry::Open(_, len), rest @ ..] => &rest[*len..],
        _ => return None,
    };
    Some(leave_invisible(rest))
}

fn is_apostrophe(punct: &Punct) -> bool {
    punct.as_char() == '\'' && punct.spacing() == Spacing::Joint
}

/// A parser for the tokens that `select` accepts.
fn token<'a, T>(
    expected: &'static str,
    select: impl Fn(&'a TokenTree) -> Option<T>,
) -> impl Parser<Input<'a>, T, TokenError> {
    move |input: &mut Input<'a>| {
        let selected = next_token(input).and_then(|(token, rest)| Some((select(token)?, rest)));
        let Some((value, rest)) = selected else {
            return fail(input, expected);
        };
        *input = rest;
        Ok(value)
    }
}

/// Parses an identifier, a keyword or `_`.
pub fn any_ident(input: &mut Input<'_>) -> winnow::Result<Ident, TokenError> {
    token("expected identifier", |token| match token {
        TokenTree::Ident(ident) => Some(ident.clone()),
        _ => None,
    })
    .parse_next(input)
}

/// Parses an identifier that is neither a keyword nor `_`.
pub fn ident(input: &mut Input<'_>) -> winnow::Result<Ident, TokenError> {
    let start = *input;
    let ident = any_ident(input)?;
    let name = ident.to_string();
    if is_keyword(&name) {
        *input = start;
        return fail(
            start,
            format!("expected identifier, found keyword `{name}`"),
        );
    }
    Ok(ident)
}

/// Parses one punctuation character, but not the `'` of a lifetime.
pub fn punct(input: &mut Input<'_>) -> winnow::Result<Punct, TokenError> {
    let Some((punct, rest)) = next_punct(input) else {
        return fail(input, "expected punctuation token");
    };
    *input = rest;
    Ok(punct.clone())
}

/// Parses a literal.  `true` and `false` are identifiers, and `-` is
/// punctuation.
pub fn literal(input: &mut Input<'_>) -> winnow::Result<Literal, TokenError> {
    token("expected literal token", |token| match token {
        TokenTree::Literal(literal) => Some(literal.clone()),
        _ => None,
    })
    .parse_next(input)
}

/// Parses a lifetime, whose name can be a keyword.
pub fn any_lifetime(input: &mut Input<'_>) -> winnow::Result<Lifetime, TokenError> {
    let start = *input;
    let apostrophe = token("expected lifetime", |token| match token {
        TokenTree::Punct(punct) if is_apostrophe(punct) => Some(punct.span()),
        _ => None,
    });
    (apostrophe, any_ident)
        .map(|(apostrophe, ident)| Lifetime { apostrophe, ident })
        .parse_next(input)
        .or_else(|_| {
            *input = start;
            fail(start, "expected lifetime")
        })
}

/// Parses a lifetime, whose name can be `static` or `_` but no other keyword.
pub fn lifetime(input: &mut Input<'_>) -> winnow::Result<Lifetime, TokenError> {
    let start = *input;
    let lifetime = any_lifetime(input)?;
    let name = lifetime.ident.to_string();
    if is_keyword(&name) && name != "static" && name != "_" {
        *input = start;
        return fail(start, format!("unexpected keyword lifetime `'{name}`"));
    }
    Ok(lifetime)
}

/// Parses a group and returns its contents, which must be parsed separately.
pub fn group<'a>(
    delimiter: Delimiter,
) -> impl Parser<Input<'a>, (DelimSpan, Input<'a>), TokenError> {
    move |input: &mut Input<'a>| {
        let start = match delimiter {
            Delimiter::None => *input,
            _ => enter_invisible(input),
        };
        match start {
            [Entry::Open(group, len), rest @ ..] if group.delimiter() == delimiter => {
                *input = leave_invisible(&rest[*len..]);
                Ok((group.delim_span(), leave_invisible(&rest[..len - 1])))
            }
            _ => fail(
                input,
                match delimiter {
                    Delimiter::Parenthesis => "expected parentheses",
                    Delimiter::Brace => "expected curly braces",
                    Delimiter::Bracket => "expected square brackets",
                    Delimiter::None => "expected invisible group",
                },
            ),
        }
    }
}

/// Parses a visible group with any delimiter.  As in syn, and unlike
/// [`group`], it does not look inside invisible groups.
pub(crate) fn any_group(input: &mut Input<'_>) -> winnow::Result<Group, TokenError> {
    match *input {
        [Entry::Open(group, len), rest @ ..] if group.delimiter() != Delimiter::None => {
            *input = leave_invisible(&rest[*len..]);
            Ok(group.clone())
        }
        _ => fail(input, "expected group token"),
    }
}

/// Parses one token tree.  An invisible group is one token tree.
pub fn token_tree(input: &mut Input<'_>) -> winnow::Result<TokenTree, TokenError> {
    let (token, rest) = match *input {
        [Entry::Tree(token), rest @ ..] => (token.clone(), rest),
        [Entry::Open(group, len), rest @ ..] => (group.clone().into(), &rest[*len..]),
        _ => return fail(input, "expected token tree"),
    };
    *input = leave_invisible(rest);
    Ok(token)
}

/// Parses the keyword `text`.
pub(crate) fn keyword<'a>(text: &'static str) -> impl Parser<Input<'a>, Span, TokenError> {
    move |input: &mut Input<'a>| match next_token(input) {
        Some((TokenTree::Ident(ident), rest)) if ident == text => {
            *input = rest;
            Ok(ident.span())
        }
        _ => fail(input, format!("expected `{text}`")),
    }
}

pub(crate) fn peek_keyword(input: Input<'_>, text: &str) -> bool {
    matches!(next_token(input), Some((TokenTree::Ident(ident), _)) if ident == text)
}

/// Matches `text`, whose characters must all be joint except the last.  `Err`
/// is the span of the first punctuation character, if there is one.
fn match_puncts<'a, const N: usize>(
    mut input: Input<'a>,
    text: &str,
) -> Result<([Span; N], Input<'a>), Option<Span>> {
    let mut spans = [Span::call_site(); N];
    let mut first = None;
    for (i, (ch, span)) in text.chars().zip(&mut spans).enumerate() {
        match next_punct(input) {
            Some((punct, rest))
                if punct.as_char() == ch && (i + 1 == N || punct.spacing() == Spacing::Joint) =>
            {
                if i == 0 {
                    first = Some(punct.span());
                }
                *span = punct.span();
                input = rest;
            }
            Some((punct, _)) => return Err(first.or(Some(punct.span()))),
            None => return Err(first),
        }
    }
    Ok((spans, input))
}

/// Parses the `N` punctuation characters of `text`.
pub(crate) fn puncts<'a, const N: usize>(
    text: &'static str,
) -> impl Parser<Input<'a>, [Span; N], TokenError> {
    move |input: &mut Input<'a>| match match_puncts(input, text) {
        Ok((spans, rest)) => {
            *input = rest;
            Ok(spans)
        }
        Err(span) => Err(TokenError {
            span: span.or_else(|| first_span(input)),
            message: format!("expected `{text}`").into(),
        }),
    }
}

pub(crate) fn peek_puncts<const N: usize>(input: Input<'_>, text: &str) -> bool {
    match_puncts::<N>(input, text).is_ok()
}

pub(crate) fn peek_group(input: Input<'_>, delimiter: Delimiter) -> bool {
    matches!(enter_invisible(input), [Entry::Open(group, _), ..] if group.delimiter() == delimiter)
}
