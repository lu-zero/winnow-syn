//! What winnow does on errors.  Each test backs a claim in the skill.

use winnow::ascii::{alpha1, dec_uint};
use winnow::combinator::{
    alt, cut_err, dispatch, empty, eof, fail, opt, peek, preceded, repeat, repeat_till, separated, seq,
    terminated, trace,
};
use winnow::error::{ContextError, ErrMode, ModalError, ParserError, StrContext};
use winnow::prelude::*;
use winnow::stream::Stream;
use winnow::token::{any, take_while};
use winnow::{ModalResult, Result};

fn num(input: &mut &str) -> Result<u32> {
    dec_uint.parse_next(input)
}

#[test]
fn separated_hides_an_error_in_an_element() {
    let mut input = "1,2,x";
    let list: Vec<u32> = separated(0.., num, ',').parse_next(&mut input).unwrap();
    // No error: the list just ends before the bad element, and its comma.
    assert_eq!((list, input), (vec![1, 2], ",x"));
    // So `parse` blames the comma at 3, not the `x` at 4.
    fn numbers(input: &mut &str) -> Result<Vec<u32>> {
        separated(0.., num, ',').parse_next(input)
    }
    assert_eq!(numbers.parse("1,2,x").unwrap_err().offset(), 3);
}

#[test]
fn opt_and_repeat_hide_errors_too() {
    fn ret<'s>(input: &mut &'s str) -> Result<Option<&'s str>> {
        opt(preceded("->", alpha1)).parse_next(input)
    }
    // "->1" is a broken return type, but looks like a missing one.
    let mut input = "->1";
    assert_eq!((ret(&mut input).unwrap(), input), (None, "->1"));

    let mut input = "+1+x";
    let sum: Vec<u32> = repeat(0.., preceded('+', num)).parse_next(&mut input).unwrap();
    assert_eq!((sum, input), (vec![1], "+x"));
}

#[test]
fn cut_err_after_the_deciding_token_reports_them() {
    fn num(input: &mut &str) -> ModalResult<u32> {
        dec_uint.parse_next(input)
    }
    fn ret<'s>(input: &mut &'s str) -> ModalResult<Option<&'s str>> {
        opt(preceded("->", cut_err(alpha1))).parse_next(input)
    }
    assert_eq!(ret(&mut "x").unwrap(), None);
    assert!(matches!(ret(&mut "->1"), Err(ErrMode::Cut(_))));
    assert_eq!(ret.parse("->1").unwrap_err().offset(), 2);

    fn sum(input: &mut &str) -> ModalResult<Vec<u32>> {
        repeat(0.., preceded('+', cut_err(num))).parse_next(input)
    }
    assert_eq!(sum.parse("+1+x").unwrap_err().offset(), 3);
}

#[test]
fn repeat_till_eof_reports_errors_without_cut_err() {
    // A list that fills its input, with an optional trailing comma.
    fn numbers(input: &mut &str) -> Result<Vec<u32>> {
        let item = terminated(num, alt((",", peek(eof))));
        repeat_till(0.., item, eof).map(|(list, _)| list).parse_next(input)
    }
    assert_eq!(numbers.parse("").unwrap(), []);
    assert_eq!(numbers.parse("1,2").unwrap(), [1, 2]);
    assert_eq!(numbers.parse("1,2,").unwrap(), [1, 2]);
    // The bad element, and the missing comma.
    assert_eq!(numbers.parse("1,2,x").unwrap_err().offset(), 4);
    assert_eq!(numbers.parse("1 2").unwrap_err().offset(), 1);
}

/// Commits without `ErrMode`: the error itself knows if it can backtrack.
#[derive(Debug, PartialEq)]
struct Error {
    rest: usize,
    cut: bool,
}

impl<I: Stream> ParserError<I> for Error {
    type Inner = Self;

    fn from_input(input: &I) -> Self {
        Self { rest: input.eof_offset(), cut: false }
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

#[test]
fn an_error_type_can_commit_by_itself() {
    fn ret<'s>(input: &mut &'s str) -> Result<Option<&'s str>, Error> {
        opt(preceded("->", cut_err(alpha1))).parse_next(input)
    }
    assert_eq!(ret(&mut "x").unwrap(), None);
    assert_eq!(ret(&mut "->1").unwrap_err(), Error { rest: 1, cut: true });

    // `alt` stops at a committed error, too.
    let mut p = alt((preceded('a', cut_err('b')), 'a'));
    assert_eq!(p.parse_next(&mut "ac"), Err(Error { rest: 1, cut: true }));
}

#[test]
fn a_failed_parser_does_not_restore_its_input() {
    let mut input = "ax";
    let _: Result<(char, char)> = ('a', 'b').parse_next(&mut input);
    assert_eq!(input, "x");
    // `opt` does, and so does `alt` between its branches.
    let mut input = "ax";
    let found: Result<Option<(char, char)>> = opt(('a', 'b')).parse_next(&mut input);
    assert_eq!((found.unwrap(), input), (None, "ax"));
}

#[test]
fn by_default_alt_keeps_the_last_error() {
    #[derive(Debug, PartialEq)]
    struct At(usize);
    impl<I: Stream> ParserError<I> for At {
        type Inner = Self;
        fn from_input(input: &I) -> Self {
            Self(input.eof_offset())
        }
        fn into_inner(self) -> std::result::Result<Self, Self> {
            Ok(self)
        }
    }
    // The first branch gets further, but the second one's error is returned.
    let mut p = alt((('a', 'b', 'c').void(), 'x'.void()));
    assert_eq!(p.parse_next(&mut "abz"), Err(At(3)));
}

#[test]
fn dispatch_routes_on_one_token_and_keeps_the_error_of_its_arm() {
    fn value(input: &mut &str) -> Result<u32> {
        dispatch! { peek(any);
            '0'..='9' => num,
            '(' => seq!(_: '(', num, _: ')').map(|(n,)| n),
            _ => fail.context(StrContext::Label("value")),
        }
        .parse_next(input)
    }
    assert_eq!(value.parse("(12)").unwrap(), 12);
    assert_eq!(value.parse("(x)").unwrap_err().offset(), 1);
    assert_eq!(value.parse("?").unwrap_err().to_string(), "?\n^\ninvalid value");
}

#[test]
#[cfg(debug_assertions)]
#[should_panic(expected = "`repeat` parsers must always consume")]
fn repeat_needs_a_parser_that_consumes() {
    let _: Result<Vec<()>> = repeat(0.., empty).parse_next(&mut "x");
}

#[test]
fn take_returns_what_was_consumed() {
    let mut p = (alpha1::<_, ContextError>, opt(preceded('.', alpha1))).take();
    assert_eq!(p.parse("a.b").unwrap(), "a.b");
}

#[test]
fn seq_builds_a_struct() {
    #[derive(Debug, PartialEq)]
    struct Pair {
        key: String,
        value: u32,
    }
    fn pair(input: &mut &str) -> Result<Pair> {
        trace(
            "pair",
            seq! { Pair {
                key: take_while(1.., 'a'..='z').map(String::from),
                _: '=',
                value: num,
            }},
        )
        .parse_next(input)
    }
    assert_eq!(pair.parse("a=1").unwrap(), Pair { key: "a".into(), value: 1 });
}

#[test]
fn tuples_have_up_to_ten_parsers() {
    let out: Result<&str> =
        ('0', '1', '2', '3', '4', '5', '6', '7', '8', '9').take().parse_next(&mut "0123456789");
    assert_eq!(out.unwrap(), "0123456789");
}
