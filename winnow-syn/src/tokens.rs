//! Parsers that borrow their tokens.  `Input` clones every token it looks at.

#[cfg(feature = "expr")]
use proc_macro2::Literal;
use proc_macro2::{Punct, TokenStream};
use winnow::error::ModalError;
use winnow::prelude::*;
use winnow::stream::{Stream, TokenSlice};

use crate::Input;
use crate::{token_vec, Delimiter, Group, Ident, Result, Span, SpanError, TokenTree};

/// The input of parsers that borrow their tokens.
pub type Tokens<'t> = TokenSlice<'t, TokenTree>;

/// Punctuation, whatever its spacing.
#[derive(Clone, Copy)]
pub struct P(pub char);

impl<'t> Parser<Tokens<'t>, &'t Punct, SpanError> for P {
    fn parse_next(&mut self, input: &mut Tokens<'t>) -> Result<&'t Punct> {
        let Some(TokenTree::Punct(punct)) = input.peek_token() else {
            return Err(SpanError::at(input, "token"));
        };
        if punct.as_char() != self.0 {
            return Err(SpanError::at(input, "token"));
        }
        advance(input);
        Ok(punct)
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
        advance(input);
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
    let Some(TokenTree::Ident(ident)) = input.peek_token() else {
        return Err(SpanError::at(input, "token"));
    };
    advance(input);
    Ok(ident)
}

/// A literal, as [`crate::literal`] but borrowing the token.
#[cfg(feature = "expr")]
pub(crate) fn literal<'t>(input: &mut Tokens<'t>) -> Result<&'t Literal> {
    let Some(TokenTree::Literal(literal)) = input.peek_token() else {
        return Err(SpanError::at(input, "token"));
    };
    advance(input);
    Ok(literal)
}

/// A keyword identifier, as [`crate::keyword`] but borrowing the token.
#[cfg(feature = "types")]
pub(crate) fn keyword<'t>(kw: &'static str) -> impl Parser<Tokens<'t>, &'t Ident, SpanError> {
    move |input: &mut Tokens<'t>| {
        let Some(TokenTree::Ident(ident)) = input.peek_token() else {
            return Err(SpanError::at(input, "token"));
        };
        if ident != kw {
            return Err(SpanError::at(input, "token"));
        }
        advance(input);
        Ok(ident)
    }
}

pub(crate) fn group<'t>(delimiter: Delimiter) -> impl Parser<Tokens<'t>, &'t Group, SpanError> {
    move |input: &mut Tokens<'t>| {
        let Some(TokenTree::Group(group)) = input.peek_token() else {
            return Err(SpanError::at(input, "token"));
        };
        if group.delimiter() != delimiter {
            return Err(SpanError::at(input, "token"));
        }
        advance(input);
        Ok(group)
    }
}

/// [`crate::angle_args`] for borrowed tokens: the tokens inside the `<…>` at
/// the head of `input`, consuming through its `>`.
#[cfg(feature = "types")]
pub(crate) fn angle_args<'t>(input: &mut Tokens<'t>) -> Result<&'t [TokenTree]> {
    if !matches!(input.first(), Some(TokenTree::Punct(p)) if p.as_char() == '<') {
        return Err(SpanError::at(input, "token"));
    }
    let tokens = input.peek_finish();
    let mut angles = crate::Angles::default();
    angles.step(&tokens[0]);
    let mut seen = 1;
    while let Some(tt) = tokens.get(seen) {
        angles.step(tt);
        seen += 1;
        if angles.depth == 0 {
            input.next_slice(seen);
            return Ok(&tokens[1..seen - 1]);
        }
    }
    input.next_slice(tokens.len());
    Err(SpanError::at(input, "`>`"))
}

/// [`crate::raw_until_comma`] for borrowed tokens.
#[cfg(feature = "attrs")]
pub(crate) fn raw_until_comma(input: &mut Tokens<'_>) -> Result<TokenStream> {
    let mut out = TokenStream::new();
    let mut angles = crate::Angles::default();
    while let Some(tt) = input.peek_token() {
        if angles.depth == 0 && crate::is_comma(tt) {
            break;
        }
        angles.step(tt);
        out.extend(std::iter::once(tt.clone()));
        advance(input);
    }
    Ok(out)
}

/// Whether the input starts with a compiler builtin invocation:
/// `builtin # name (…)` or `k#name(…)`, where current rustc and proc-macro2
/// 1.0.112 pass `k#name` as one identifier token.
#[cfg(any(feature = "expr", feature = "types"))]
pub(crate) fn peek_builtin(input: &Tokens<'_>) -> bool {
    let Some(TokenTree::Ident(ident)) = input.first() else {
        return false;
    };
    match input.get(1) {
        Some(TokenTree::Punct(p)) if p.as_char() == '#' => ident == "builtin",
        // The string is only needed next to a parenthesis, so a plain path or
        // operator never pays for it.
        Some(TokenTree::Group(g)) if g.delimiter() == Delimiter::Parenthesis => {
            let text = ident.to_string();
            text.strip_prefix("k#").is_some_and(is_builtin_name)
        }
        _ => false,
    }
}

