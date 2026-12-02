//! WP4 — postfix forms, operators, casts, ranges and aggregate literals.
//! Owned by the expression agent; declared from `super::expr`.

use super::*;
use crate::ty::PathSegment;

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
        BinOp::Eq | BinOp::Ne | BinOp::Lt | BinOp::Le | BinOp::Gt | BinOp::Ge => 5,
        BinOp::BitOr => 6,
        BinOp::BitXor => 7,
        BinOp::BitAnd => 8,
        BinOp::Shl | BinOp::Shr => 9,
        BinOp::Add | BinOp::Sub => 10,
        BinOp::Mul | BinOp::Div | BinOp::Rem => 11,
    }
}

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

pub(crate) fn peek_binary(input: &Input<'_>) -> Option<(BinOp, Span, usize)> {
    for (chars, op) in BINARY_OPS {
        let mut probe = *input;
        if let Some(span) = eat_puncts(&mut probe, chars) {
            return Some((*op, span, chars.len()));
        }
    }
    None
}

fn peek_range(input: &Input<'_>) -> Option<(RangeOp, Span, usize)> {
    let mut probe = *input;
    if let Some(span) = eat_puncts(&mut probe, &['.', '.', '=']) {
        return Some((RangeOp::Inclusive, span, 3));
    }
    let mut probe = *input;
    if let Some(span) = eat_puncts(&mut probe, &['.', '.']) {
        return Some((RangeOp::HalfOpen, span, 2));
    }
    None
}

/// The `::<...>` after a method name, read with the path grammar as `name<...>`.
fn method_turbofish(name: &Ident, input: &mut Input<'_>) -> Result<Vec<Type>> {
    let starts = input.len() > 2
        && is_punct(&input[0], ':')
        && is_punct(&input[1], ':')
        && is_punct(&input[2], '<');
    if !starts {
        return Ok(Vec::new());
    }
    let end = angle_end(input, 2).ok_or_else(|| SpanError::at(&&input[2..], "`>`"))?;
    let tokens: Vec<TokenTree> = std::iter::once(TokenTree::Ident(name.clone()))
        .chain(input[2..end].iter().cloned())
        .collect();
    let mut segment: Input<'_> = &tokens;
    let mut path = crate::ty::path_type(&mut segment)?;
    if !segment.is_empty() || path.segments.len() != 1 {
        return Err(SpanError::at(&&input[2..], "generic arguments"));
    }
    *input = &input[end..];
    Ok(path.segments.pop().map(|s| s.args).unwrap_or_default())
}

fn is_brace_group(tt: &TokenTree) -> bool {
    matches!(tt, TokenTree::Group(g) if g.delimiter() == Delimiter::Brace)
}

fn can_start_expr(input: &Input<'_>) -> bool {
    !input.is_empty()
        && !is_punct(&input[0], ',')
        && !is_punct(&input[0], ';')
        && !is_punct(&input[0], ')')
        && !is_punct(&input[0], ']')
}

