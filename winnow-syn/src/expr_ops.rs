//! WP4 — postfix forms, operators, casts, ranges and aggregate literals.
//! Owned by the expression agent; declared from `super::expr`.

use super::*;
use crate::tokens::{advance, advance_tokens};

/// Binding power of each binary operator.  Higher binds tighter; assignment
/// and the other right-associative forms are handled in `expr_prec`.
pub(crate) fn binding_power(op: BinOp) -> u8 {
    match op {
        BinOp::Assign
        | BinOp::AddAssign
        | BinOp::SubAssign
        | BinOp::MulAssign
        | BinOp::DivAssign
        | BinOp::RemAssign
        | BinOp::BitAndAssign
        | BinOp::BitOrAssign
        | BinOp::BitXorAssign
        | BinOp::ShlAssign
        | BinOp::ShrAssign => 1,
        BinOp::OrOr => 3,
        BinOp::AndAnd => 4,
        BinOp::Eq | BinOp::Ne | BinOp::Lt | BinOp::Le | BinOp::Gt | BinOp::Ge => COMPARISON_BP,
        BinOp::BitOr => 6,
        BinOp::BitXor => 7,
        BinOp::BitAnd => 8,
        BinOp::Shl | BinOp::Shr => 9,
        BinOp::Add | BinOp::Sub => 10,
        BinOp::Mul | BinOp::Div | BinOp::Rem => 11,
    }
}

/// Comparisons do not associate: `a < b < c` is an error, as in rustc.
const COMPARISON_BP: u8 = 5;

/// Range has its own slot between assignment and `||`.
const RANGE_BP: u8 = 2;
/// The right-hand side of a range parses above the range operator.
const RANGE_RHS_BP: u8 = 3;

/// All binary operators, longest spellings first (so `<<=` wins over `<<`).
const BINARY_OPS: &[(&[char], BinOp)] = &[
    (&['>', '>', '='], BinOp::ShrAssign),
    (&['<', '<', '='], BinOp::ShlAssign),
    (&['+', '='], BinOp::AddAssign),
    (&['-', '='], BinOp::SubAssign),
    (&['*', '='], BinOp::MulAssign),
    (&['/', '='], BinOp::DivAssign),
    (&['%', '='], BinOp::RemAssign),
    (&['&', '='], BinOp::BitAndAssign),
    (&['|', '='], BinOp::BitOrAssign),
    (&['^', '='], BinOp::BitXorAssign),
    (&['|', '|'], BinOp::OrOr),
    (&['&', '&'], BinOp::AndAnd),
    (&['=', '='], BinOp::Eq),
    (&['!', '='], BinOp::Ne),
    (&['<', '='], BinOp::Le),
    (&['>', '='], BinOp::Ge),
    (&['<', '<'], BinOp::Shl),
    (&['>', '>'], BinOp::Shr),
    (&['='], BinOp::Assign),
    (&['<'], BinOp::Lt),
    (&['>'], BinOp::Gt),
    (&['+'], BinOp::Add),
    (&['-'], BinOp::Sub),
    (&['*'], BinOp::Mul),
    (&['/'], BinOp::Div),
    (&['%'], BinOp::Rem),
    (&['&'], BinOp::BitAnd),
    (&['|'], BinOp::BitOr),
    (&['^'], BinOp::BitXor),
];

pub(crate) fn peek_binary_tokens(input: &Tokens<'_>) -> Option<(BinOp, Span, usize)> {
    for (chars, op) in BINARY_OPS {
        let mut probe = input.clone();
        if let Some(span) = eat_puncts_tokens(&mut probe, chars) {
            return Some((*op, span, chars.len()));
        }
    }
    None
}

/// A range cannot be the start or the end of another one: syn rejects
/// `a..b..c` at the second operator, and so does rustc.
fn reject_range_chain(input: &Tokens<'_>) -> Result<()> {
    match peek_range(input) {
        Some((_, span, _)) => Err(SpanError {
            message: Some(SharedStr::Borrowed("unexpected token")),
            ..SpanError::new(span, "error")
        }),
        None => Ok(()),
    }
}

fn peek_range(input: &Tokens<'_>) -> Option<(RangeOp, Span, usize)> {
    let mut probe = input.clone();
    if let Some(span) = eat_puncts_tokens(&mut probe, &['.', '.', '=']) {
        return Some((RangeOp::Inclusive, span, 3));
    }
    let mut probe = input.clone();
    if let Some(span) = eat_puncts_tokens(&mut probe, &['.', '.']) {
        return Some((RangeOp::HalfOpen, span, 2));
    }
    None
}

fn is_brace_group(tt: &TokenTree) -> bool {
    matches!(tt, TokenTree::Group(g) if g.delimiter() == Delimiter::Brace)
}

fn can_start_expr(input: &Tokens<'_>) -> bool {
    !input.is_empty()
        && !is_punct(&input[0], ',')
        && !is_punct(&input[0], ';')
        && !is_punct(&input[0], ')')
        && !is_punct(&input[0], ']')
}

/// Where an expression is parsed: the position changes what `path { … }` and a
/// block-like expression mean.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Mode {
    /// A full expression: struct literals, no statement termination.
    Expr,
    /// The head of a statement: struct literals, block-like expressions end it.
    Stmt,
    /// A condition before its `{ … }` body: no struct literals.
    Condition,
}

impl Mode {
    fn structs(self) -> bool {
        self != Mode::Condition
    }

    fn stmt(self) -> bool {
        self == Mode::Stmt
    }

    /// The operand of a prefix operator: no statement termination.
    fn operand(self) -> Mode {
        if self == Mode::Stmt {
            Mode::Expr
        } else {
            self
        }
    }
}

