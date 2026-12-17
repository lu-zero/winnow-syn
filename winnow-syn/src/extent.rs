//! Where an expression in an attribute ends, found without parsing it.
//!
//! A value ends at the first `,` outside its groups, its `<...>` and its closure parameters.  The only
//! hard part is a `<`: after `::`, in a type, or where an operand is expected (`<T as Tr>::f`) it opens
//! generic arguments; after an operand it compares.

use crate::{Delimiter, TokenTree};
use proc_macro2::Spacing;

/// Why a value has no end: the token it stopped at, and what was expected there.
pub(crate) type Stuck = (usize, &'static str);

/// Where the scan is, which decides what the next `<` or `|` means.
#[derive(Clone, Copy, PartialEq)]
enum Position {
    /// At the start or after an operator: an operand comes, so `<` opens and `|` starts a closure.
    ExpectOperand,
    /// After an operand: `<` compares and `|` is a bit-or.
    AfterOperand,
}

fn punct(tokens: &[TokenTree], i: usize) -> Option<(char, bool)> {
    match tokens.get(i) {
        Some(TokenTree::Punct(p)) => Some((p.as_char(), p.spacing() == Spacing::Joint)),
        _ => None,
    }
}

fn is(tokens: &[TokenTree], i: usize, c: char) -> bool {
    punct(tokens, i).is_some_and(|(p, _)| p == c)
}

/// `::`, joined.
fn path_sep(tokens: &[TokenTree], i: usize) -> bool {
    punct(tokens, i) == Some((':', true)) && is(tokens, i + 1, ':')
}

/// `->`, joined.
fn arrow(tokens: &[TokenTree], i: usize) -> bool {
    punct(tokens, i) == Some(('-', true)) && is(tokens, i + 1, '>')
}

fn ident(tokens: &[TokenTree], i: usize) -> Option<String> {
    match tokens.get(i) {
        Some(TokenTree::Ident(ident)) => Some(ident.to_string()),
        _ => None,
    }
}

/// Keywords after which an operand comes, so that `<` and `|` open something.
fn expects_operand(word: &str) -> bool {
    matches!(
        word,
        "if" | "else"
            | "match"
            | "while"
            | "for"
            | "in"
            | "loop"
            | "let"
            | "return"
            | "become"
            | "break"
            | "move"
            | "async"
            | "unsafe"
            | "mut"
            | "yield"
            | "static"
            | "const"
    )
}

/// The length of the expression at the start of `tokens`.
pub(crate) fn expr(tokens: &[TokenTree]) -> Result<usize, Stuck> {
    let mut i = 0;
    let mut position = Position::ExpectOperand;
    while let Some(token) = tokens.get(i) {
        match token {
            TokenTree::Punct(p) => match p.as_char() {
                ',' => break,
                ':' if path_sep(tokens, i) => {
                    i += 2;
                    if is(tokens, i, '<') {
                        i = angles(tokens, i)?;
                    }
                    position = Position::AfterOperand;
                    continue;
                }
                '<' if position == Position::ExpectOperand => {
                    i = angles(tokens, i)?;
                    position = Position::AfterOperand;
                    continue;
                }
                '|' if position == Position::ExpectOperand => {
                    i = closure_head(tokens, i)?;
                    position = Position::ExpectOperand;
                    continue;
                }
                '\'' => {
                    i += 2;
                    position = Position::AfterOperand;
                    continue;
                }
                '?' => {}
                _ => {
                    // A joined run like `<<` or `<=` is one operator, so its second `<` opens nothing.
                    while punct(tokens, i).is_some_and(|(_, joint)| joint)
                        && punct(tokens, i + 1).is_some()
                    {
                        i += 1;
                    }
                    position = Position::ExpectOperand;
                }
            },
            TokenTree::Ident(word) if word == "as" => {
                i = ty(tokens, i + 1)?;
                position = Position::AfterOperand;
                continue;
            }
            TokenTree::Ident(word) => {
                position = match expects_operand(&word.to_string()) {
                    true => Position::ExpectOperand,
                    false => Position::AfterOperand,
                }
            }
            TokenTree::Literal(_) | TokenTree::Group(_) => position = Position::AfterOperand,
        }
        i += 1;
    }
    match i {
        0 => Err((0, "an expression")),
        _ => Ok(i),
    }
}

/// `<...>` at `i`, to after its `>`.  Inside, every `<` is generic, as in a type.
fn angles(tokens: &[TokenTree], start: usize) -> Result<usize, Stuck> {
    let mut depth = 0usize;
    let mut i = start;
    while i < tokens.len() {
        if arrow(tokens, i) {
            i += 2;
            continue;
        }
        match punct(tokens, i) {
            Some(('<', _)) => depth += 1,
            Some(('>', _)) => {
                depth -= 1;
                if depth == 0 {
                    return Ok(i + 1);
                }
            }
            _ => {}
        }
        i += 1;
    }
    Err((start, "a `>` to close this `<`"))
}

/// A closure's `|params|` or `||`, and `-> Type` if it has one, to where its body starts.
fn closure_head(tokens: &[TokenTree], start: usize) -> Result<usize, Stuck> {
    let mut i = start + 1;
    if punct(tokens, start) != Some(('|', true)) || !is(tokens, i, '|') {
        while !is(tokens, i, '|') {
            if i >= tokens.len() {
                return Err((start, "a `|` to close the closure's parameters"));
            }
            i = if is(tokens, i, '<') {
                angles(tokens, i)?
            } else {
                i + 1
            };
        }
    }
    i += 1;
    if arrow(tokens, i) {
        i = ty(tokens, i + 2)?;
    }
    Ok(i)
}

/// A type without `+` bounds, as after `as`.  A `<` after its path opens generic arguments, so
/// `x as u8 < b, next` has no end, as rustc reads it.
fn ty(tokens: &[TokenTree], start: usize) -> Result<usize, Stuck> {
    let mut i = start;
    loop {
        match (punct(tokens, i), ident(tokens, i).as_deref()) {
            (Some(('&' | '*', _)), _) | (_, Some("mut" | "const" | "dyn" | "impl" | "unsafe")) => {
                i += 1
            }
            (Some(('\'', _)), _) => i += 2,
            _ => break,
        }
    }
    match tokens.get(i) {
        Some(TokenTree::Group(g)) if g.delimiter() != Delimiter::Brace => return Ok(i + 1),
        Some(TokenTree::Punct(p)) if p.as_char() == '!' => return Ok(i + 1),
        Some(TokenTree::Ident(word)) if word == "fn" => {
            i += 2;
            return if arrow(tokens, i) {
                ty(tokens, i + 2)
            } else {
                Ok(i)
            };
        }
        _ => {}
    }
    let path = i;
    loop {
        if path_sep(tokens, i) {
            i += 2;
        } else if is(tokens, i, '<') {
            i = angles(tokens, i)?;
        } else if ident(tokens, i).is_some() && (i == path || path_sep(tokens, i - 2)) {
            i += 1;
        } else if i > path
            && matches!(tokens.get(i), Some(TokenTree::Group(g)) if g.delimiter() == Delimiter::Parenthesis)
        {
            i += 1;
            if arrow(tokens, i) {
                return ty(tokens, i + 2);
            }
        } else {
            break;
        }
    }
    match i > path {
        true => Ok(i),
        false => Err((start, "a type")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::token_vec;

    /// What is left after the expression, as source text.
    fn rest(source: &str) -> Result<String, &'static str> {
        let tokens = token_vec(source.parse().unwrap());
        let len = expr(&tokens).map_err(|(_, expected)| expected)?;
        Ok(tokens[len..]
            .iter()
            .cloned()
            .collect::<proc_macro2::TokenStream>()
            .to_string())
    }

    const CASES: &[&str] = &[
        "|a, b| a < b",
        "|x: HashMap<K, V>| x.len() > 0",
        "move |x| x",
        "|| 1",
        "|x| -> Vec<u8, A> { x }",
        "foo::<A, B>(x)",
        "x.f::<A, B>()",
        "<T as Tr<A, B>>::f()",
        "<Vec<u8>>::new()",
        "a < b",
        "a < b && c > d",
        "a << b < c",
        "a <= b",
        "a < <T as Tr>::C",
        "x as Foo<A, B>",
        "x as *const u8 + 1",
        "x as fn(A, B) -> C",
        "if a < b { 1 } else { 2 }",
        "match x { _ => 1 }",
        "'a: loop { break 'a; }",
        "a..b",
        "&mut x",
        "-x?",
        "m!(a, b)",
        "S { a: 1 }",
        "async move { 1 }",
        "for x in a < b {}",
    ];

    #[test]
    fn values_end_at_the_comma_after_them() {
        for case in CASES {
            assert_eq!(
                rest(&format!("{case}, next")),
                Ok(", next".to_owned()),
                "{case}"
            );
            assert_eq!(rest(case), Ok(String::new()), "{case}");
        }
    }

    #[test]
    fn values_that_have_no_end() {
        assert_eq!(rest(", next"), Err("an expression"));
        assert_eq!(rest("x as u8 < b, next"), Err("a `>` to close this `<`"));
        assert_eq!(
            rest("|a, b"),
            Err("a `|` to close the closure's parameters")
        );
        assert_eq!(rest("x as , next"), Err("a type"));
    }

    /// The full parser stops where the recognizer does.
    #[cfg(feature = "expr")]
    #[test]
    fn the_full_parser_agrees() {
        for case in CASES {
            let tokens = token_vec(format!("{case}, next").parse().unwrap());
            let mut input: crate::Input<'_> = &tokens;
            crate::expr::expr(&mut input).unwrap_or_else(|e| panic!("{case}: {e:?}"));
            assert_eq!(tokens.len() - input.len(), expr(&tokens).unwrap(), "{case}");
        }
    }
}