/// Consume a builtin invocation that [`peek_builtin`] accepted, keeping its
/// tokens; what is inside the parentheses is not parsed.
#[cfg(any(feature = "expr", feature = "types"))]
pub(crate) fn builtin_tokens(input: &mut Tokens<'_>) -> Result<TokenStream> {
    let mut out = TokenStream::new();
    let old = matches!(input.first(), Some(TokenTree::Ident(i)) if i == "builtin");
    take_token(
        input,
        &mut out,
        |tt| matches!(tt, TokenTree::Ident(_)),
        "a builtin invocation",
    )?;
    if old {
        take_token(
            input,
            &mut out,
            |tt| matches!(tt, TokenTree::Punct(p) if p.as_char() == '#'),
            "`#`",
        )?;
        take_token(
            input,
            &mut out,
            |tt| matches!(tt, TokenTree::Ident(_)),
            "a builtin name",
        )?;
    }
    take_token(
        input,
        &mut out,
        |tt| matches!(tt, TokenTree::Group(g) if g.delimiter() == Delimiter::Parenthesis),
        "builtin arguments",
    )?;
    Ok(out)
}

/// Take the next token when it is of the wanted kind, keeping it in `out`.
#[cfg(any(feature = "expr", feature = "types"))]
fn take_token(
    input: &mut Tokens<'_>,
    out: &mut TokenStream,
    kind: fn(&TokenTree) -> bool,
    expected: &'static str,
) -> Result<()> {
    match input.first() {
        Some(tt) if kind(tt) => {
            out.extend(std::iter::once(tt.clone()));
            advance(input);
            Ok(())
        }
        _ => Err(SpanError::at(input, expected)),
    }
}

/// The Rust reference's keywords, sorted for [`is_builtin_name`].
#[cfg(any(feature = "expr", feature = "types"))]
const KEYWORDS: &[&str] = &[
    "Self", "_", "abstract", "as", "async", "await", "become", "box", "break", "const", "continue",
    "crate", "do", "dyn", "else", "enum", "extern", "false", "final", "fn", "for", "if", "impl",
    "in", "let", "loop", "macro", "match", "mod", "move", "mut", "override", "priv", "pub", "ref",
    "return", "self", "static", "struct", "super", "trait", "true", "try", "type", "typeof",
    "unsafe", "unsized", "use", "virtual", "where", "while", "yield",
];

/// Whether `name` can follow `k#`: an identifier, not one of the Rust
/// reference's keywords. A binary search keeps the list out of the code.
#[cfg(any(feature = "expr", feature = "types"))]
fn is_builtin_name(name: &str) -> bool {
    !name.is_empty() && KEYWORDS.binary_search(&name).is_err()
}

/// Parses all of `tokens`, which are followed by `end`.  Its errors are
/// committed.
pub(crate) fn parse_inside<T>(
    tokens: &[TokenTree],
    end: Span,
    leftover: &'static str,
    mut parser: impl FnMut(&mut Tokens<'_>) -> Result<T>,
) -> Result<T> {
    let mut input = Tokens::new(tokens);
    let out = parser(&mut input).map_err(|error| error.at_eof(end).cut())?;
    match input.first() {
        None => Ok(out),
        Some(token) => Err(SpanError::unexpected(token.span(), leftover)),
    }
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

/// Runs a `Tokens` parser for a caller that still has an [`Input`], advancing
/// the `Input` by what the parser read.
pub(crate) fn with_tokens<'t, T>(
    input: &mut Input<'t>,
    parser: impl FnOnce(&mut Tokens<'t>) -> T,
) -> T {
    let mut tokens = Tokens::new(input);
    let out = parser(&mut tokens);
    finish_tokens(input, &tokens);
    out
}

/// Advances `input` past what was read from it, leaving the unread tokens.
fn finish_tokens<'t>(input: &mut Input<'t>, tokens: &Tokens<'t>) {
    *input = tokens.peek_finish();
}

/// Runs a parser of borrowed tokens for a caller that still has an [`Input`].
pub fn borrowed<'t, T>(
    input: &mut Input<'t>,
    mut parser: impl Parser<Tokens<'t>, T, SpanError>,
) -> Result<T> {
    with_tokens(input, |tokens| parser.parse_next(tokens))
}