/// Whether a range ends before `input`: a `{ … }` after `..` in a condition is the body.
fn range_ends(input: &Tokens<'_>, mode: Mode) -> bool {
    !can_start_expr(input) || (!mode.structs() && is_brace_group(&input[0]))
}

/// Pratt parser: parse an expression whose operators bind at least `min_bp`.  In
/// [`Mode::Condition`], as before a `{ … }` body, `path { … }` is not a struct literal.
pub(crate) fn expr_prec_tokens(input: &mut Tokens<'_>, min_bp: u8, mode: Mode) -> Result<Expr> {
    // Leading `..x` / `..=x`.
    if RANGE_BP >= min_bp {
        if let Some((op, span, len)) = peek_range(input) {
            advance_tokens(input, len);
            let end = if !range_ends(input, mode) {
                Some(Box::new(expr_prec_tokens(input, RANGE_RHS_BP, mode)?))
            } else {
                None
            };
            reject_range_chain(input)?;
            return Ok(Expr::Range {
                start: None,
                op,
                span,
                end,
            });
        }
    }

    let lhs = parse_prefix(input, mode)?;
    operators_tokens(lhs, input, min_bp, mode)
}

/// An expression statement or match-arm body: a block-like expression such as `if`, `match` or
/// `{ … }` ends it, unless a method call, field or `?` follows.  The flag says whether it ended so.
pub(crate) fn stmt_expr_tokens(input: &mut Tokens<'_>) -> Result<(Expr, bool)> {
    if peek_range(input).is_some() {
        return Ok((expr_prec_tokens(input, 0, Mode::Expr)?, false));
    }
    let lhs = parse_prefix_unary(input, Mode::Stmt)?;
    if is_block_like(&lhs) {
        return Ok((lhs, true));
    }
    let lhs = parse_cast_tail(lhs, input)?;
    Ok((operators_tokens(lhs, input, 0, Mode::Stmt)?, false))
}

pub(crate) fn is_block_like(expr: &Expr) -> bool {
    match expr {
        Expr::Macro { delimiter, .. } => return *delimiter == Delimiter::Brace,
        Expr::Attributed { expr, .. } => return is_block_like(expr),
        _ => {}
    }
    matches!(
        expr,
        Expr::Block(_)
            | Expr::If { .. }
            | Expr::Match { .. }
            | Expr::Loop { .. }
            | Expr::While { .. }
            | Expr::For { .. }
            | Expr::Unsafe { .. }
            | Expr::TryBlock { .. }
            | Expr::ConstBlock { .. }
            | Expr::Labeled { .. }
    )
}

/// The binary and range operators after `lhs` that bind at least `min_bp`.
pub(crate) fn operators_tokens(
    mut lhs: Expr,
    input: &mut Tokens<'_>,
    min_bp: u8,
    mode: Mode,
) -> Result<Expr> {
    loop {
        if RANGE_BP >= min_bp {
            if let Some((op, span, len)) = peek_range(input) {
                advance_tokens(input, len);
                let end = if !range_ends(input, mode) {
                    Some(Box::new(expr_prec_tokens(input, RANGE_RHS_BP, mode)?))
                } else {
                    None
                };
                lhs = Expr::Range {
                    start: Some(Box::new(lhs)),
                    op,
                    span,
                    end,
                };
                reject_range_chain(input)?;
                continue;
            }
        }
        let Some((op, span, len)) = peek_binary_tokens(input) else {
            break;
        };
        let bp = binding_power(op);
        if bp < min_bp {
            break;
        }
        advance_tokens(input, len);
        // Assignment is right-associative (and chained assignment is a
        // diagnostic in rustc); the remaining binary operators are left-assoc.
        let rhs = expr_prec_tokens(input, if op.is_assign() { bp } else { bp + 1 }, mode)?;
        if bp == COMPARISON_BP {
            if let Some((next, span, _)) = peek_binary_tokens(input) {
                if binding_power(next) == COMPARISON_BP {
                    return Err(SpanError::new_owned(
                        span,
                        "comparison operators cannot be chained",
                    ));
                }
            }
        }
        lhs = if op.is_assign() {
            Expr::Assign {
                op,
                span,
                left: Box::new(lhs),
                right: Box::new(rhs),
            }
        } else {
            Expr::Binary {
                op,
                span,
                left: Box::new(lhs),
                right: Box::new(rhs),
            }
        };
    }
    Ok(lhs)
}

/// Prefix operators bind tighter than `as`; `as` binds tighter than `*` etc.
fn parse_prefix(input: &mut Tokens<'_>, mode: Mode) -> Result<Expr> {
    let core = parse_prefix_unary(input, mode.operand())?;
    parse_cast_tail(core, input)
}

