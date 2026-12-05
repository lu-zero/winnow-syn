//! thiserror's expression scanner, which finds where a format argument ends
//! without parsing it.  The tables are thiserror's; the inputs read a slice
//! of tokens in which invisible groups have been flattened.

use self::{Action::*, Input::*};
use crate::attr::expected_at;
use crate::error::{Error, Result};
use crate::tokens::{accept_as_ident, lit_len, peek_group, peek_ident, peek_lifetime, peek_punct};
use proc_macro2::{Delimiter, Span, TokenTree};

enum Input {
    Keyword(&'static str),
    Punct(&'static str),
    ConsumeAny,
    ConsumeBinOp,
    ConsumeBrace,
    ConsumeDelimiter,
    ConsumeIdent,
    ConsumeLifetime,
    ConsumeLiteral,
    ConsumeNestedBrace,
    ExpectPath,
    ExpectTurbofish,
    ExpectType,
    CanBeginExpr,
    Otherwise,
    Empty,
}

enum Action {
    SetState(&'static [(Input, Action)]),
    IncDepth,
    DecDepth,
    Finish,
}

static INIT: [(Input, Action); 28] = [
    (ConsumeDelimiter, SetState(&POSTFIX)),
    (Keyword("async"), SetState(&ASYNC)),
    (Keyword("break"), SetState(&BREAK_LABEL)),
    (Keyword("const"), SetState(&CONST)),
    (Keyword("continue"), SetState(&CONTINUE)),
    (Keyword("for"), SetState(&FOR)),
    (Keyword("if"), IncDepth),
    (Keyword("let"), SetState(&PATTERN)),
    (Keyword("loop"), SetState(&BLOCK)),
    (Keyword("match"), IncDepth),
    (Keyword("move"), SetState(&CLOSURE)),
    (Keyword("return"), SetState(&RETURN)),
    (Keyword("static"), SetState(&CLOSURE)),
    (Keyword("unsafe"), SetState(&BLOCK)),
    (Keyword("while"), IncDepth),
    (Keyword("yield"), SetState(&RETURN)),
    (Keyword("_"), SetState(&POSTFIX)),
    (Punct("!"), SetState(&INIT)),
    (Punct("#"), SetState(&[(ConsumeDelimiter, SetState(&INIT))])),
    (Punct("&"), SetState(&REFERENCE)),
    (Punct("*"), SetState(&INIT)),
    (Punct("-"), SetState(&INIT)),
    (Punct("..="), SetState(&INIT)),
    (Punct(".."), SetState(&RANGE)),
    (Punct("|"), SetState(&CLOSURE_ARGS)),
    (ConsumeLifetime, SetState(&[(Punct(":"), SetState(&INIT))])),
    (ConsumeLiteral, SetState(&POSTFIX)),
    (ExpectPath, SetState(&PATH)),
];

static POSTFIX: [(Input, Action); 10] = [
    (Keyword("as"), SetState(&[(ExpectType, SetState(&POSTFIX))])),
    (Punct("..="), SetState(&INIT)),
    (Punct(".."), SetState(&RANGE)),
    (Punct("."), SetState(&DOT)),
    (Punct("?"), SetState(&POSTFIX)),
    (ConsumeBinOp, SetState(&INIT)),
    (Punct("="), SetState(&INIT)),
    (ConsumeNestedBrace, SetState(&IF_THEN)),
    (ConsumeDelimiter, SetState(&POSTFIX)),
    (Empty, Finish),
];

static ASYNC: [(Input, Action); 3] = [
    (Keyword("move"), SetState(&ASYNC)),
    (Punct("|"), SetState(&CLOSURE_ARGS)),
    (ConsumeBrace, SetState(&POSTFIX)),
];

static BLOCK: [(Input, Action); 1] = [(ConsumeBrace, SetState(&POSTFIX))];

static BREAK_LABEL: [(Input, Action); 2] = [
    (ConsumeLifetime, SetState(&BREAK_VALUE)),
    (Otherwise, SetState(&BREAK_VALUE)),
];

static BREAK_VALUE: [(Input, Action); 3] = [
    (ConsumeNestedBrace, SetState(&IF_THEN)),
    (CanBeginExpr, SetState(&INIT)),
    (Otherwise, SetState(&POSTFIX)),
];

static CLOSURE: [(Input, Action); 6] = [
    (Keyword("async"), SetState(&CLOSURE)),
    (Keyword("move"), SetState(&CLOSURE)),
    (Punct(","), SetState(&CLOSURE)),
    (Punct(">"), SetState(&CLOSURE)),
    (Punct("|"), SetState(&CLOSURE_ARGS)),
    (ConsumeLifetime, SetState(&CLOSURE)),
];

static CLOSURE_ARGS: [(Input, Action); 2] = [
    (Punct("|"), SetState(&CLOSURE_RET)),
    (ConsumeAny, SetState(&CLOSURE_ARGS)),
];

static CLOSURE_RET: [(Input, Action); 2] = [
    (Punct("->"), SetState(&[(ExpectType, SetState(&BLOCK))])),
    (Otherwise, SetState(&INIT)),
];

static CONST: [(Input, Action); 2] = [
    (Punct("|"), SetState(&CLOSURE_ARGS)),
    (ConsumeBrace, SetState(&POSTFIX)),
];

static CONTINUE: [(Input, Action); 2] = [
    (ConsumeLifetime, SetState(&POSTFIX)),
    (Otherwise, SetState(&POSTFIX)),
];

static DOT: [(Input, Action); 3] = [
    (Keyword("await"), SetState(&POSTFIX)),
    (ConsumeIdent, SetState(&METHOD)),
    (ConsumeLiteral, SetState(&POSTFIX)),
];

static FOR: [(Input, Action); 2] = [
    (Punct("<"), SetState(&CLOSURE)),
    (Otherwise, SetState(&PATTERN)),
];

static IF_ELSE: [(Input, Action); 2] = [(Keyword("if"), SetState(&INIT)), (ConsumeBrace, DecDepth)];
static IF_THEN: [(Input, Action); 2] =
    [(Keyword("else"), SetState(&IF_ELSE)), (Otherwise, DecDepth)];

static METHOD: [(Input, Action); 1] = [(ExpectTurbofish, SetState(&POSTFIX))];

static PATH: [(Input, Action); 4] = [
    (Punct("!="), SetState(&INIT)),
    (Punct("!"), SetState(&INIT)),
    (ConsumeNestedBrace, SetState(&IF_THEN)),
    (Otherwise, SetState(&POSTFIX)),
];

static PATTERN: [(Input, Action); 15] = [
    (ConsumeDelimiter, SetState(&PATTERN)),
    (Keyword("box"), SetState(&PATTERN)),
    (Keyword("in"), IncDepth),
    (Keyword("mut"), SetState(&PATTERN)),
    (Keyword("ref"), SetState(&PATTERN)),
    (Keyword("_"), SetState(&PATTERN)),
    (Punct("!"), SetState(&PATTERN)),
    (Punct("&"), SetState(&PATTERN)),
    (Punct("..="), SetState(&PATTERN)),
    (Punct(".."), SetState(&PATTERN)),
    (Punct("="), SetState(&INIT)),
    (Punct("@"), SetState(&PATTERN)),
    (Punct("|"), SetState(&PATTERN)),
    (ConsumeLiteral, SetState(&PATTERN)),
    (ExpectPath, SetState(&PATTERN)),
];

static RANGE: [(Input, Action); 6] = [
    (Punct("..="), SetState(&INIT)),
    (Punct(".."), SetState(&RANGE)),
    (Punct("."), SetState(&DOT)),
    (ConsumeNestedBrace, SetState(&IF_THEN)),
    (Empty, Finish),
    (Otherwise, SetState(&INIT)),
];

static RAW: [(Input, Action); 3] = [
    (Keyword("const"), SetState(&INIT)),
    (Keyword("mut"), SetState(&INIT)),
    (Otherwise, SetState(&POSTFIX)),
];

static REFERENCE: [(Input, Action); 3] = [
    (Keyword("mut"), SetState(&INIT)),
    (Keyword("raw"), SetState(&RAW)),
    (Otherwise, SetState(&INIT)),
];

static RETURN: [(Input, Action); 2] = [
    (CanBeginExpr, SetState(&INIT)),
    (Otherwise, SetState(&POSTFIX)),
];

/// In syn's order, so that `+=` is found before `+`.
const BIN_OPS: [&str; 28] = [
    "+=", "-=", "*=", "/=", "%=", "^=", "&=", "|=", "<<=", ">>=", "&&", "||", "<<", ">>", "==",
    "<=", "!=", ">=", "+", "-", "*", "/", "%", "^", "&", "|", "<", ">",
];

/// Moves `input` past one expression, which must end at a `,` or at the end.
pub fn scan_expr(input: &mut &[TokenTree]) -> std::result::Result<(), ()> {
    let mut state = INIT.as_slice();
    let mut depth = 0usize;
    'table: loop {
        for rule in state {
            let matched = match rule.0 {
                Input::Keyword(expected) => {
                    let found =
                        matches!(input.first(), Some(TokenTree::Ident(ident)) if ident == expected);
                    found && advance(input, 1)
                }
                Input::Punct(expected) => {
                    peek_punct(input, expected) && advance(input, expected.chars().count())
                }
                Input::ConsumeAny => !input.is_empty() && advance(input, 1),
                Input::ConsumeBinOp => match BIN_OPS.iter().find(|op| peek_punct(input, op)) {
                    Some(op) => advance(input, op.len()),
                    None => false,
                },
                Input::ConsumeBrace | Input::ConsumeNestedBrace => {
                    (matches!(rule.0, Input::ConsumeBrace) || depth > 0)
                        && peek_group(input, Delimiter::Brace)
                        && advance(input, 1)
                }
                Input::ConsumeDelimiter => {
                    matches!(input.first(), Some(TokenTree::Group(_))) && advance(input, 1)
                }
                Input::ConsumeIdent => peek_ident(input) && advance(input, 1),
                Input::ConsumeLifetime => peek_lifetime(input) && advance(input, 2),
                Input::ConsumeLiteral => match lit_len(input) {
                    Some(len) => advance(input, len),
                    None => false,
                },
                Input::ExpectPath => {
                    expr_path(input, Span::call_site()).map_err(drop)?;
                    true
                }
                Input::ExpectTurbofish => {
                    if peek_punct(input, "::") {
                        *input = &input[2..];
                        winnow_syn::path::angle_inner(input).map_err(drop)?;
                    }
                    true
                }
                Input::ExpectType => {
                    winnow_syn::ty::ty(input).map_err(drop)?;
                    true
                }
                Input::CanBeginExpr => can_begin_expr(input),
                Input::Otherwise => true,
                Input::Empty => input.is_empty() || peek_punct(input, ","),
            };
            if matched {
                state = match rule.1 {
                    Action::SetState(next) => next,
                    Action::IncDepth => (depth += 1, &INIT).1,
                    Action::DecDepth => (depth -= 1, &POSTFIX).1,
                    Action::Finish => return if depth == 0 { Ok(()) } else { break },
                };
                continue 'table;
            }
        }
        return Err(());
    }
}

fn advance(input: &mut &[TokenTree], count: usize) -> bool {
    *input = &input[count..];
    true
}

/// `syn::Expr::peek`.
fn can_begin_expr(input: &[TokenTree]) -> bool {
    let Some(first) = input.first() else {
        return false;
    };
    match first {
        TokenTree::Ident(ident) => ident != "as",
        TokenTree::Group(group) => group.delimiter() != Delimiter::None,
        TokenTree::Literal(_) => true,
        TokenTree::Punct(_) => {
            lit_len(input).is_some()
                || peek_punct(input, "!") && !peek_punct(input, "!=")
                || peek_punct(input, "-") && !peek_punct(input, "-=") && !peek_punct(input, "->")
                || peek_punct(input, "*") && !peek_punct(input, "*=")
                || peek_punct(input, "|") && !peek_punct(input, "|=")
                || peek_punct(input, "&") && !peek_punct(input, "&=")
                || peek_punct(input, "..")
                || peek_punct(input, "<") && !peek_punct(input, "<=") && !peek_punct(input, "<<=")
                || peek_punct(input, "::")
                || peek_lifetime(input)
                || peek_punct(input, "#")
        }
    }
}

/// How many tokens the path at the start of `tokens` takes, as `syn::ExprPath`
/// parses it.
pub fn expr_path_len(tokens: &[TokenTree], scope: Span) -> Result<usize> {
    let mut input = tokens;
    expr_path(&mut input, scope)?;
    Ok(tokens.len() - input.len())
}

/// `scope` is where an error at the end of the input is reported.
fn expr_path(input: &mut &[TokenTree], scope: Span) -> Result<()> {
    if peek_punct(input, "<") {
        winnow_syn::path::angle_inner(input).map_err(Error::from)?;
        expect_path_sep(input, scope)?;
    } else if peek_punct(input, "::") {
        *input = &input[2..];
    }
    segment(input, scope)?;
    while peek_punct(input, "::") && !peek_group(&input[2..], Delimiter::Parenthesis) {
        *input = &input[2..];
        segment(input, scope)?;
    }
    Ok(())
}

fn segment(input: &mut &[TokenTree], scope: Span) -> Result<()> {
    match input.first() {
        Some(TokenTree::Ident(ident)) => {
            let repr = ident.to_string();
            if !accept_as_ident(&repr)
                && !matches!(repr.as_str(), "super" | "self" | "Self" | "crate")
            {
                return Err(Error::new(
                    ident.span(),
                    format!("expected identifier, found keyword `{repr}`"),
                ));
            }
        }
        _ => return Err(expected_at(input, scope, "expected identifier")),
    }
    *input = &input[1..];
    if peek_punct(input, "::") && peek_punct(&input[2..], "<") {
        *input = &input[2..];
        winnow_syn::path::angle_inner(input).map_err(Error::from)?;
    }
    Ok(())
}

fn expect_path_sep(input: &mut &[TokenTree], scope: Span) -> Result<()> {
    if !peek_punct(input, "::") {
        return Err(expected_at(input, scope, "expected `::`"));
    }
    *input = &input[2..];
    Ok(())
}