/// One position of the [`rewrite`]/[`fold`] scan.
enum Step<'t, O> {
    /// The rule matched and advanced; the cursor is past it.
    Matched(O, Tokens<'t>),
    /// The rule did not match here: backtrack.
    NoMatch,
}

/// Tries `rule` on a copy of `input`, so only a match that consumed tokens is
/// committed.  `stalled` is the message for a match that consumed none.
fn scan_step<'t, O>(
    input: &Tokens<'t>,
    rule: &mut impl Parser<Tokens<'t>, O, SpanError>,
    stalled: &'static str,
) -> Result<Step<'t, O>> {
    let mut probe = input.clone();
    let before = probe.eof_offset();
    match rule.parse_next(&mut probe) {
        Ok(value) if probe.eof_offset() < before => Ok(Step::Matched(value, probe)),
        Ok(_) => {
            let span = input
                .peek_token()
                .map_or_else(Span::call_site, |t| t.span());
            Err(SpanError::new_owned(span, stalled).cut())
        }
        Err(error) if error.is_cut() => Err(error),
        Err(_) => Ok(Step::NoMatch),
    }
}

/// Rewrites every match of `rule`, copying the tokens it does not match.
///
/// The rule is tried at each position of a [`Tokens`] stream.  When it succeeds
/// it must consume at least one token, and `replacement` gets its output;
/// otherwise the next token is copied unchanged, spans included.  A committed
/// error stops the rewrite, so a rule should `cut` once the tokens can only
/// mean its construct.
///
/// Groups are opaque: the rule decides how deep to go, which is how a caller
/// skips nested items that a visitor would prune.
///
/// ```
/// use quote::ToTokens;
/// use winnow::prelude::*;
/// use winnow_syn::{rewrite, P, SpanError, TokenStream, TokenTree, Tokens};
///
/// fn commas_as_semicolons(tokens: TokenStream) -> Result<TokenStream, SpanError> {
///     let all: Vec<TokenTree> = tokens.into_iter().collect();
///     let mut input = Tokens::new(&all);
///     let out = rewrite(P(','), |_| ';'.to_token_stream()).parse_next(&mut input);
///     out
/// }
/// ```
pub fn rewrite<'t, O>(
    mut rule: impl Parser<Tokens<'t>, O, SpanError>,
    mut replacement: impl FnMut(O) -> TokenStream,
) -> impl Parser<Tokens<'t>, TokenStream, SpanError> {
    move |input: &mut Tokens<'t>| {
        let mut out = TokenStream::new();
        while input.eof_offset() > 0 {
            match scan_step(
                input,
                &mut rule,
                "rewrite rule matched without consuming tokens",
            )? {
                Step::Matched(value, rest) => {
                    out.extend(replacement(value));
                    *input = rest;
                }
                Step::NoMatch => {
                    let token = input.next_token().expect("not at the end");
                    out.extend(std::iter::once(token.clone()));
                }
            }
        }
        Ok(out)
    }
}

/// A parser over [`Input`] as one over [`Tokens`], advancing the tokens by
/// what it read.
///
/// This lets a `Tokens` grammar, such as
/// [`Punctuated::parse_terminated`](crate::punctuated::Punctuated::parse_terminated),
/// drive the older `Input` parsers:
///
/// ```
/// use winnow::prelude::*;
/// use winnow_syn::tokens::{from_input, P};
/// use winnow_syn::punctuated::Punctuated;
///
/// let all: Vec<_> = "a, b".parse::<proc_macro2::TokenStream>().unwrap().into_iter().collect();
/// let mut input = winnow_syn::Tokens::new(&all);
/// let list = Punctuated::<winnow_syn::path::Path, _>::parse_terminated(
///     from_input(winnow_syn::path::path),
///     P(','),
/// )
/// .parse_next(&mut input)
/// .unwrap();
/// assert_eq!(list.len(), 2);
/// assert!(input.is_empty());
/// ```
pub fn from_input<'t, T>(
    mut parser: impl Parser<Input<'t>, T, SpanError>,
) -> impl Parser<Tokens<'t>, T, SpanError> {
    move |input: &mut Tokens<'t>| {
        let remaining: Input<'t> = input.peek_finish();
        let mut slice = remaining;
        let out = match parser.parse_next(&mut slice) {
            Ok(out) => out,
            Err(error) => return Err(error),
        };
        advance_tokens(input, remaining.len() - slice.len());
        Ok(out)
    }
}

/// Skips `count` tokens, which the caller has already matched.
#[inline]
pub(crate) fn advance_tokens<'t>(input: &mut Tokens<'t>, count: usize) -> &'t [TokenTree] {
    input.next_slice(count)
}

/// Consumes the next token, one shared body instead of an inlined copy per call.
#[inline]
pub(crate) fn advance(input: &mut Tokens<'_>) {
    input.next_token();
}