/// In [`Mode::Stmt`], a block-like expression is a whole statement: `match x {} (a, b) => …` in
/// match arms is two arms, not a call.  A `.` or `?` still continues it.
fn parse_prefix_unary(input: &mut Tokens<'_>, mode: Mode) -> Result<Expr> {
    if matches!(input.first(), Some(TokenTree::Punct(p)) if p.as_char() == '#') {
        let attrs = crate::attrs::any_attributes_tokens(input)?;
        let expr = Box::new(parse_prefix_unary(input, mode)?);
        return Ok(Expr::Attributed { attrs, expr });
    }
    if let Some(opaque) = parse_exotic_prefix(input, mode)? {
        return Ok(opaque);
    }
    match input.first() {
        Some(TokenTree::Punct(p)) if p.as_char() == '-' || p.as_char() == '!' => {
            let op = p.as_char();
            let span = p.span();
            advance(input);
            Ok(Expr::Unary {
                op,
                span,
                expr: Box::new(parse_prefix_unary(input, mode.operand())?),
            })
        }
        Some(TokenTree::Punct(p)) if p.as_char() == '*' => {
            let span = p.span();
            advance(input);
            Ok(Expr::Unary {
                op: '*',
                span,
                expr: Box::new(parse_prefix_unary(input, mode.operand())?),
            })
        }
        Some(TokenTree::Punct(p)) if p.as_char() == '&' => {
            let span = p.span();
            advance(input);
            let raw = matches!(input.first(), Some(tt) if is_ident(tt, "raw"))
                && matches!(input.get(1), Some(tt) if is_ident(tt, "const") || is_ident(tt, "mut"));
            if raw {
                let mutable = is_ident(&input[1], "mut");
                advance_tokens(input, 2);
                return Ok(Expr::RawAddr {
                    span,
                    mutable,
                    expr: Box::new(parse_prefix_unary(input, mode.operand())?),
                });
            }
            let mutable = eat_keyword_tokens(input, "mut").is_some();
            Ok(Expr::Borrow {
                span,
                mutable,
                expr: Box::new(parse_prefix_unary(input, mode.operand())?),
            })
        }
        // The operand of `&..` or `-..5`.
        _ if peek_range(input).is_some() => expr_prec_tokens(input, RANGE_BP, mode),
        _ => parse_postfix(input, mode),
    }
}

/// `yield expr`; without an operand the word is read as a path.
fn parse_exotic_prefix(input: &mut Tokens<'_>, mode: Mode) -> Result<Option<Expr>> {
    let Some(TokenTree::Ident(keyword)) = input.first() else {
        return Ok(None);
    };
    if keyword != "yield" {
        return Ok(None);
    }
    let mut rest = input.clone();
    rest.next_token();
    // A `::`, `.` or `?` after the word means it is an ordinary path/value
    // (`yield.field`), not the contextual keyword.
    let operand = match rest.first() {
        Some(TokenTree::Ident(_)) | Some(TokenTree::Literal(_)) | Some(TokenTree::Group(_)) => true,
        Some(TokenTree::Punct(p)) => matches!(p.as_char(), '-' | '!' | '*' | '&' | '<'),
        None => false,
    };
    if !operand {
        return Ok(None);
    }
    let span = keyword.span();
    *input = rest;
    Ok(Some(Expr::Yield {
        span,
        expr: Some(Box::new(expr_prec_tokens(input, 0, mode)?)),
    }))
}

impl Expr {
    /// The `yield` keyword's span and its operand.
    pub fn as_yield(&self) -> Option<(Span, Option<Expr>)> {
        match self {
            Expr::Yield { span, expr } => Some((*span, expr.as_deref().cloned())),
            _ => None,
        }
    }

    /// The `const` keyword's span and its block.
    pub fn as_const_block(&self) -> Option<(Span, Block)> {
        match self {
            Expr::ConstBlock { span, block } => Some((*span, block.clone())),
            _ => None,
        }
    }
}

/// `as` and its type; the type parser decides where it ends, so `x as *const u8 + 1` leaves the
/// `+ 1`, and `x as u8 < b` is an error, as in rustc.
fn parse_cast_tail(mut expr: Expr, input: &mut Tokens<'_>) -> Result<Expr> {
    while let Some(span) = eat_keyword_tokens(input, "as") {
        expr = Expr::Cast {
            span,
            expr: Box::new(expr),
            ty: Box::new(crate::ty::ty_no_plus_tokens(input)?),
        };
    }
    Ok(expr)
}

fn parse_postfix(input: &mut Tokens<'_>, mode: Mode) -> Result<Expr> {
    let mut expr = parse_atom(input, mode)?;
    loop {
        let ended = mode.stmt() && is_block_like(&expr);
        if !ended
            && matches!(
                input.first(),
                Some(TokenTree::Group(g)) if g.delimiter() == Delimiter::Parenthesis
            )
        {
            let (paren, args) = parse_args_tokens(input, Delimiter::Parenthesis)?;
            expr = Expr::Call {
                func: Box::new(expr),
                paren,
                args,
            };
            continue;
        }
        if !ended
            && matches!(
                input.first(),
                Some(TokenTree::Group(g)) if g.delimiter() == Delimiter::Bracket
            )
        {
            let (bracket, inner) = eat_group_tokens(input, Delimiter::Bracket)?;
            let index = parse_part_tokens(&Tokens::new(&inner))?;
            expr = Expr::Index {
                base: Box::new(expr),
                bracket,
                index: Box::new(index),
            };
            continue;
        }
        if let Some(span) = eat_punct_tokens(input, '?') {
            expr = Expr::Try {
                expr: Box::new(expr),
                span,
            };
            continue;
        }
        if matches!(input.first(), Some(tt) if is_punct(tt, '.'))
            && matches!(input.get(1), Some(tt) if is_punct(tt, '.'))
        {
            // `a..b` is a range, not a field access followed by a range.
            break;
        }
        if let Some(dot) = eat_punct_tokens(input, '.') {
            if matches!(input.first(), Some(tt) if is_ident(tt, "await")) {
                let span = input[0].span();
                advance(input);
                expr = Expr::Await {
                    expr: Box::new(expr),
                    span,
                };
                continue;
            }
            let member = match input.first() {
                Some(TokenTree::Ident(i)) => {
                    let name = i.clone();
                    advance(input);
                    let turbofish = crate::path::turbofish_tokens(input)?;
                    if matches!(
                        input.first(),
                        Some(TokenTree::Group(g)) if g.delimiter() == Delimiter::Parenthesis
                    ) {
                        let (_, args) = parse_args_tokens(input, Delimiter::Parenthesis)?;
                        expr = Expr::MethodCall {
                            recv: Box::new(expr),
                            dot,
                            method: name,
                            turbofish,
                            args,
                        };
                        continue;
                    }
                    if !turbofish.is_empty() {
                        return Err(SpanError::at(
                            input,
                            "`(` after the method's generic arguments",
                        ));
                    }
                    Member::Named(name)
                }
                Some(TokenTree::Literal(l)) => {
                    let (text, span) = (l.to_string(), l.span());
                    advance(input);
                    // `t.0.1` is lexed with one float literal, `0.1`.
                    if let Some((outer, inner)) = text.split_once('.') {
                        expr = Expr::Field {
                            base: Box::new(expr),
                            dot,
                            member: tuple_index(outer, span)?,
                        };
                        tuple_index(inner, span)?
                    } else {
                        tuple_index(&text, span)?
                    }
                }
                _ => {
                    return Err(SpanError::at(input, "field, method or `await` after `.`"));
                }
            };
            expr = Expr::Field {
                base: Box::new(expr),
                dot,
                member,
            };
            continue;
        }
        break;
    }
    Ok(expr)
}

