//! Parsing tokens.  Most tests use `proc_macro2`, whose tokens are foreign
//! types.

use std::cell::Cell;

use proc_macro2::{Delimiter, Group, Ident, Literal, Punct, Span, TokenStream, TokenTree};
use winnow::combinator::{
    alt, cut_err, dispatch, empty, expression, fail, opt, peek, preceded, repeat, separated,
    separated_pair, seq, terminated, Infix, Prefix,
};
use winnow::error::{AddContext, ModalError, ParserError};
use winnow::prelude::*;
use winnow::stream::{Stream, TokenSlice};
use winnow::token::{any, one_of, rest, take_till};

type Tokens<'t> = TokenSlice<'t, TokenTree>;
type Result<T> = winnow::Result<T, Error>;

#[derive(Clone, Debug)]
struct Error {
    /// `None` at the end of the input: only the caller knows what comes next.
    span: Option<Span>,
    expected: &'static str,
    cut: bool,
}

impl<'t> ParserError<Tokens<'t>> for Error {
    type Inner = Self;

    fn from_input(input: &Tokens<'t>) -> Self {
        Self { span: input.first().map(TokenTree::span), expected: "token", cut: false }
    }

    fn is_backtrack(&self) -> bool {
        !self.cut
    }

    fn into_inner(self) -> std::result::Result<Self, Self> {
        Ok(self)
    }
}

impl ModalError for Error {
    fn cut(self) -> Self {
        Self { cut: true, ..self }
    }

    fn backtrack(self) -> Self {
        Self { cut: false, ..self }
    }
}

impl<'t> AddContext<Tokens<'t>> for Error {
    fn add_context(
        self,
        input: &Tokens<'t>,
        start: &<Tokens<'t> as Stream>::Checkpoint,
        expected: &'static str,
    ) -> Self {
        // Only name what was expected if nothing was consumed, so that an
        // error inside of it keeps its own name.
        // Only `Copy` if the tokens are.  This does not clone any token.
        let mut at_start = input.clone();
        at_start.reset(start);
        if input.eof_offset() == at_start.eof_offset() {
            Self { expected, ..self }
        } else {
            self
        }
    }
}

// ---- tokens ----

fn ident<'t>(input: &mut Tokens<'t>) -> Result<&'t Ident> {
    any.verify_map(|token: &'t TokenTree| match token {
        TokenTree::Ident(ident) => Some(ident),
        _ => None,
    })
    .context("identifier")
    .parse_next(input)
}

fn literal<'t>(input: &mut Tokens<'t>) -> Result<&'t Literal> {
    any.verify_map(|token: &'t TokenTree| match token {
        TokenTree::Literal(literal) => Some(literal),
        _ => None,
    })
    .context("literal")
    .parse_next(input)
}

/// The next token, which is not consumed.  It gives `dispatch!` the type of the
/// token: with `peek(any)`, the patterns make it guess `TokenTree`.
fn next<'t>(input: &mut Tokens<'t>) -> Result<&'t TokenTree> {
    peek(any).parse_next(input)
}

/// A type that implements `Parser` can be used as it is, like `char` and
/// `&str`.
#[derive(Clone, Copy)]
struct P(char);

impl<'t> Parser<Tokens<'t>, &'t Punct, Error> for P {
    fn parse_next(&mut self, input: &mut Tokens<'t>) -> Result<&'t Punct> {
        any.verify_map(|token: &'t TokenTree| match token {
            TokenTree::Punct(punct) if punct.as_char() == self.0 => Some(punct),
            _ => None,
        })
        .parse_next(input)
    }
}

/// Parses all of `tokens`.  An error at their end points to `end`.
///
/// The tokens are local, so `parser` has to work for every lifetime.  A function
/// or a closure does, but `.map(..)` and the other adapters name one input
/// type, and so one lifetime.  Callers put them in a closure.
fn parse_all<T>(
    tokens: TokenStream,
    end: Span,
    mut parser: impl FnMut(&mut Tokens<'_>) -> Result<T>,
) -> Result<T> {
    let tokens: Vec<TokenTree> = tokens.into_iter().collect();
    parser.parse(Tokens::new(&tokens)).map_err(|error| {
        let error = error.into_inner();
        Error { span: error.span.or(Some(end)), ..error }
    })
}

/// A delimited group, whose contents must all be read by `inner`.
fn group<'t, T>(
    delimiter: Delimiter,
    mut inner: impl FnMut(&mut Tokens<'_>) -> Result<T>,
) -> impl Parser<Tokens<'t>, T, Error> {
    move |input: &mut Tokens<'t>| {
        let group: &Group = any
            .verify_map(|token: &'t TokenTree| match token {
                TokenTree::Group(group) if group.delimiter() == delimiter => Some(group),
                _ => None,
            })
            .parse_next(input)?;
        // The delimiter decided what this is, so the contents cannot be
        // something else.
        parse_all(group.stream(), group.span_close(), &mut inner).map_err(ModalError::cut)
    }
}