/// Folds every match of `rule` into an accumulator, skipping the rest.
///
/// The same contract as [`rewrite`]: the rule must consume when it succeeds,
/// a backtracking error means "not a match here", and a committed error stops
/// the fold.  The accumulator is cloned from `init` on each call, so the
/// parser stays reusable.
pub fn fold<'t, O, A>(
    mut rule: impl Parser<Tokens<'t>, O, SpanError>,
    init: A,
    mut f: impl FnMut(&mut A, O),
) -> impl Parser<Tokens<'t>, A, SpanError>
where
    A: Clone,
{
    move |input: &mut Tokens<'t>| {
        let mut acc = init.clone();
        while input.eof_offset() > 0 {
            match scan_step(
                input,
                &mut rule,
                "fold rule matched without consuming tokens",
            )? {
                Step::Matched(value, rest) => {
                    f(&mut acc, value);
                    *input = rest;
                }
                Step::NoMatch => {
                    advance(input);
                }
            }
        }
        Ok(acc)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use winnow::combinator::opt;

    fn token_vec(tokens: TokenStream) -> Vec<TokenTree> {
        tokens.into_iter().collect()
    }

    #[test]
    fn rewrite_replaces_matches_and_copies_the_rest() {
        let all = token_vec(quote::quote! { a + b + c });
        let mut input = Tokens::new(&all);
        let out = rewrite(P('+'), |_| quote::quote!(-))
            .parse_next(&mut input)
            .unwrap();
        assert_eq!(out.to_string(), quote::quote! { a - b - c }.to_string());
        assert_eq!(input.eof_offset(), 0);
    }

    #[test]
    fn fold_collects_matches_and_skips_the_rest() {
        let all = token_vec(quote::quote! { a + b + c });
        let mut input = Tokens::new(&all);
        let idents = fold(ident, Vec::new(), |acc, ident| acc.push(ident.to_string()))
            .parse_next(&mut input)
            .unwrap();
        assert_eq!(idents, ["a", "b", "c"]);
    }

    fn plus_then_cut(input: &mut Tokens<'_>) -> Result<()> {
        P('+').parse_next(input)?;
        Err(SpanError::new_owned(Span::call_site(), "boom").cut())
    }

    #[test]
    fn a_committed_error_stops_the_rewrite() {
        let all = token_vec(quote::quote! { a + b });
        let mut input = Tokens::new(&all);
        let error = rewrite(plus_then_cut, |_| TokenStream::new())
            .parse_next(&mut input)
            .unwrap_err();
        assert!(error.is_cut());
        assert_eq!(error.message(), "boom");
    }

    #[test]
    fn a_rule_that_does_not_consume_is_an_error() {
        let all = token_vec(quote::quote! { a });
        let mut input = Tokens::new(&all);
        let error = rewrite(opt(P('+')), |_| TokenStream::new())
            .parse_next(&mut input)
            .unwrap_err();
        assert!(error.is_cut());
    }

    #[test]
    fn a_fold_rule_that_does_not_consume_is_an_error() {
        let all = token_vec(quote::quote! { a });
        let mut input = Tokens::new(&all);
        let error = fold(opt(P('+')), Vec::new(), |acc, _| acc.push(()))
            .parse_next(&mut input)
            .unwrap_err();
        assert!(error.is_cut());
        assert_eq!(
            error.message(),
            "fold rule matched without consuming tokens"
        );
    }

    #[test]
    fn from_input_advances_by_what_was_read() {
        let all = crate::token_vec("a b".parse().unwrap());
        let mut input = Tokens::new(&all);
        let mut parser = from_input(crate::ident);
        let first = parser.parse_next(&mut input).unwrap();
        assert_eq!(first.to_string(), "a");
        assert_eq!(input.len(), 1);
    }

    #[test]
    fn borrowed_runs_tokens_parsers_on_input() {
        let all = crate::token_vec("a b".parse().unwrap());
        let mut input: Input<'_> = &all;
        let first = borrowed(&mut input, crate::grammar::ident).unwrap();
        assert_eq!(first.to_string(), "a");
        assert_eq!(input.len(), 1);
    }

    #[cfg(feature = "expr")]
    #[test]
    fn punctuated_drives_an_input_parser() {
        let all = crate::token_vec("a, b, c".parse().unwrap());
        let mut input = Tokens::new(&all);
        let mut parser = crate::punctuated::Punctuated::<crate::expr::Expr, _>::parse_terminated(
            from_input(crate::expr::expr),
            P(','),
        );
        let list = parser.parse_next(&mut input).unwrap();
        assert_eq!(list.len(), 3);
        assert!(input.is_empty());
    }
}