fn tuple_index(text: &str, span: Span) -> Result<Member> {
    let index = text
        .parse::<u32>()
        .map_err(|_| SpanError::new(span, "tuple index"))?;
    Ok(Member::Unnamed(Index { index, span }))
}

/// A struct field's name: `x`, or the index in `S { 0: x }`.
pub(crate) fn field_member_tokens(input: &mut Tokens<'_>) -> Result<Member> {
    if let Some(TokenTree::Literal(lit)) = input.peek_token() {
        let member = tuple_index(&lit.to_string(), lit.span())?;
        advance(input);
        return Ok(member);
    }
    crate::tokens::ident(input).map(|ident| Member::Named(ident.clone()))
}

fn parse_atom(input: &mut Tokens<'_>, mode: Mode) -> Result<Expr> {
    if let Some(control) =
        crate::tokens::from_input(expr_control::parse_control).parse_next(input)?
    {
        return Ok(control);
    }
    match input.first() {
        Some(TokenTree::Literal(_)) => literal_expr_tokens(input),
        Some(TokenTree::Ident(i)) if i == "true" || i == "false" => {
            let value = i == "true";
            advance(input);
            Ok(Expr::Lit(Lit::Bool(value)))
        }
        Some(TokenTree::Ident(i)) if i == "const" && input.get(1).is_some_and(is_brace_group) => {
            let span = input[0].span();
            let mut probe = input.clone();
            probe.next_token();
            match crate::tokens::from_input(expr_control::parse_block).parse_next(&mut probe) {
                Ok(block) => {
                    *input = probe;
                    Ok(Expr::ConstBlock { span, block })
                }
                Err(_) => path_atom(input, mode),
            }
        }
        Some(TokenTree::Ident(i)) if i == "box" => {
            let mut rest = input.clone();
            rest.next_token();
            if can_start_expr(&rest) {
                Err(SpanError::unsupported(
                    i.span(),
                    "`box` expressions are not supported",
                ))
            } else {
                Err(SpanError::at(&rest, "expression"))
            }
        }
        Some(TokenTree::Ident(_)) if crate::tokens::peek_builtin(input) => {
            Ok(Expr::Opaque(crate::tokens::builtin_tokens(input)?))
        }
        Some(TokenTree::Ident(i)) if i == "_" => {
            let span = i.span();
            advance(input);
            Ok(Expr::Infer { span })
        }
        Some(TokenTree::Ident(_)) => path_atom(input, mode),
        Some(TokenTree::Punct(p)) if p.as_char() == ':' => path_atom(input, mode),
        Some(TokenTree::Group(g)) if g.delimiter() == Delimiter::Parenthesis => {
            paren_or_tuple(input)
        }
        // An invisible group carries the precedence of what it wraps.
        Some(TokenTree::Group(g)) if g.delimiter() == Delimiter::None => {
            let span = g.span();
            let expr = group_with_tokens(Delimiter::None, expr_tokens)(input)?;
            Ok(Expr::Group {
                span,
                expr: Box::new(expr),
            })
        }
        Some(TokenTree::Group(g)) if g.delimiter() == Delimiter::Bracket => array(input),
        Some(TokenTree::Group(g)) if g.delimiter() == Delimiter::Brace => Ok(Expr::Block(
            crate::tokens::from_input(expr_control::parse_block).parse_next(input)?,
        )),
        Some(TokenTree::Punct(p)) if p.as_char() == '<' => path_atom(input, mode),
        _ => Err(SpanError::at(input, "expression")),
    }
}

/// A path is either a macro invocation, a struct literal, or a plain path.
/// The lookahead is done on a copy so a plain path atom leaves non-path
/// postfix tokens (`.`, `(`, `?`) for `parse_postfix`.
fn path_atom(input: &mut Tokens<'_>, mode: Mode) -> Result<Expr> {
    let mut probe = input.clone();
    let path = crate::path::expr_path_tokens(&mut probe)?;
    if matches!(probe.first(), Some(tt) if is_punct(tt, '!'))
        && matches!(probe.get(1), Some(TokenTree::Group(g)) if g.delimiter() != Delimiter::None)
    {
        *input = probe;
        let bang = input[0].span();
        advance(input);
        let Some(TokenTree::Group(group)) = input.first() else {
            return Err(SpanError::at(input, "macro arguments"));
        };
        let (delimiter, args) = (group.delimiter(), group.stream());
        advance(input);
        Ok(Expr::Macro {
            path,
            bang,
            delimiter,
            args,
        })
    } else if mode.structs() && matches!(probe.first(), Some(tt) if is_brace_group(tt)) {
        *input = probe;
        struct_literal(path, input)
    } else {
        *input = probe;
        Ok(Expr::Path(path))
    }
}