fn tokens(source: &str) -> TokenStream {
    source.parse().unwrap()
}

fn all(source: &str) -> Vec<TokenTree> {
    tokens(source).into_iter().collect()
}

fn column(error: &Error) -> usize {
    error.span.unwrap().start().column
}

// ---- tests ----

#[test]
fn token_slice_does_not_clone_tokens() {
    thread_local!(static CLONES: Cell<usize> = const { Cell::new(0) });
    #[derive(Debug)]
    struct Token;
    impl Clone for Token {
        fn clone(&self) -> Self {
            CLONES.set(CLONES.get() + 1);
            Self
        }
    }
    let tokens = [Token];
    type E = winnow::error::EmptyError;

    let no: winnow::Result<(), E> = any.verify_map(|_: Token| None).parse_next(&mut &tokens[..]);
    assert!(no.is_err());
    assert_eq!(CLONES.get(), 1);

    let mut input = TokenSlice::new(&tokens);
    let no: winnow::Result<(), E> = any.verify_map(|_: &Token| None).parse_next(&mut input);
    assert!(no.is_err());
    assert_eq!(CLONES.get(), 1);
}

#[test]
fn your_own_tokens_can_be_compared_directly() {
    use winnow::token::literal;
    #[derive(Clone, Debug, PartialEq, Eq)]
    struct Token(Kind, &'static str);
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    enum Kind {
        Comma,
        Word,
    }
    impl PartialEq<Kind> for Token {
        fn eq(&self, kind: &Kind) -> bool {
            self.0 == *kind
        }
    }
    let tokens = [Token(Kind::Word, "a"), Token(Kind::Comma, ","), Token(Kind::Word, "b")];
    let words: winnow::Result<Vec<&[Token]>> =
        separated(1.., literal(Kind::Word), literal(Kind::Comma))
            .parse_next(&mut TokenSlice::new(&tokens));
    let words = words.unwrap();
    assert_eq!(words.iter().map(|w| w[0].1).collect::<Vec<_>>(), ["a", "b"]);
}

#[test]
fn outputs_borrow_from_the_tokens_and_not_from_the_cursor() {
    let all = all("a , b");
    let mut input = Tokens::new(&all);
    let (a, b) = separated_pair(ident, P(','), ident).parse_next(&mut input).unwrap();
    assert!(input.is_empty());
    assert_eq!(format!("{a} {b}"), "a b");
}

#[test]
fn slices_of_consumed_tokens() {
    let all = all("a :: b = c , d");
    let mut input = Tokens::new(&all);
    // What a parser consumed, with its output.
    let (last, taken): (&Ident, &[TokenTree]) =
        preceded((ident, P(':'), P(':')), ident).with_taken().parse_next(&mut input).unwrap();
    assert_eq!((last.to_string().as_str(), taken.len()), ("b", 4));
    // A closure is a set of tokens.
    let comma = |token: &TokenTree| matches!(token, TokenTree::Punct(p) if p.as_char() == ',');
    let value: Result<&[TokenTree]> = preceded(P('='), take_till(1.., comma)).parse_next(&mut input);
    assert_eq!(value.unwrap().len(), 1);
    let found: Result<&TokenTree> = one_of(comma).parse_next(&mut input);
    assert!(found.is_ok());
    let left: Result<&[TokenTree]> = rest.parse_next(&mut input);
    assert_eq!(left.unwrap().len(), 1);
}

#[test]
fn local_tokens_need_a_closure() {
    // `src/lib.rs` has the versions that do not compile.
    let len = parse_all(tokens("& a"), Span::call_site(), |input| {
        preceded(P('&'), ident).map(|i| i.to_string().len()).parse_next(input)
    });
    assert_eq!(len.unwrap(), 1);
}

#[derive(Debug, PartialEq)]
struct Meta {
    name: String,
    kind: Kind,
}

#[derive(Debug, PartialEq)]
enum Kind {
    Flag,
    Value(String),
    List(Vec<Meta>),
}

fn meta(input: &mut Tokens<'_>) -> Result<Meta> {
    seq! { Meta {
        name: ident.map(ToString::to_string),
        kind: alt((
            preceded(P('='), cut_err(literal)).map(|value| Kind::Value(value.to_string())),
            group(Delimiter::Parenthesis, metas).map(Kind::List),
            empty.map(|()| Kind::Flag),
        )),
    }}
    .parse_next(input)
}

/// Entries with an optional trailing comma.  `cut_err` cannot go around an
/// entry: the list can be empty, and it can end after a comma.  So anything
/// that is left is an error at that token.
fn metas(input: &mut Tokens<'_>) -> Result<Vec<Meta>> {
    terminated(separated(0.., meta, P(',')), opt(P(','))).parse_next(input)
}

#[test]
fn a_nested_list_reports_errors_where_they_are() {
    let end = Span::call_site();
    let parse = |source| parse_all(tokens(source), end, metas);
    assert_eq!(
        parse("a, b = 1, c(d),").unwrap(),
        [
            Meta { name: "a".into(), kind: Kind::Flag },
            Meta { name: "b".into(), kind: Kind::Value("1".into()) },
            Meta {
                name: "c".into(),
                kind: Kind::List(vec![Meta { name: "d".into(), kind: Kind::Flag }]),
            },
        ]
    );
    assert!(parse("").unwrap().is_empty());

    // Inside a nested group.
    let error = parse("a(b = c)").unwrap_err();
    assert_eq!((column(&error), error.expected), (6, "literal"));
    // At the end of a nested group: its closing delimiter.
    let error = parse("a(b = )").unwrap_err();
    assert_eq!((column(&error), error.expected), (6, "literal"));
    // Something that is not an entry.
    assert_eq!(column(&parse("a, 1").unwrap_err()), 3);
}

fn size(input: &mut Tokens<'_>) -> Result<i64> {
    dispatch! { next;
        TokenTree::Literal(_) => literal.verify_map(|l| l.to_string().parse().ok()),
        TokenTree::Group(_) => group(Delimiter::Parenthesis, sum),
        _ => fail.context("number"),
    }
    .parse_next(input)
}

fn sum(input: &mut Tokens<'_>) -> Result<i64> {
    expression(size)
        .prefix(P('-').value(Prefix(30, |_: &mut Tokens<'_>, a: i64| Ok(-a))))
        .infix(alt((
            P('+').value(Infix::Left(10, |_: &mut Tokens<'_>, a: i64, b| Ok(a + b))),
            P('-').value(Infix::Left(10, |_: &mut Tokens<'_>, a: i64, b| Ok(a - b))),
            P('*').value(Infix::Left(20, |_: &mut Tokens<'_>, a: i64, b| Ok(a * b))),
        )))
        .parse_next(input)
}

#[test]
fn dispatch_and_expression_work_on_tokens() {
    let parse = |source| parse_all(tokens(source), Span::call_site(), sum);
    assert_eq!(parse("1 - 2 - 3 * -(4 + 1)").unwrap(), 14);
}

#[test]
fn repeat_can_fold_without_a_vec() {
    let all = all("a . b . c");
    let count: Result<usize> =
        preceded(ident, repeat(0.., preceded(P('.'), cut_err(ident))).fold(|| 1, |n, _| n + 1))
            .parse_next(&mut Tokens::new(&all));
    assert_eq!(count.unwrap(), 3);
}

/// The kind of the next token, with a variant for the end.  Unlike `peek(any)`,
/// it never fails, so `dispatch!` can choose an arm at the end of the input.
#[derive(Clone, Copy)]
enum Next {
    Punct(char),
    Other,
    End,
}

fn next_kind(input: &mut Tokens<'_>) -> Result<Next> {
    Ok(match input.first() {
        Some(TokenTree::Punct(punct)) => Next::Punct(punct.as_char()),
        Some(_) => Next::Other,
        None => Next::End,
    })
}

#[test]
fn dispatch_on_peek_any_never_reaches_its_default_arm_at_the_end() {
    // `name` or `name = value`: after the name, the input may be empty.
    let with_peek = |input: &mut Tokens<'_>| -> Result<bool> {
        dispatch! { next;
            TokenTree::Punct(p) if p.as_char() == '=' => P('=').value(true),
            _ => empty.value(false),
        }
        .parse_next(input)
    };
    let with_kind = |input: &mut Tokens<'_>| -> Result<bool> {
        dispatch! { next_kind;
            Next::Punct('=') => P('=').value(true),
            _ => empty.value(false),
        }
        .parse_next(input)
    };
    let run = |source, parser: &dyn Fn(&mut Tokens<'_>) -> Result<bool>| {
        let all: Vec<TokenTree> = tokens(source).into_iter().collect();
        parser(&mut Tokens::new(&all)).ok()
    };
    assert_eq!(run("", &with_peek), None);
    assert_eq!(run("", &with_kind), Some(false));
    assert_eq!(run("=", &with_kind), Some(true));
}