/// Pratt parser: parse an expression whose operators bind at least `min_bp`.
pub(crate) fn expr_prec(input: &mut Input<'_>, min_bp: u8) -> Result<Expr> {
    // Leading `..x` / `..=x`.
    if RANGE_BP >= min_bp {
        if let Some((op, span, len)) = peek_range(input) {
            *input = &input[len..];
            let end = if can_start_expr(input) {
                Some(Box::new(expr_prec(input, RANGE_RHS_BP)?))
            } else {
                None
            };
            return Ok(Expr::Range {
                start: None,
                op,
                span,
                end,
            });
        }
    }

    let mut lhs = parse_prefix(input)?;
    loop {
        if RANGE_BP >= min_bp {
            if let Some((op, span, len)) = peek_range(input) {
                *input = &input[len..];
                let end = if can_start_expr(input) {
                    Some(Box::new(expr_prec(input, RANGE_RHS_BP)?))
                } else {
                    None
                };
                lhs = Expr::Range {
                    start: Some(Box::new(lhs)),
                    op,
                    span,
                    end,
                };
                continue;
            }
        }
        let Some((op, span, len)) = peek_binary(input) else {
            break;
        };
        let bp = binding_power(op);
        if bp < min_bp {
            break;
        }
        *input = &input[len..];
        // Assignment is right-associative (and chained assignment is a
        // diagnostic in rustc); the remaining binary operators are left-assoc.
        let rhs = expr_prec(input, if op.is_assign() { bp } else { bp + 1 })?;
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
fn parse_prefix(input: &mut Input<'_>) -> Result<Expr> {
    let core = parse_prefix_unary(input)?;
    parse_cast_tail(core, input)
}

fn parse_prefix_unary(input: &mut Input<'_>) -> Result<Expr> {
    if let Some(opaque) = parse_exotic_prefix(input)? {
        return Ok(opaque);
    }
    match input.first() {
        Some(TokenTree::Punct(p)) if p.as_char() == '-' || p.as_char() == '!' => {
            let op = p.as_char();
            let span = p.span();
            *input = &input[1..];
            Ok(Expr::Unary {
                op,
                span,
                expr: Box::new(parse_prefix_unary(input)?),
            })
        }
        Some(TokenTree::Punct(p)) if p.as_char() == '*' => {
            let span = p.span();
            *input = &input[1..];
            Ok(Expr::Unary {
                op: '*',
                span,
                expr: Box::new(parse_prefix_unary(input)?),
            })
        }
        Some(TokenTree::Punct(p)) if p.as_char() == '&' => {
            let span = p.span();
            *input = &input[1..];
            let mutable = eat_keyword(input, "mut").is_some();
            Ok(Expr::Borrow {
                span,
                mutable,
                expr: Box::new(parse_prefix_unary(input)?),
            })
        }
        _ => parse_postfix(input),
    }
}

/// `yield expr`, `box expr` and `const { ... }` are parsed into `Expr::Opaque`
/// with typed views ([`Expr::as_yield`], [`Expr::as_box`],
/// [`Expr::as_const_block`]).
///
/// Why they are not first-class `Expr` variants: the `Expr` enum is declared
/// in `expr.rs`, which is outside this work package and whose public shape is
/// These forms now have first-class `Expr` variants; the typed accessors are
/// kept for callers that only need the keyword span, operand or block.
fn parse_exotic_prefix(input: &mut Input<'_>) -> Result<Option<Expr>> {
    let Some(TokenTree::Ident(keyword)) = input.first() else {
        return Ok(None);
    };
    if keyword != "yield" && keyword != "box" {
        return Ok(None);
    }
    let rest = &input[1..];
    // A `::`, `.` or `?` after the word means it is an ordinary path/value
    // (`box::new(...)`, `yield.field`), not the contextual keyword.
    let operand = match rest.first() {
        Some(TokenTree::Ident(_)) | Some(TokenTree::Literal(_)) | Some(TokenTree::Group(_)) => true,
        Some(TokenTree::Punct(p)) => matches!(p.as_char(), '-' | '!' | '*' | '&' | '<'),
        None => false,
    };
    if !operand {
        return Ok(None);
    }
    let span = keyword.span();
    let is_yield = keyword == "yield";
    *input = rest;
    let value = if is_yield {
        expr_prec(input, 0)?
    } else {
        parse_prefix_unary(input)?
    };
    Ok(Some(if is_yield {
        Expr::Yield {
            span,
            expr: Some(Box::new(value)),
        }
    } else {
        Expr::Box {
            span,
            expr: Box::new(value),
        }
    }))
}

impl Expr {
    /// Typed view of a `yield [expr]` form kept as [`Expr::Opaque`].
    /// The `Span` is that of the `yield` keyword.
    pub fn as_yield(&self) -> Option<(Span, Option<Expr>)> {
        if let Expr::Yield { span, expr } = self {
            return Some((*span, expr.as_ref().map(|e| (**e).clone())));
        }
        let Expr::Opaque(tokens) = self else {
            return None;
        };
        let flat = token_vec(tokens.clone());
        if !matches!(flat.first(), Some(TokenTree::Ident(i)) if i == "yield") {
            return None;
        }
        let value = if flat.len() > 1 {
            Some(parse_part(&flat[1..]).ok()?)
        } else {
            None
        };
        Some((flat[0].span(), value))
    }

    /// Typed view of a `box expr` form kept as [`Expr::Opaque`].
    pub fn as_box(&self) -> Option<(Span, Expr)> {
        if let Expr::Box { span, expr } = self {
            return Some((*span, (**expr).clone()));
        }
        let Expr::Opaque(tokens) = self else {
            return None;
        };
        let flat = token_vec(tokens.clone());
        if flat.len() < 2 || !matches!(flat.first(), Some(TokenTree::Ident(i)) if i == "box") {
            return None;
        }
        Some((flat[0].span(), parse_part(&flat[1..]).ok()?))
    }

    /// Typed view of a `const { ... }` block kept as [`Expr::Opaque`].
    pub fn as_const_block(&self) -> Option<(Span, Block)> {
        if let Expr::ConstBlock { span, block } = self {
            return Some((*span, block.clone()));
        }
        let Expr::Opaque(tokens) = self else {
            return None;
        };
        let flat = token_vec(tokens.clone());
        if !matches!(flat.first(), Some(TokenTree::Ident(i)) if i == "const") {
            return None;
        }
        let mut sub: Input<'_> = &flat[1..];
        let block = expr_control::parse_block(&mut sub).ok()?;
        sub.is_empty().then_some((flat[0].span(), block))
    }
}

fn parse_cast_tail(mut expr: Expr, input: &mut Input<'_>) -> Result<Expr> {
    while let Some(span) = eat_keyword(input, "as") {
        let mut probe = *input;
        let (_, ty) = cast_type(&mut probe)?;
        let consumed = input.len() - probe.len();
        debug_assert!(consumed > 0);
        *input = probe;
        expr = Expr::Cast {
            span,
            expr: Box::new(expr),
            ty,
        };
    }
    Ok(expr)
}

/// Parse the type after `as` into a [`crate::ty::Type`].  The raw tokens stay
/// in `Expr::Cast::ty` for verbatim emission.
#[cfg(feature = "types")]
pub fn parse_cast_type(tokens: TokenStream) -> Result<crate::ty::Type> {
    parse_stream(tokens, crate::ty::ty)
}

impl Expr {
    /// Typed view of an `as` cast's type.  Returns `None` for other expression
    /// forms, or when the captured tokens fall outside the `ty` subset; the
    /// raw tokens remain in `Expr::Cast::ty` either way.
    #[cfg(feature = "types")]
    pub fn cast_type(&self) -> Option<crate::ty::Type> {
        match self {
            Expr::Cast { ty, .. } => parse_cast_type(ty.clone()).ok(),
            _ => None,
        }
    }
}

/// Capture the type after `as`.  With `types` enabled the shared type parser
/// decides where the type ends, so `x as *const u8 + 1` leaves the `+ 1` for
/// the operator parser.  Without it a token scanner keeps the raw tokens for
/// a later parse.
fn cast_type(input: &mut Input<'_>) -> Result<(Span, TokenStream)> {
    let start = input
        .first()
        .ok_or_else(|| SpanError::at(input, "cast type"))?;
    let span = start.span();
    #[cfg(feature = "types")]
    {
        let mut probe = *input;
        if let Ok(parsed) = crate::ty::ty(&mut probe) {
            let consumed = input.len() - probe.len();
            if consumed > 0 {
                let raw: TokenStream = input[..consumed].iter().cloned().collect();
                let _ = parsed; // the typed view is rebuilt on demand by `Expr::cast_type`
                *input = probe;
                return Ok((span, raw));
            }
        }
    }
    // Fallback scanner for tokens the type parser cannot start on.
    let mut out = Vec::new();
    let mut angles = 0usize;
    while let Some(tt) = input.first() {
        let stop = match tt {
            TokenTree::Group(_) => false,
            TokenTree::Literal(_) => false,
            TokenTree::Ident(i) => i == "as" || i == "else" || i == "match",
            TokenTree::Punct(p) => {
                let c = p.as_char();
                match c {
                    '<' => {
                        angles += 1;
                        false
                    }
                    '>' if angles > 0 => {
                        angles -= 1;
                        false
                    }
                    ':' if angles == 0 && !out.is_empty() => true,
                    '&' | '*' if angles == 0 && !out.is_empty() => true,
                    ',' | ';' | '=' | '?' | '.' | '+' | '-' | '/' | '%' | '|' | '^' | '!' | '@'
                    | '~'
                        if angles == 0 =>
                    {
                        true
                    }
                    _ => false,
                }
            }
        };
        if stop {
            break;
        }
        out.push(tt.clone());
        *input = &input[1..];
    }
    if out.is_empty() {
        return Err(SpanError::at(input, "cast type"));
    }
    Ok((span, out.into_iter().collect()))
}

fn parse_postfix(input: &mut Input<'_>) -> Result<Expr> {
    let mut expr = parse_atom(input)?;
    loop {
        if input.first().is_some_and(
            |tt| matches!(tt, TokenTree::Group(g) if g.delimiter() == Delimiter::Parenthesis),
        ) {
            let (paren, args) = parse_args(input, Delimiter::Parenthesis)?;
            expr = Expr::Call {
                func: Box::new(expr),
                paren,
                args,
            };
            continue;
        }
        if input.first().is_some_and(
            |tt| matches!(tt, TokenTree::Group(g) if g.delimiter() == Delimiter::Bracket),
        ) {
            let (bracket, inner) = eat_group(input, Delimiter::Bracket)?;
            let index = parse_part(&inner)?;
            expr = Expr::Index {
                base: Box::new(expr),
                bracket,
                index: Box::new(index),
            };
            continue;
        }
        if let Some(span) = eat_punct(input, '?') {
            expr = Expr::Try {
                expr: Box::new(expr),
                span,
            };
            continue;
        }
        if input.first().is_some_and(|tt| is_punct(tt, '.'))
            && input.get(1).is_some_and(|tt| is_punct(tt, '.'))
        {
            // `a..b` is a range, not a field access followed by a range.
            break;
        }
        if let Some(dot) = eat_punct(input, '.') {
            if input.first().is_some_and(|tt| is_ident(tt, "await")) {
                let span = input[0].span();
                *input = &input[1..];
                expr = Expr::Await {
                    expr: Box::new(expr),
                    span,
                };
                continue;
            }
            let member = match input.first() {
                Some(TokenTree::Ident(i)) => {
                    let name = i.clone();
                    *input = &input[1..];
                    let turbofish = method_turbofish(&name, input)?;
                    if input.first().is_some_and(|tt| {
                        matches!(tt, TokenTree::Group(g) if g.delimiter() == Delimiter::Parenthesis)
                    }) {
                        let (_, args) = parse_args(input, Delimiter::Parenthesis)?;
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
                            &*input,
                            "`(` after the method's generic arguments",
                        ));
                    }
                    Member::Named(name)
                }
                Some(TokenTree::Literal(l)) => {
                    let (text, span) = (l.to_string(), l.span());
                    *input = &input[1..];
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
                    return Err(SpanError::at(&*input, "field, method or `await` after `.`"));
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
        .parse::<usize>()
        .map_err(|_| SpanError::new(span, "tuple index"))?;
    let mut index = Literal::usize_unsuffixed(index);
    index.set_span(span);
    Ok(Member::Unnamed { index, span })
}

fn parse_atom(input: &mut Input<'_>) -> Result<Expr> {
    if let Some(control) = expr_control::parse_control(input)? {
        return Ok(control);
    }
    match input.first() {
        Some(TokenTree::Literal(_)) => literal_expr(input),
        Some(TokenTree::Ident(i)) if i == "true" || i == "false" => {
            let value = i == "true";
            *input = &input[1..];
            Ok(Expr::Lit(Lit::Bool(value)))
        }
        Some(TokenTree::Ident(i)) if i == "const" && input.get(1).is_some_and(is_brace_group) => {
            let span = input[0].span();
            let mut probe = &input[1..];
            match expr_control::parse_block(&mut probe) {
                Ok(block) => {
                    *input = probe;
                    Ok(Expr::ConstBlock { span, block })
                }
                Err(_) => path_atom(input),
            }
        }
        Some(TokenTree::Ident(_)) => path_atom(input),
        Some(TokenTree::Punct(p)) if p.as_char() == ':' => path_atom(input),
        Some(TokenTree::Group(g)) if g.delimiter() == Delimiter::Parenthesis => {
            paren_or_tuple(input)
        }
        Some(TokenTree::Group(g)) if g.delimiter() == Delimiter::Bracket => array(input),
        Some(TokenTree::Group(g)) if g.delimiter() == Delimiter::Brace => {
            Ok(Expr::Block(expr_control::parse_block(input)?))
        }
        Some(TokenTree::Punct(p)) if p.as_char() == '<' => qpath(input),
        Some(TokenTree::Punct(p)) if p.as_char() == '_' => {
            let span = p.span();
            *input = &input[1..];
            Ok(Expr::Infer { span })
        }
        _ => Ok(Expr::Opaque(raw_until_comma(input)?)),
    }
}

/// A path is either a macro invocation, a struct literal, or a plain path.
/// The lookahead is done on a copy so a plain path atom leaves non-path
/// postfix tokens (`.`, `(`, `?`) for `parse_postfix`.
fn path_atom(input: &mut Input<'_>) -> Result<Expr> {
    let mut probe = *input;
    let path = expr_path_type(&mut probe)?;
    if probe.first().is_some_and(|tt| is_punct(tt, '!'))
        && probe
            .get(1)
            .is_some_and(|tt| matches!(tt, TokenTree::Group(g) if g.delimiter() != Delimiter::None))
    {
        *input = probe;
        let bang = input[0].span();
        *input = &input[1..];
        let Some(TokenTree::Group(group)) = input.first() else {
            return Err(SpanError::at(&*input, "macro arguments"));
        };
        let args = group.stream();
        *input = &input[1..];
        Ok(Expr::Macro { path, bang, args })
    } else if probe
        .first()
        .is_some_and(|tt| matches!(tt, TokenTree::Group(g) if g.delimiter() == Delimiter::Brace))
    {
        *input = probe;
        struct_literal(path, input)
    } else {
        *input = probe;
        Ok(Expr::Path(path))
    }
}

fn struct_literal(path: PathType, input: &mut Input<'_>) -> Result<Expr> {
    let (brace, inner) = eat_group(input, Delimiter::Brace)?;
    let mut fields = Vec::new();
    let mut dot2 = None;
    let mut rest = None;
    let mut slice: Input<'_> = &inner;
    while !slice.is_empty() {
        let span = slice[0].span();
        dot2 = eat_puncts(&mut slice, &['.', '.']);
        if dot2.is_some() {
            if !slice.is_empty() {
                rest = Some(Box::new(parse_part(slice)?));
            }
            break;
        }
        let ident = crate::ident(&mut slice)?;
        let member = Member::Named(ident.clone());
        let colon = eat_punct(&mut slice, ':');
        let expr = if colon.is_some() {
            comma_expr(&mut slice)?
        } else {
            // Field shorthand: `Foo { x }` is `Foo { x: x }`.
            Expr::Path(PathType {
                leading_colon: false,
                segments: vec![PathSegment {
                    ident,
                    args: Vec::new(),
                }],
            })
        };
        fields.push(StructField {
            member,
            colon,
            expr,
            span,
        });
        eat_comma(&mut slice)?;
    }
    Ok(Expr::Struct {
        path,
        brace,
        fields,
        dot2,
        rest,
    })
}

fn paren_or_tuple(input: &mut Input<'_>) -> Result<Expr> {
    let (span, inner) = eat_group(input, Delimiter::Parenthesis)?;
    let (mut elems, trailing_comma) = comma_exprs(&inner)?;
    if elems.len() == 1 && !trailing_comma {
        Ok(Expr::Paren {
            span,
            expr: Box::new(elems.pop().unwrap()),
        })
    } else {
        Ok(Expr::Tuple { span, elems })
    }
}

fn array(input: &mut Input<'_>) -> Result<Expr> {
    let (span, inner) = eat_group(input, Delimiter::Bracket)?;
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
        let elem = parse_part(&inner[..at])?;
        let len = parse_part(&inner[at + 1..])?;
        return Ok(Expr::Repeat {
            span,
            elem: Box::new(elem),
            len: Box::new(len),
        });
    }
    let (elems, _) = comma_exprs(&inner)?;
    Ok(Expr::Array { span, elems })
}

/// `<T as Trait>::Assoc`.  The qualified self type is kept verbatim; the
/// `path.rs` agent may replace this with its qualified-path AST later.
fn qpath(input: &mut Input<'_>) -> Result<Expr> {
    // The shared path grammar owns `<...>`; fall back to the frozen helper in
    // builds that enable `expr` without the `paths` feature.
    #[cfg(feature = "paths")]
    let (qself, span) = crate::path::angle_inner(input)?;
    #[cfg(not(feature = "paths"))]
    let (qself, span) = {
        let span = input[0].span();
        (crate::angle_args(input)?, span)
    };
    if !(input.len() >= 2 && is_punct(&input[0], ':') && is_punct(&input[1], ':')) {
        return Err(SpanError::at(&*input, "`::` after qualified self type"));
    }
    *input = &input[2..];
    let path = expr_path_type(input)?;
    Ok(Expr::QPath {
        span,
        qself: qself.into_iter().collect(),
        path,
    })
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
    fn method_turbofish() {
        let Expr::MethodCall { turbofish, .. } = p("s.collect::<Vec<_>>()") else {
            panic!("expected a method call")
        };
        assert!(matches!(&turbofish[..], [Type::Path(path)] if path.segments[0].ident == "Vec"));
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
                member: Member::Unnamed { .. },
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
        assert!(matches!(p("a as usize"), Expr::Cast { .. }));
        assert!(matches!(p("a as *const u8 + 1"), Expr::Binary { .. }));
        assert!(
            matches!(p("-1 as i64"), Expr::Cast { expr, .. } if matches!(*expr, Expr::Unary { op: '-', .. }))
        );
    }

    #[cfg(feature = "types")]
    #[test]
    fn cast_types_are_typed_and_raw_tokens_survive() {
        let e = p("a as Vec<u8>");
        match &e {
            Expr::Cast { ty, .. } => assert_eq!(ty.to_string(), "Vec < u8 >"),
            other => panic!("expected cast, got {other:?}"),
        }
        assert!(matches!(e.cast_type(), Some(crate::ty::Type::Path(_))));
        assert!(matches!(
            p("a as *const u8").cast_type(),
            Some(crate::ty::Type::Ptr { mutable: false, .. })
        ));
        assert!(matches!(
            p("a as dyn Trait + Send").cast_type(),
            Some(crate::ty::Type::TraitObject(_))
        ));
        // A cast in a larger expression keeps its own type boundary.
        match p("a as *const u8 + 1") {
            Expr::Binary { left, .. } => {
                assert!(matches!(
                    left.cast_type(),
                    Some(crate::ty::Type::Ptr { .. })
                ));
            }
            other => panic!("expected binary, got {other:?}"),
        }
        assert!(p("x + 1").cast_type().is_none());
    }

    #[test]
    fn exotic_prefix_and_const_block_forms() {
        let e = p("yield x + 1");
        assert!(matches!(e, Expr::Yield { .. }));
        let (_, value) = e.as_yield().expect("yield form");
        assert!(matches!(value, Some(Expr::Binary { .. })));
        assert!(matches!(
            p("box vec![1]").as_box(),
            Some((_, Expr::Macro { .. }))
        ));
        // A contextual keyword without an operand, or one used as a path
        // segment, stays an ordinary expression.
        assert!(matches!(p("yield"), Expr::Path(_)));
        assert!(p("yield").as_yield().is_none());
        assert!(matches!(p("box::new(1)"), Expr::Call { .. }));
        assert!(p("box::new(1)").as_box().is_none());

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
        assert!(matches!(p("*p"), Expr::Unary { op: '*', .. }));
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
        assert!(matches!(p("<T as Trait>::Assoc"), Expr::QPath { .. }));
    }
}