fn struct_literal(path: Path, input: &mut Tokens<'_>) -> Result<Expr> {
    let (brace, inner) = eat_group_tokens(input, Delimiter::Brace)?;
    // The brace group is opaque to the outer flattening; its fields are
    // parsed here.
    let inner = crate::flatten_invisible_owned(inner);
    let mut fields = Vec::new();
    let mut dot2 = None;
    let mut rest = None;
    let mut slice = Tokens::new(&inner);
    while !slice.is_empty() {
        let span = slice[0].span();
        dot2 = eat_puncts_tokens(&mut slice, &['.', '.']);
        if dot2.is_some() {
            if !slice.is_empty() {
                rest = Some(Box::new(parse_part_tokens(&slice)?));
            }
            break;
        }
        let attrs = crate::attrs::any_attributes_tokens(&mut slice)?;
        let member = field_member_tokens(&mut slice)?;
        let colon = eat_punct_tokens(&mut slice, ':');
        let expr = match (&member, colon) {
            (_, Some(_)) => comma_expr_tokens(&mut slice)?,
            // Field shorthand: `Foo { x }` is `Foo { x: x }`.
            (Member::Named(ident), None) => Expr::Path(Path::ident(ident.clone())),
            (Member::Unnamed(index), None) => return Err(SpanError::new(index.span, "`:`")),
        };
        fields.push(StructField {
            attrs,
            member,
            colon,
            expr,
            span,
        });
        eat_comma_tokens(&mut slice)?;
    }
    Ok(Expr::Struct {
        path,
        brace,
        fields,
        dot2,
        rest,
    })
}

fn paren_or_tuple(input: &mut Tokens<'_>) -> Result<Expr> {
    let (span, inner) = eat_group_tokens(input, Delimiter::Parenthesis)?;
    let (mut elems, trailing_comma) = comma_exprs_tokens(&Tokens::new(&inner))?;
    if elems.len() == 1 && !trailing_comma {
        Ok(Expr::Paren {
            span,
            expr: Box::new(elems.pop().unwrap()),
        })
    } else {
        Ok(Expr::Tuple { span, elems })
    }
}

fn array(input: &mut Tokens<'_>) -> Result<Expr> {
    let (span, inner) = eat_group_tokens(input, Delimiter::Bracket)?;
    // `[expr; count]` is a repeat expression, not a list of two elements.
    let mut depth = 0usize;
    let mut semi = None;
    for (n, tt) in inner.iter().enumerate() {
        if let TokenTree::Group(g) = tt {
            if g.delimiter() != Delimiter::None {
                depth += 1;
            }
        } else if depth == 0 && is_punct(tt, ';') {
            semi = Some(n);
            break;
        }
        if let TokenTree::Group(g) = tt {
            if g.delimiter() != Delimiter::None {
                depth -= 1;
            }
        }
    }
    if let Some(at) = semi {
        let elem = parse_part_tokens(&Tokens::new(&inner[..at]))?;
        let len = parse_part_tokens(&Tokens::new(&inner[at + 1..]))?;
        return Ok(Expr::Repeat {
            span,
            elem: Box::new(elem),
            len: Box::new(len),
        });
    }
    let (elems, _) = comma_exprs_tokens(&Tokens::new(&inner))?;
    Ok(Expr::Array { span, elems })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(src: &str) -> Expr {
        match parse_expr(src.parse().unwrap()) {
            Ok(e) => e,
            Err(e) => panic!("failed: {src}: {e:?}"),
        }
    }

    #[test]
    fn a_cast_type_ends_before_a_comparison() {
        let src = "f :: < Box < dyn Fn () -> u8 + Send > > ()";
        assert_eq!(crate::emit::expr_tokens(&p(src)).to_string(), src);
        for src in ["a as usize != b", "a as usize <= b", "a as Vec < u8 > != b"] {
            let Expr::Binary { left, .. } = p(src) else {
                panic!("{src}")
            };
            assert!(matches!(*left, Expr::Cast { .. }), "{src}");
            assert_eq!(crate::emit::expr_tokens(&p(src)).to_string(), src);
        }
    }

    #[test]
    fn conditions_end_at_their_body() {
        for src in [
            "if unsafe { f () } != 0 { 1 }",
            "match unsafe { x } { _ => 1 }",
            "while x == S :: A { }",
            "while x == { y } { }",
            "for i in 0 .. { }",
            "match x { (0 , _) => { } (_ , y) => y , }",
            "if f (S { a : 1 , }) { }",
        ] {
            assert_eq!(crate::emit::expr_tokens(&p(src)).to_string(), src);
        }
        let Expr::If { cond, .. } = p("if x { }") else {
            panic!()
        };
        assert!(matches!(cond, Cond::Expr(e) if matches!(*e, Expr::Path(_))));
    }

    #[test]
    fn attributes_bind_at_the_unary_level() {
        let Expr::Binary { left, .. } = p("#[a] x.f() + y") else {
            panic!()
        };
        let Expr::Attributed { attrs, expr } = *left else {
            panic!()
        };
        assert_eq!(attrs.len(), 1);
        assert!(matches!(*expr, Expr::MethodCall { .. }));
        // A block-like body still ends a match arm without a comma.
        let Expr::Match { arms, .. } = p("match x { _ => #[a] {} y => 1 }") else {
            panic!()
        };
        assert_eq!(arms.len(), 2);
        let src = "f (# [a (1 , \"x\")] a , # [b] - c , S { # [cfg (y)] d , # [z] e : 1 , })";
        assert_eq!(crate::emit::expr_tokens(&p(src)).to_string(), src);
    }

    #[test]
    fn comparisons_are_not_generic_arguments() {
        for src in [
            "if value <= 0x7f { 1 } else if value > (1u64 << 56) - 1 { 9 } else { 2 }",
            "a <= b && c > (d << 32) | e",
            "d < (27 << 23) && d > (- (27 << 23))",
            "bits << 1u8 >> (N + 1)",
            "f :: < T > (x)",
        ] {
            let want: TokenStream = src.parse().unwrap();
            assert_eq!(
                crate::emit::expr_tokens(&p(src)).to_string(),
                want.to_string()
            );
        }
    }

    #[test]
    fn numeric_struct_members() {
        let src = "S { 0 : a , 1 : b , }";
        assert_eq!(crate::emit::expr_tokens(&p(src)).to_string(), src);
        assert!(parse_expr("S { 0 }".parse().unwrap()).is_err());
    }

    #[test]
    fn method_turbofish() {
        let Expr::MethodCall { turbofish, .. } = p("s.collect::<Vec<_>>()") else {
            panic!("expected a method call")
        };
        assert!(turbofish.turbofish && turbofish.args.len() == 1);
        assert!(
            matches!(turbofish.types().next(), Some(Type::Path(path)) if path.segments[0].ident == "Vec")
        );
        assert!(matches!(
            p("s.parse::<u8>().map(|n| n)"),
            Expr::MethodCall { .. }
        ));
        assert!(parse_expr("a.b::<u8>".parse().unwrap()).is_err());
    }

    /// An attribute value ends at its own comma, with a turbofish or a `<` anywhere in it.
    #[test]
    fn expressions_end_at_the_next_comma() {
        for value in [
            "|s: &str| if s.len() < 3 { s.parse::<u8>() } else { Ok(9) }",
            "|s: &str| s.parse::<std::collections::BTreeMap<String, u8>>().map_err(|e| e.to_string())",
            "|cli: &Below| if cli.n < 10 { Ok(()) } else { Err(Error::invalid(\"too big\")) }",
            "move |a, b| a < b",
            "{ s.parse::<u8>() }",
        ] {
            let tokens: Vec<TokenTree> = format!("{value}, next = 1").parse::<TokenStream>().unwrap().into_iter().collect();
            let mut input: Input<'_> = &tokens;
            crate::expr::expr(&mut input).unwrap_or_else(|e| panic!("{value}: {e:?}"));
            let rest: TokenStream = input.iter().cloned().collect();
            assert_eq!(rest.to_string(), ", next = 1", "{value}");
        }
    }

    #[test]
    fn unsupported_syntax_is_marked() {
        let error = parse_expr("box vec![1]".parse().unwrap()).unwrap_err();
        assert_eq!(error.kind(), crate::ErrorKind::Unsupported);
        assert!(error.is_unsupported());
        let error = parse_expr("1 +".parse().unwrap()).unwrap_err();
        assert_eq!(error.kind(), crate::ErrorKind::Invalid);
        assert!(!error.is_unsupported());
    }

    #[test]
    fn builtin_invocations_keep_their_tokens() {
        for src in [
            "k#offset_of(S, f)",
            "builtin # offset_of(S, f)",
            "k#foo(1 +)",
        ] {
            let want = src.parse::<TokenStream>().unwrap().to_string();
            let expr = p(src);
            let Expr::Opaque(kept) = &expr else {
                panic!("expected an opaque builtin: {src}")
            };
            assert_eq!(kept.to_string(), want, "{src}");
            assert_eq!(crate::emit::expr_tokens(&expr).to_string(), want, "{src}");
        }
    }

    #[test]
    fn a_builtin_without_its_parentheses_is_not_one() {
        assert!(matches!(p("k#foo"), Expr::Path(_)));
        // The name after `k#` must not be a keyword, so this is a plain call.
        assert!(matches!(p("k#fn(x)"), Expr::Call { .. }));
        // The old form still needs its name and its argument group.
        let error = parse_expr("builtin #".parse().unwrap()).unwrap_err();
        assert_eq!(error.kind(), crate::ErrorKind::Invalid);
        assert!(error.at_end());
        assert!(parse_expr("builtin # x".parse().unwrap()).is_err());
    }

    #[test]
    fn a_builtin_composes_with_operators() {
        let Expr::Binary { left, .. } = p("k#offset_of(S, f) + 1") else {
            panic!("expected a binary expression")
        };
        assert!(matches!(*left, Expr::Opaque(_)));
    }

    #[test]
    fn calls_methods_fields_and_index() {
        assert!(matches!(p("f(1, 2)"), Expr::Call { args, .. } if args.len() == 2));
        assert!(matches!(p("f()(1)"), Expr::Call { .. }));
        assert!(matches!(p("obj.method(1).next()"), Expr::MethodCall { .. }));
        assert!(matches!(
            p("obj.field"),
            Expr::Field {
                member: Member::Named(_),
                ..
            }
        ));
        assert!(matches!(
            p("tuple.0"),
            Expr::Field {
                member: Member::Unnamed(_),
                ..
            }
        ));
        assert!(matches!(p("xs[i + 1]"), Expr::Index { .. }));
        assert!(matches!(p("f()?"), Expr::Try { .. }));
        assert!(matches!(p("f().await"), Expr::Await { .. }));
        assert!(matches!(p("f().await.method()"), Expr::MethodCall { .. }));
    }

    #[test]
    fn ranges_and_casts() {
        assert!(matches!(
            p("a..b"),
            Expr::Range {
                op: RangeOp::HalfOpen,
                ..
            }
        ));
        assert!(matches!(
            p("a..=b"),
            Expr::Range {
                op: RangeOp::Inclusive,
                ..
            }
        ));
        assert!(matches!(p("..b"), Expr::Range { start: None, .. }));
        assert!(matches!(p("a.."), Expr::Range { end: None, .. }));
        for src in ["& ..", "& mut .. 5", "- ..= 5", "& .. 5 + 1"] {
            assert_eq!(crate::emit::expr_tokens(&p(src)).to_string(), src);
        }
        assert!(matches!(p("a as usize"), Expr::Cast { .. }));
        assert!(matches!(p("a as *const u8 + 1"), Expr::Binary { .. }));
        assert!(matches!(p("a as u8 + b"), Expr::Binary { .. }));
        assert!(
            matches!(p("-1 as i64"), Expr::Cast { expr, .. } if matches!(*expr, Expr::Unary { op: '-', .. }))
        );
    }

    #[test]
    fn ranges_do_not_chain() {
        for src in ["a..b..c", "a..=b..c", "..b..c", "a..b..=c", "a..b.."] {
            let error = parse_expr(src.parse().unwrap()).unwrap_err();
            assert_eq!(error.message(), "unexpected token", "{src}: {error:?}");
            // At the second range operator, as syn reports it.
            let at = src.rfind("..").unwrap();
            assert_eq!(error.span.byte_range().start, at, "{src}");
        }
        for src in ["a..b", "..b", "a..", "a..=b"] {
            assert!(parse_expr(src.parse().unwrap()).is_ok(), "{src}");
        }
        // A range in parentheses is a fresh expression.
        assert!(parse_expr("(a..b)..c".parse().unwrap()).is_ok());
    }

    #[test]
    fn the_type_parser_ends_a_cast() {
        let cast_type = |e: &Expr| match e {
            Expr::Cast { ty, .. } => crate::emit::type_tokens(ty).to_string(),
            other => panic!("expected cast, got {other:?}"),
        };
        assert_eq!(cast_type(&p("a as Vec<u8>")), "Vec < u8 >");
        assert_eq!(cast_type(&p("a as dyn Trait + Send")), "dyn Trait + Send");
        match p("a as *const u8 + 1") {
            Expr::Binary { left, .. } => assert_eq!(cast_type(&left), "* const u8"),
            other => panic!("expected binary, got {other:?}"),
        }
        // `<` after a cast type opens its generic arguments, so this never closes.
        let mut input: Input<'_> = &crate::token_vec("a as u8 < b, next".parse().unwrap());
        assert!(crate::expr::expr(&mut input).is_err());
    }

    #[test]
    fn exotic_prefix_and_const_block_forms() {
        let e = p("yield x + 1");
        assert!(matches!(e, Expr::Yield { .. }));
        let (_, value) = e.as_yield().expect("yield form");
        assert!(matches!(value, Some(Expr::Binary { .. })));
        // A contextual keyword without an operand stays an ordinary expression.
        assert!(matches!(p("yield"), Expr::Path(_)));
        assert!(p("yield").as_yield().is_none());
        // `box` is reserved, and rustc removed `box expr`.
        for src in ["box vec![1]", "box::new(1)", "box"] {
            assert!(parse_expr(src.parse().unwrap()).is_err(), "{src}");
        }

        let e = p("const { let x = 1; x + 2 }");
        assert!(matches!(e, Expr::ConstBlock { .. }));
        let (_, block) = e.as_const_block().expect("const block");
        assert_eq!(block.stmts.len(), 2);
        assert!(e.as_yield().is_none());
        // A `const` item statement is still an item, not an expression form.
        match p("{ const N: usize = 3; N }") {
            Expr::Block(b) => assert!(matches!(b.stmts[0].kind, super::StmtKind::Item(_))),
            other => panic!("expected block, got {other:?}"),
        }
    }

    #[test]
    fn precedence_and_associativity() {
        match p("1 + 2 * 3") {
            Expr::Binary {
                op: BinOp::Add,
                right,
                ..
            } => {
                assert!(matches!(*right, Expr::Binary { op: BinOp::Mul, .. }));
            }
            other => panic!("unexpected: {other:?}"),
        }
        match p("1 - 2 - 3") {
            Expr::Binary {
                op: BinOp::Sub,
                left,
                ..
            } => {
                assert!(matches!(*left, Expr::Binary { op: BinOp::Sub, .. }));
            }
            other => panic!("unexpected: {other:?}"),
        }
        assert!(
            matches!(p("a = b = c"), Expr::Assign { right, .. } if matches!(*right, Expr::Assign { .. }))
        );
        assert!(matches!(
            p("a || b && c"),
            Expr::Binary {
                op: BinOp::OrOr,
                ..
            }
        ));
        match p("a << b + c") {
            Expr::Binary {
                op: BinOp::Shl,
                right,
                ..
            } => {
                assert!(matches!(*right, Expr::Binary { op: BinOp::Add, .. }));
            }
            other => panic!("unexpected: {other:?}"),
        }
        match p("1..2 + 3") {
            Expr::Range { end: Some(end), .. } => {
                assert!(matches!(*end, Expr::Binary { op: BinOp::Add, .. }));
            }
            other => panic!("unexpected: {other:?}"),
        }
        assert!(matches!(p("&mut x"), Expr::Borrow { mutable: true, .. }));
        assert!(matches!(
            p("&raw mut x"),
            Expr::RawAddr { mutable: true, .. }
        ));
        assert!(matches!(
            p("&raw const x.y"),
            Expr::RawAddr { mutable: false, .. }
        ));
        // A variable named `raw`.
        assert!(matches!(p("&raw"), Expr::Borrow { .. }));
        for missing in ["&", "&raw const", "- ", "a +", "return a +", "f(a, -)"] {
            assert!(parse_expr(missing.parse().unwrap()).is_err(), "{missing}");
        }
        assert_eq!(
            crate::emit::expr_tokens(&p("& raw const x . y")).to_string(),
            "& raw const x . y"
        );
        assert!(matches!(p("*p"), Expr::Unary { op: '*', .. }));
    }

    #[test]
    fn comparisons_do_not_chain() {
        for src in ["a < b > c", "a == b == c", "a < b == c", "|x| x < y > z"] {
            let error = parse_expr(src.parse().unwrap()).unwrap_err();
            assert_eq!(
                error.message(),
                "comparison operators cannot be chained",
                "{src}"
            );
        }
        assert!(matches!(
            p("(a < b) < c"),
            Expr::Binary { op: BinOp::Lt, .. }
        ));
        assert!(matches!(
            p("a < b && c > d"),
            Expr::Binary {
                op: BinOp::AndAnd,
                ..
            }
        ));
        assert!(matches!(
            p("a << b < c"),
            Expr::Binary { op: BinOp::Lt, .. }
        ));
    }

    #[test]
    fn every_binary_operator_spelling() {
        let cases = [
            ("a + b", BinOp::Add),
            ("a - b", BinOp::Sub),
            ("a * b", BinOp::Mul),
            ("a / b", BinOp::Div),
            ("a % b", BinOp::Rem),
            ("a & b", BinOp::BitAnd),
            ("a | b", BinOp::BitOr),
            ("a ^ b", BinOp::BitXor),
            ("a << b", BinOp::Shl),
            ("a >> b", BinOp::Shr),
            ("a == b", BinOp::Eq),
            ("a != b", BinOp::Ne),
            ("a < b", BinOp::Lt),
            ("a <= b", BinOp::Le),
            ("a > b", BinOp::Gt),
            ("a >= b", BinOp::Ge),
            ("a && b", BinOp::AndAnd),
            ("a || b", BinOp::OrOr),
        ];
        for (src, expected) in cases {
            match p(src) {
                Expr::Binary { op, .. } => assert_eq!(op, expected, "in {src}"),
                other => panic!("{src}: unexpected {other:?}"),
            }
        }
        let assigns = [
            ("a = b", BinOp::Assign),
            ("a += b", BinOp::AddAssign),
            ("a -= b", BinOp::SubAssign),
            ("a *= b", BinOp::MulAssign),
            ("a /= b", BinOp::DivAssign),
            ("a %= b", BinOp::RemAssign),
            ("a &= b", BinOp::BitAndAssign),
            ("a |= b", BinOp::BitOrAssign),
            ("a ^= b", BinOp::BitXorAssign),
            ("a <<= b", BinOp::ShlAssign),
            ("a >>= b", BinOp::ShrAssign),
        ];
        for (src, expected) in assigns {
            match p(src) {
                Expr::Assign { op, .. } => assert_eq!(op, expected, "in {src}"),
                other => panic!("{src}: unexpected {other:?}"),
            }
        }
    }

    #[test]
    fn operator_spans_are_preserved() {
        let cast_tokens: Vec<TokenTree> = "a as u8"
            .parse::<TokenStream>()
            .unwrap()
            .into_iter()
            .collect();
        match parse_expr(cast_tokens.iter().cloned().collect()).unwrap() {
            Expr::Cast { span, .. } => {
                assert_eq!(
                    format!("{span:?}"),
                    format!("{:?}", cast_tokens[1].span()),
                    "cast `as` span"
                );
            }
            other => panic!("unexpected: {other:?}"),
        }
        let range_tokens: Vec<TokenTree> = "a..=b"
            .parse::<TokenStream>()
            .unwrap()
            .into_iter()
            .collect();
        match parse_expr(range_tokens.iter().cloned().collect()).unwrap() {
            Expr::Range { span, op, .. } => {
                assert_eq!(op, RangeOp::Inclusive);
                assert_eq!(
                    format!("{span:?}"),
                    format!("{:?}", range_tokens[1].span()),
                    "range `..=` span"
                );
            }
            other => panic!("unexpected: {other:?}"),
        }
    }

    #[test]
    fn aggregates_and_qualified_paths() {
        assert!(matches!(p("(x)"), Expr::Paren { .. }));
        assert!(matches!(p("(x,)"), Expr::Tuple { .. }));
        assert!(matches!(p("(a, b)"), Expr::Tuple { elems, .. } if elems.len() == 2));
        assert!(matches!(p("()"), Expr::Tuple { elems, .. } if elems.is_empty()));
        assert!(matches!(p("[1, 2, 3]"), Expr::Array { elems, .. } if elems.len() == 3));
        assert!(matches!(p("[0; 4]"), Expr::Repeat { .. }));
        match p("Foo { a: 1, b, ..rest }") {
            Expr::Struct { fields, rest, .. } => {
                assert_eq!(fields.len(), 2);
                assert!(fields[1].colon.is_none());
                assert!(rest.is_some());
            }
            other => panic!("unexpected: {other:?}"),
        }
        assert!(matches!(
            p("<T as Trait>::Assoc"),
            Expr::Path(Path { qself: Some(_), .. })
        ));
    }
}
