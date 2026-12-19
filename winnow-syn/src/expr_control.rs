//! WP4 — blocks, closures and control-flow expressions.
//! Owned by the expression agent; declared from `super::expr`.

use crate::tokens::{advance, advance_tokens};
use super::*;

/// Typed view of raw pattern tokens recorded in the expression AST.  A leading
/// `|` is an optional or-pattern separator, not part of the pattern itself.
#[cfg(feature = "pat")]
fn typed_pattern(tokens: &TokenStream) -> Option<crate::pat::Pat> {
    let flat = token_vec(tokens.clone());
    let slice: &[TokenTree] = if flat.first().is_some_and(|tt| is_punct(tt, '|')) {
        &flat[1..]
    } else {
        &flat
    };
    // Parse the slice in place: it was just materialized, do not copy it again.
    let mut input = Tokens::new(slice);
    let pat = crate::pat::pat_tokens(&mut input).ok()?;
    input.is_empty().then_some(pat)
}

#[cfg(feature = "pat")]
impl Cond {
    /// The pattern of an `if let` / `while let` condition, if it is inside the
    /// pattern grammar.  Raw tokens stay in `Cond::Let::pat`.
    pub fn pattern(&self) -> Option<crate::pat::Pat> {
        match self {
            Cond::Let { pat, .. } => typed_pattern(pat),
            _ => None,
        }
    }
}

#[cfg(feature = "pat")]
impl MatchArm {
    /// The arm's pattern as a typed AST.  The guard is already typed in
    /// `MatchArm::guard`; raw pattern tokens stay in `MatchArm::pat`.
    pub fn pattern(&self) -> Option<crate::pat::Pat> {
        typed_pattern(&self.pat)
    }
}

#[cfg(feature = "pat")]
impl StmtKind {
    /// The pattern of a `let` statement, if it is inside the pattern grammar.
    pub fn pattern(&self) -> Option<crate::pat::Pat> {
        match self {
            StmtKind::Let { pat, .. } => typed_pattern(pat),
            _ => None,
        }
    }
}

#[cfg(feature = "pat")]
impl Expr {
    /// The pattern of a `for` loop, if it is inside the pattern grammar.
    pub fn for_pattern(&self) -> Option<crate::pat::Pat> {
        match self {
            Expr::For { pat, .. } => typed_pattern(pat),
            _ => None,
        }
    }

    /// Typed views of closure parameters.  Returns `None` if any parameter is
    /// outside the pattern grammar (for example a `mut x: u8` annotation);
    /// the raw tokens remain in `Expr::Closure::params`.
    pub fn closure_patterns(&self) -> Option<Vec<crate::pat::Pat>> {
        match self {
            Expr::Closure { params, .. } => params
                .iter()
                .map(|param| typed_pattern(&param.pat))
                .collect(),
            _ => None,
        }
    }
}

/// Dispatch a leading control-flow token.  `Ok(None)` means "not a control
/// expression", so the operator parser can try its own atoms.
pub(crate) fn parse_control(input: &mut Input<'_>) -> Result<Option<Expr>> {
    crate::tokens::borrowed(input, parse_control_tokens)
}

pub(crate) fn parse_control_tokens(input: &mut Tokens<'_>) -> Result<Option<Expr>> {
    let expr = match input.first() {
        Some(TokenTree::Ident(i)) if i == "if" => parse_if(input)?,
        Some(TokenTree::Ident(i)) if i == "match" => parse_match(input)?,
        Some(TokenTree::Ident(i)) if i == "for" && binder_follows(input) => binder_closure(input)?,
        Some(TokenTree::Ident(i)) if i == "loop" || i == "while" || i == "for" => {
            parse_loop_kw(input, None)?
        }
        Some(TokenTree::Ident(i)) if i == "return" => parse_return(input)?,
        Some(TokenTree::Ident(i)) if i == "become" => {
            let span = eat_keyword_tokens(input, "become").unwrap();
            Expr::Become {
                span,
                expr: Box::new(expr_tokens(input)?),
            }
        }
        Some(TokenTree::Ident(i)) if i == "break" => parse_break(input)?,
        Some(TokenTree::Ident(i)) if i == "continue" => parse_continue(input)?,
        Some(TokenTree::Ident(i)) if i == "unsafe" => {
            let span = input[0].span();
            advance(input);
            Expr::Unsafe {
                span,
                expr: Box::new(Expr::Block(parse_block_tokens(input)?)),
            }
        }
        // `try!(…)` is a macro call in edition 2015.
        Some(TokenTree::Ident(i))
            if i == "try"
                && matches!(input.get(1), Some(TokenTree::Group(g)) if g.delimiter() == Delimiter::Brace) =>
        {
            let span = input[0].span();
            advance(input);
            Expr::TryBlock {
                span,
                expr: Box::new(Expr::Block(parse_block_tokens(input)?)),
            }
        }
        Some(TokenTree::Ident(i)) if i == "async" => parse_async(input)?,
        Some(TokenTree::Ident(i)) if i == "move" => {
            // Only a `move |...|` closure is an expression here.
            let mut probe = input.clone();
            let move_span = eat_keyword_tokens(&mut probe, "move").unwrap();
            if matches!(probe.first(), Some(tt) if is_punct(tt, '|')) {
                *input = probe;
                parse_closure(input, None, None, Some(move_span))?
            } else {
                return Ok(None);
            }
        }
        Some(TokenTree::Punct(p)) if p.as_char() == '|' => parse_closure(input, None, None, None)?,
        Some(TokenTree::Punct(p)) if p.as_char() == '\'' => {
            let label = parse_label(input)?;
            match input.first() {
                Some(TokenTree::Ident(i)) if i == "loop" || i == "while" || i == "for" => {
                    parse_loop_kw(input, Some(label))?
                }
                Some(TokenTree::Group(g)) if g.delimiter() == Delimiter::Brace => Expr::Labeled {
                    label,
                    expr: Box::new(Expr::Block(parse_block_tokens(input)?)),
                },
                _ => {
                    return Err(SpanError::at(
                        input,
                        "loop, while, for or block after label",
                    ));
                }
            }
        }
        _ => return Ok(None),
    };
    Ok(Some(expr))
}

/// `'label:` — the colon is part of the label, not of the labelled form.
fn parse_label(input: &mut Tokens<'_>) -> Result<Label> {
    if !matches!(input.first(), Some(tt) if is_punct(tt, '\'')) {
        return Err(SpanError::at(input, "label"));
    }
    advance(input);
    let name = crate::tokens::ident(input)?.clone();
    let colon =
        eat_punct_tokens(input, ':').ok_or_else(|| SpanError::at(input, "`:` after label"))?;
    Ok(Label { name, colon })
}

/// A bare `'label` (without the colon), used by `break` and `continue`.
fn peek_label_name(input: &Tokens<'_>) -> Option<(Ident, usize)> {
    if input.len() < 2 || !is_punct(&input[0], '\'') || !matches!(input[1], TokenTree::Ident(_)) {
        return None;
    }
    let TokenTree::Ident(name) = &input[1] else {
        return None;
    };
    Some((name.clone(), 2))
}

/// A condition or scrutinee, which ends at the `{ … }` body after it.
fn parse_condition(input: &mut Tokens<'_>) -> Result<Expr> {
    expr_ops::expr_prec_tokens(input, 0, expr_ops::Mode::Condition)
}

/// A condition: `&&`-separated elements, each `let pat = value` or an expression.  The mode says
/// whether a `{ … }` after it is a body ([`Condition`](expr_ops::Mode::Condition)) or not.
fn parse_cond(input: &mut Tokens<'_>, mode: expr_ops::Mode) -> Result<Cond> {
    let element_bp = expr_ops::binding_power(BinOp::AndAnd) + 1;
    let mut parts = vec![cond_part(input, element_bp, mode)?];
    let mut ands = Vec::new();
    while let Some((BinOp::AndAnd, span, len)) = expr_ops::peek_binary_tokens(input) {
        advance_tokens(input, len);
        ands.push(span);
        parts.push(cond_part(input, element_bp, mode)?);
    }
    if parts.iter().any(|part| matches!(part, Cond::Let { .. })) {
        return Ok(match parts.len() {
            1 => parts.remove(0),
            _ => Cond::Chain(parts),
        });
    }
    // No `let`: the same `Binary` as any other expression, and `||` can follow.
    let mut exprs = parts.into_iter().filter_map(|part| match part {
        Cond::Expr(expr) => Some(*expr),
        _ => None,
    });
    let mut lhs = exprs
        .next()
        .ok_or_else(|| SpanError::at(input, "condition"))?;
    for (span, rhs) in ands.into_iter().zip(exprs) {
        lhs = Expr::Binary {
            op: BinOp::AndAnd,
            span,
            left: Box::new(lhs),
            right: Box::new(rhs),
        };
    }
    Ok(Cond::Expr(Box::new(expr_ops::operators_tokens(
        lhs, input, 0, mode,
    )?)))
}

fn cond_part(input: &mut Tokens<'_>, min_bp: u8, mode: expr_ops::Mode) -> Result<Cond> {
    let value =
        |input: &mut Tokens<'_>| expr_ops::expr_prec_tokens(input, min_bp, mode).map(Box::new);
    let mut probe = input.clone();
    if let Some(let_span) = eat_keyword_tokens(&mut probe, "let") {
        #[cfg(feature = "pat")]
        {
            let pattern_start = probe.clone();
            let mut pattern_probe = probe.clone();
            if crate::tokens::from_input(crate::pat::pat)
                .parse_next(&mut pattern_probe)
                .is_ok()
            {
                let pattern_end = pattern_probe.clone();
                let mut after_eq = pattern_probe;
                if eat_punct_tokens(&mut after_eq, '=').is_some() {
                    let pat: TokenStream = pattern_start.peek_finish()
                        [..pattern_start.len() - pattern_end.len()]
                        .iter()
                        .cloned()
                        .collect();
                    *input = after_eq;
                    return Ok(Cond::Let {
                        pat,
                        expr: value(input)?,
                        let_span,
                    });
                }
            }
        }
        let mut pat = TokenStream::new();
        while let Some(tt) = probe.first() {
            if is_punct(tt, '=') {
                break;
            }
            pat.extend(std::iter::once(tt.clone()));
            probe.next_token();
        }
        if eat_punct_tokens(&mut probe, '=').is_none() {
            return Err(SpanError::at(&probe, "`=` in `if let`"));
        }
        *input = probe;
        Ok(Cond::Let {
            pat,
            expr: value(input)?,
            let_span,
        })
    } else {
        Ok(Cond::Expr(value(input)?))
    }
}

fn parse_if(input: &mut Tokens<'_>) -> Result<Expr> {
    let span = eat_keyword_tokens(input, "if").unwrap();
    let cond = parse_cond(input, expr_ops::Mode::Condition)?;
    let then = parse_block_tokens(input)?;
    let else_ = if eat_keyword_tokens(input, "else").is_some() {
        if matches!(input.first(), Some(tt) if is_ident(tt, "if")) {
            Some(Box::new(parse_if(input)?))
        } else {
            Some(Box::new(Expr::Block(parse_block_tokens(input)?)))
        }
    } else {
        None
    };
    Ok(Expr::If {
        span,
        cond,
        then,
        else_,
    })
}

/// The tokens between a match arm's `if` and `=>`.
fn parse_guard(tokens: &Tokens<'_>) -> Result<Cond> {
    let mut tokens = tokens.clone();
    let cond = parse_cond(&mut tokens, expr_ops::Mode::Expr)?;
    if !tokens.is_empty() {
        return Err(SpanError::at(&tokens, "`=>`"));
    }
    Ok(cond)
}

/// Where a match arm's pattern ends and its guard starts.
struct ArmHead {
    pat_end: usize,
    guard_span: Option<Span>,
    guard: Option<Cond>,
}

/// Splits an arm head: the typed pattern parse decides the boundary when it
/// succeeds, otherwise the first top-level `if` does.
fn arm_head(head: &[TokenTree]) -> Result<ArmHead> {
    let mut guard = None;
    let mut guard_span = None;
    let mut pat_end = head.len();
    #[cfg(not(feature = "pat"))]
    let typed_boundary = false;
    #[cfg(feature = "pat")]
    let typed_boundary = {
        let mut pattern_probe = Tokens::new(head);
        if matches!(pattern_probe.first(), Some(tt) if is_punct(tt, '|')) {
            pattern_probe.next_token();
        }
        let parsed = crate::tokens::from_input(crate::pat::pat)
            .parse_next(&mut pattern_probe)
            .is_ok();
        if parsed && matches!(pattern_probe.first(), Some(tt) if is_ident(tt, "if")) {
            pat_end = head.len() - pattern_probe.len();
            guard_span = Some(pattern_probe[0].span());
            guard = Some(parse_guard(&Tokens::new(
                &pattern_probe.peek_finish()[1..],
            ))?);
        }
        parsed && (pattern_probe.is_empty() || guard.is_some())
    };
    if !typed_boundary {
        if let Some(n) = head.iter().position(|tt| is_ident(tt, "if")) {
            pat_end = n;
            guard_span = Some(head[n].span());
            guard = Some(parse_guard(&Tokens::new(&head[n + 1..]))?);
        }
    }
    Ok(ArmHead {
        pat_end,
        guard_span,
        guard,
    })
}

fn parse_match(input: &mut Tokens<'_>) -> Result<Expr> {
    let span = eat_keyword_tokens(input, "match").unwrap();
    let scrutinee = parse_condition(input)?;
    let (_, inner) = eat_group_tokens(input, Delimiter::Brace)?;
    // The brace group is opaque to the outer flattening, but its arms are
    // parsed here, so fragments in them are spliced now.
    let inner = crate::flatten_invisible_owned(inner);
    let mut rest = Tokens::new(&inner);
    let mut arms = Vec::new();
    while !rest.is_empty() {
        // The head has no top-level `=>`: a closure or `=>` in a guard is inside a group.
        let all = rest.peek_finish();
        let arrow = (0..all.len().saturating_sub(1))
            .find(|&n| is_punct(&all[n], '=') && is_punct(&all[n + 1], '>'))
            .ok_or_else(|| SpanError::at(all, "`=>` in match arm"))?;
        let arm_span = all[0].span();
        advance_tokens(&mut rest, arrow + 2);
        let (body, block_like) = expr_ops::stmt_expr_tokens(&mut rest)?;
        let comma = eat_punct_tokens(&mut rest, ',');
        if comma.is_none() && !block_like && !rest.is_empty() {
            return Err(SpanError::at(&rest, "`,` after a match arm"));
        }
        let head = arm_head(&all[..arrow])?;
        let pat: TokenStream = all[..head.pat_end].iter().cloned().collect();
        arms.push(MatchArm {
            pat,
            guard: head.guard,
            guard_span: head.guard_span,
            body,
            comma,
            span: arm_span,
        });
    }
    Ok(Expr::Match {
        span,
        expr: Box::new(scrutinee),
        arms,
    })
}

fn parse_loop_kw(input: &mut Tokens<'_>, label: Option<Label>) -> Result<Expr> {
    let mut probe = input.clone();
    if let Some(span) = eat_keyword_tokens(&mut probe, "loop") {
        *input = probe;
        return Ok(Expr::Loop {
            span,
            label,
            body: parse_block_tokens(input)?,
        });
    }
    let mut probe = input.clone();
    if let Some(span) = eat_keyword_tokens(&mut probe, "while") {
        *input = probe;
        let cond = parse_cond(input, expr_ops::Mode::Condition)?;
        return Ok(Expr::While {
            span,
            label,
            cond,
            body: parse_block_tokens(input)?,
        });
    }
    let mut probe = input.clone();
    if let Some(span) = eat_keyword_tokens(&mut probe, "for") {
        *input = probe;
        #[cfg(feature = "pat")]
        {
            let pattern_start = input.clone();
            let mut pattern_probe = pattern_start.clone();
            if crate::tokens::from_input(crate::pat::pat)
                .parse_next(&mut pattern_probe)
                .is_ok()
            {
                let pattern_end = pattern_probe.clone();
                let mut after_in = pattern_probe;
                if eat_keyword_tokens(&mut after_in, "in").is_some() {
                    let pat: TokenStream = pattern_start.peek_finish()
                        [..pattern_start.len() - pattern_end.len()]
                        .iter()
                        .cloned()
                        .collect();
                    *input = after_in;
                    return Ok(Expr::For {
                        span,
                        label,
                        pat,
                        expr: Box::new(parse_condition(input)?),
                        body: parse_block_tokens(input)?,
                    });
                }
            }
        }
        let mut pat = TokenStream::new();
        while let Some(tt) = input.first() {
            if is_ident(tt, "in") {
                break;
            }
            pat.extend(std::iter::once(tt.clone()));
            advance(input);
        }
        if eat_keyword_tokens(input, "in").is_none() {
            return Err(SpanError::at(input, "`in` in `for` loop"));
        }
        return Ok(Expr::For {
            span,
            label,
            pat,
            expr: Box::new(parse_condition(input)?),
            body: parse_block_tokens(input)?,
        });
    }
    Err(SpanError::at(input, "loop, while or for"))
}

/// The value of `return` or `break`, absent at the end, `,` or `;`: `return { 1 }` returns the block.
fn optional_expr(input: &mut Tokens<'_>) -> Result<Option<Expr>> {
    if input.is_empty() || is_punct(&input[0], ',') || is_punct(&input[0], ';') {
        return Ok(None);
    }
    expr_tokens(input).map(Some)
}

fn parse_return(input: &mut Tokens<'_>) -> Result<Expr> {
    let span = eat_keyword_tokens(input, "return").unwrap();
    Ok(Expr::Return {
        span,
        expr: optional_expr(input)?.map(Box::new),
    })
}

fn parse_break(input: &mut Tokens<'_>) -> Result<Expr> {
    let span = eat_keyword_tokens(input, "break").unwrap();
    let label = peek_label_name(input).map(|(name, len)| {
        advance_tokens(input, len);
        name
    });
    Ok(Expr::Break {
        span,
        label,
        expr: optional_expr(input)?.map(Box::new),
    })
}

fn parse_continue(input: &mut Tokens<'_>) -> Result<Expr> {
    let span = eat_keyword_tokens(input, "continue").unwrap();
    let label = peek_label_name(input).map(|(name, len)| {
        advance_tokens(input, len);
        name
    });
    Ok(Expr::Continue { span, label })
}

fn parse_async(input: &mut Tokens<'_>) -> Result<Expr> {
    let span = eat_keyword_tokens(input, "async").unwrap();
    let move_span = eat_keyword_tokens(input, "move");
    if matches!(input.first(), Some(tt) if is_punct(tt, '|')) {
        parse_closure(input, None, Some(span), move_span)
    } else {
        Ok(Expr::Async {
            span,
            move_span,
            expr: Box::new(Expr::Block(parse_block_tokens(input)?)),
        })
    }
}

/// `for<'a>`, `for<#[a] 'a>` or `for<>` starts a closure; `for <T as Tr>::A in …` is a loop over a path pattern.
fn binder_follows(input: &[TokenTree]) -> bool {
    matches!(input, [_, lt, next, ..] if is_punct(lt, '<') && ['\'', '>', '#'].iter().any(|&c| is_punct(next, c)))
}

fn binder_closure(input: &mut Tokens<'_>) -> Result<Expr> {
    let span = input[0].span();
    advance(input);
    let lifetimes = crate::ty::for_lifetimes_tokens(input)?;
    let async_span = eat_keyword_tokens(input, "async");
    let move_span = eat_keyword_tokens(input, "move");
    parse_closure(input, Some((span, lifetimes)), async_span, move_span)
}

fn parse_closure(
    input: &mut Tokens<'_>,
    binder: Option<(Span, Vec<crate::ty::ForLifetime>)>,
    async_span: Option<Span>,
    move_span: Option<Span>,
) -> Result<Expr> {
    let span = binder
        .as_ref()
        .map(|(span, _)| *span)
        .or(async_span)
        .or(move_span)
        .unwrap_or_else(|| input[0].span());
    eat_punct_tokens(input, '|').ok_or_else(|| SpanError::at(input, "`|` to start closure"))?;
    let mut params = Vec::new();
    // `||` has no parameters; the two `|` tokens are adjacent punctuation.
    while eat_punct_tokens(input, '|').is_none() {
        let attrs = crate::attrs::any_attributes_tokens(input)?;
        let pat = pattern(input, false)?;
        params.push(ClosureParam {
            attrs,
            pat,
            ty: typed(input)?,
        });
        if eat_punct_tokens(input, ',').is_none()
            && !matches!(input.first(), Some(tt) if is_punct(tt, '|'))
        {
            return Err(SpanError::at(input, "`,` or `|` after a closure parameter"));
        }
    }
    let output = crate::ty::return_type_tokens(input)?;
    Ok(Expr::Closure {
        span,
        binder: binder.map(|(_, lifetimes)| lifetimes),
        async_span,
        move_span,
        params,
        output,
        body: Box::new(expr_tokens(input)?),
    })
}

/// Parse a `{ ... }` group as a block of statements.
pub(crate) fn parse_block(input: &mut Input<'_>) -> Result<Block> {
    crate::tokens::borrowed(input, parse_block_tokens)
}

pub(crate) fn parse_block_tokens(input: &mut Tokens<'_>) -> Result<Block> {
    let (span, inner) = eat_group_tokens(input, Delimiter::Brace)?;
    // The brace group is opaque to the outer flattening, but its statements
    // are parsed here, so fragments in them are spliced now.
    let inner = crate::flatten_invisible_owned(inner);
    let mut rest = Tokens::new(&inner);
    let mut stmts = Vec::new();
    while !rest.is_empty() {
        match eat_punct_tokens(&mut rest, ';') {
            Some(span) => stmts.push(Stmt {
                attrs: Vec::new(),
                kind: StmtKind::Empty,
                semi: true,
                span,
            }),
            None => stmts.push(stmt(&mut rest)?),
        }
    }
    Ok(Block { span, stmts })
}

/// Parse a `{ ... }` group, keeping a statement that does not parse as opaque
/// tokens.  The strict [`parse_block`] still fails on the first error.
pub(crate) fn parse_block_recovering_tokens(input: &mut Tokens<'_>) -> Result<RecoveredBlock> {
    let (span, inner) = eat_group_tokens(input, Delimiter::Brace)?;
    let inner = crate::flatten_invisible_owned(inner);
    let mut rest = Tokens::new(&inner);
    let mut stmts = Vec::new();
    let mut opaque = Vec::new();
    while let Some(first_span) = rest.first().map(TokenTree::span) {
        if let Some(semi) = eat_punct_tokens(&mut rest, ';') {
            stmts.push(Stmt {
                attrs: Vec::new(),
                kind: StmtKind::Empty,
                semi: true,
                span: semi,
            });
            continue;
        }
        let before = rest.clone();
        match stmt(&mut rest) {
            Ok(statement) => stmts.push(statement),
            Err(error) => {
                rest = before;
                let len = stmt_len(&rest);
                opaque.push(OpaqueStmt {
                    tokens: rest.peek_finish()[..len].iter().cloned().collect(),
                    span: first_span,
                    error,
                });
                advance_tokens(&mut rest, len);
            }
        }
    }
    Ok(RecoveredBlock {
        block: Block { span, stmts },
        opaque,
    })
}

/// The tokens of one statement, up to and including its `;`, or to the end.
fn stmt_len(input: &[TokenTree]) -> usize {
    let mut angles = crate::Angles::default();
    for (index, tt) in input.iter().enumerate() {
        if angles.depth == 0 && is_punct(tt, ';') {
            return index + 1;
        }
        angles.step(tt);
    }
    input.len()
}

fn stmt(input: &mut Tokens<'_>) -> Result<Stmt> {
    let span = input[0].span();
    if let Some(len) = item_len(input) {
        let tokens = input.peek_finish()[..len].iter().cloned().collect();
        advance_tokens(input, len);
        return Ok(Stmt {
            attrs: Vec::new(),
            kind: StmtKind::Item(tokens),
            semi: false,
            span,
        });
    }
    let attrs = crate::attrs::any_attributes_tokens(input)?;
    if eat_keyword_tokens(input, "let").is_some() {
        let kind = let_stmt(input)?;
        if eat_punct_tokens(input, ';').is_none() {
            return Err(SpanError::at(input, "`;` after `let`"));
        }
        return Ok(Stmt {
            attrs,
            kind,
            semi: true,
            span,
        });
    }
    let (expr, ends) = expr_ops::stmt_expr_tokens(input)?;
    let semi = eat_punct_tokens(input, ';').is_some();
    if !semi && !ends && !input.is_empty() {
        return Err(SpanError::at(input, "`;`"));
    }
    Ok(Stmt {
        attrs,
        kind: StmtKind::Expr(expr),
        semi,
        span,
    })
}

/// `let` already eaten: the pattern, an optional `: Type`, `= value` and `else { … }`.
fn let_stmt(input: &mut Tokens<'_>) -> Result<StmtKind> {
    let pat = pattern(input, true)?;
    let ty = typed(input)?;
    if eat_punct_tokens(input, '=').is_none() {
        return Ok(StmtKind::Let {
            pat,
            ty,
            expr: None,
            else_: None,
        });
    }
    let expr = Some(expr_tokens(input)?);
    let else_ = match eat_keyword_tokens(input, "else") {
        Some(_) => Some(parse_block_tokens(input)?),
        None => None,
    };
    Ok(StmtKind::Let {
        pat,
        ty,
        expr,
        else_,
    })
}

/// An optional `: Type`.
fn typed(input: &mut Tokens<'_>) -> Result<Option<(Span, Box<Type>)>> {
    match eat_punct_tokens(input, ':') {
        Some(colon) => Ok(Some((colon, Box::new(crate::ty::ty_tokens(input)?)))),
        None => Ok(None),
    }
}

/// The tokens of a pattern; a closure parameter's has no top-level `|`.  Without the `pat`
/// feature they end at a top-level `:`, `=`, `;` or `,`, or at `|` in a closure parameter.
fn pattern(input: &mut Tokens<'_>, top_alt: bool) -> Result<TokenStream> {
    let start = input.peek_finish();
    #[cfg(feature = "pat")]
    {
        // The type after `:` is parsed by the caller, into its own field.
        if top_alt {
            crate::pat::pat_without_type_tokens(input)?;
        } else {
            crate::pat::pat_alt_without_type_tokens(input)?;
        }
    }
    #[cfg(not(feature = "pat"))]
    {
        let all = input.peek_finish();
        let mut n = 0;
        while let Some(tt) = all.get(n) {
            if is_punct(tt, ':') && all.get(n + 1).is_some_and(|next| is_punct(next, ':')) {
                n += 2;
                continue;
            }
            let ends = [':', '=', ';', ','].iter().any(|&c| is_punct(tt, c));
            if ends || !top_alt && is_punct(tt, '|') {
                break;
            }
            n += 1;
        }
        advance_tokens(input, n);
    }
    if input.len() == start.len() {
        return Err(SpanError::at(input, "pattern"));
    }
    Ok(start[..start.len() - input.len()].iter().cloned().collect())
}

/// The length of the item that starts `input`, with its attributes, if it is one.  An item ends
/// at its first `;` or `{ … }` body, except those that end with `;` after a brace group.
fn item_len(input: &[TokenTree]) -> Option<usize> {
    let mut n = 0;
    while input.get(n).is_some_and(|tt| is_punct(tt, '#')) && input.get(n + 1).is_some() {
        n += 2;
    }
    let word = |n: usize| match input.get(n) {
        Some(TokenTree::Ident(i)) => Some(i.to_string()),
        _ => None,
    };
    if word(n).as_deref() == Some("pub") {
        n += 1;
        if matches!(input.get(n), Some(TokenTree::Group(g)) if g.delimiter() == Delimiter::Parenthesis)
        {
            n += 1;
        }
    }
    // Qualifiers, each only when an item keyword can follow it.
    let item_word = |n: usize| {
        matches!(
            word(n).as_deref(),
            Some("fn" | "unsafe" | "async" | "extern" | "impl" | "trait" | "mod")
        )
    };
    loop {
        match word(n).as_deref() {
            Some("const" | "async" | "unsafe" | "safe" | "default") if item_word(n + 1) => n += 1,
            Some("extern")
                if matches!(input.get(n + 1), Some(TokenTree::Literal(_))) && item_word(n + 2) =>
            {
                n += 2
            }
            _ => break,
        }
    }
    let next_is = |f: fn(&TokenTree) -> bool| input.get(n + 1).is_some_and(f);
    let ends_at_semi = match word(n).as_deref() {
        Some("use" | "type") => true,
        // Unless it is a closure, `static || …`, or a block, `const { … }`.
        Some("static") if !next_is(|tt| is_punct(tt, '|')) => true,
        Some("const") if !next_is(|tt| is_punct(tt, '|') || matches!(tt, TokenTree::Group(_))) => {
            true
        }
        Some("extern") if word(n + 1).as_deref() == Some("crate") => true,
        Some("fn" | "struct" | "enum" | "impl" | "trait" | "mod" | "macro" | "extern") => false,
        // `union` is only a keyword before the item's name: `union.x` is a field.
        Some("union") if next_is(|tt| matches!(tt, TokenTree::Ident(_))) => false,
        Some("macro_rules") if next_is(|tt| is_punct(tt, '!')) => false,
        _ => return None,
    };
    // A braced const argument, as in `impl Tr<{ N }> for S {}`, is inside `<…>`.
    let mut angles = 0usize;
    for (at, tt) in input.iter().enumerate().skip(n) {
        let arrow = at > 0 && is_punct(&input[at - 1], '-');
        if is_punct(tt, '<') {
            angles += 1;
        } else if is_punct(tt, '>') && !arrow {
            angles = angles.saturating_sub(1);
        }
        if is_punct(tt, ';') {
            return Some(at + 1);
        }
        let brace = matches!(tt, TokenTree::Group(g) if g.delimiter() == Delimiter::Brace);
        if !ends_at_semi && angles == 0 && brace {
            return Some(at + 1);
        }
    }
    Some(input.len())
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
    fn empty_statements_are_kept() {
        let src = "{ ; macro_rules ! m { () => { } } ; f () ; ; }";
        assert_eq!(emitted(src), src);
    }

    #[test]
    fn items_with_braced_const_arguments() {
        let src =
            "{ impl < T > H < { crate :: X } > for M < T > { } fn f () -> A < { N } > { } 1 }";
        match p(src) {
            Expr::Block(b) => assert_eq!(b.stmts.len(), 3),
            other => panic!("{other:?}"),
        }
        assert_eq!(emitted(src), src);
    }

    #[test]
    fn blocks_and_let_statements() {
        match p("{ let x = 1; x + 2 }") {
            Expr::Block(b) => {
                assert_eq!(b.stmts.len(), 2);
                assert!(matches!(b.stmts[0].kind, StmtKind::Let { .. }));
                assert!(b.stmts[0].semi);
                assert!(matches!(
                    b.stmts[1].kind,
                    StmtKind::Expr(Expr::Binary { .. })
                ));
            }
            other => panic!("unexpected: {other:?}"),
        }
        assert!(matches!(p("{}"), Expr::Block(_)));
    }

    fn stmts(src: &str) -> Vec<Stmt> {
        match p(src) {
            Expr::Block(b) => b.stmts,
            other => panic!("not a block: {other:?}"),
        }
    }

    fn emitted(src: &str) -> String {
        crate::emit::expr_tokens(&p(src)).to_string()
    }

    #[test]
    fn block_like_expressions_end_a_statement() {
        for src in [
            "{ if a {} b }",
            "{ match x {} b }",
            "{ unsafe { f() } b }",
            "{ 'a: loop {} b }",
            "{ {} b }",
        ] {
            let stmts = stmts(src);
            assert_eq!(stmts.len(), 2, "{src}");
            assert!(!stmts[0].semi, "{src}");
        }
        // A method call or `?` continues the expression, and then it needs a `;`.
        assert_eq!(stmts("{ match x {}.len() + 1 }").len(), 1);
        assert!(parse_expr("{ match x {}.len() b }".parse().unwrap()).is_err());
        assert!(parse_expr("{ f() g() }".parse().unwrap()).is_err());
        // A brace macro ends a statement too, and keeps its braces.
        assert_eq!(stmts("{ m! { } x }").len(), 2);
        assert_eq!(emitted("{ m! { } x }"), "{ m ! { } x }");
    }

    #[test]
    fn let_statements() {
        let stmts = stmts(
            "{ let x: Box<dyn Iterator<Item = u8>> = f(); let Some(y) = x else { return; }; }",
        );
        let StmtKind::Let {
            pat,
            ty: Some(_),
            expr: Some(_),
            else_: None,
        } = &stmts[0].kind
        else {
            panic!()
        };
        assert_eq!(pat.to_string(), "x");
        #[cfg(feature = "pat")]
        assert!(stmts[0].kind.pattern().is_some());
        assert!(matches!(
            &stmts[1].kind,
            StmtKind::Let { else_: Some(_), .. }
        ));
        assert_eq!(
            emitted("{ let Some(y) = x else { return; }; }"),
            "{ let Some (y) = x else { return ; } ; }"
        );
        assert!(parse_expr("{ let x = 1 }".parse().unwrap()).is_err());
    }

    #[test]
    fn recovery_reports_why_each_statement_failed() {
        let invalid = "{ let x = ; }";
        assert!(parse_expr(invalid.parse().unwrap()).is_err());
        let recovered = crate::expr::parse_block_recovering(invalid.parse().unwrap()).unwrap();
        assert!(recovered.block.stmts.is_empty());
        assert_eq!(recovered.opaque.len(), 1);
        assert!(!recovered.opaque[0].error.is_unsupported());

        let unsupported = "{ a; box b; c }";
        let error = parse_expr(unsupported.parse().unwrap()).unwrap_err();
        assert!(error.is_unsupported());
        let recovered = crate::expr::parse_block_recovering(unsupported.parse().unwrap()).unwrap();
        assert_eq!(recovered.block.stmts.len(), 2);
        assert_eq!(recovered.opaque.len(), 1);
        assert!(recovered.opaque[0].error.is_unsupported());
        assert_eq!(recovered.opaque[0].tokens.to_string(), "box b ;");

        // Strict parsing still rejects genuinely invalid code.
        for invalid in ["{ f() g() }", "{ let x = 1 }", "{ 1 + }", "{ if x }"] {
            assert!(parse_expr(invalid.parse().unwrap()).is_err(), "{invalid}");
        }
    }

    #[test]
    fn recovering_keeps_bad_statements() {
        let src = "{ let x = ; let y = 1; #[attr] bad bad; (a, b) }";
        assert!(parse_expr(src.parse().unwrap()).is_err());
        let all = crate::token_vec(src.parse().unwrap());
        let mut input = Tokens::new(&all);
        let recovered = parse_block_recovering_tokens(&mut input).unwrap();
        assert!(input.is_empty());
        assert_eq!(recovered.block.stmts.len(), 2);
        assert_eq!(recovered.opaque.len(), 2);
        let first = recovered.opaque[0].tokens.to_string();
        assert!(first.starts_with("let x"), "{first}");
        assert!(first.ends_with(';'), "{first}");
        let second = recovered.opaque[1].tokens.to_string();
        assert!(second.contains("# [attr]"), "{second}");
        assert!(second.contains("bad bad"), "{second}");

        let all = crate::token_vec("{ a; b }".parse().unwrap());
        let recovered = parse_block_recovering_tokens(&mut Tokens::new(&all)).unwrap();
        assert!(recovered.opaque.is_empty());
        assert_eq!(recovered.block.stmts.len(), 2);
    }

    #[test]
    fn ordinary_function_bodies() {
        let one = |src: &str| {
            let mut stmts = stmts(src).into_iter();
            let stmt = stmts
                .next()
                .unwrap_or_else(|| panic!("no statement in {src}"));
            assert!(stmts.next().is_none(), "more than one statement in {src}");
            stmt.kind
        };

        assert!(matches!(
            one("{ (a, b) }"),
            StmtKind::Expr(Expr::Tuple { ref elems, .. }) if elems.len() == 2
        ));
        assert!(matches!(
            one("{ 1.get_val() }"),
            StmtKind::Expr(Expr::MethodCall { .. })
        ));
        assert!(matches!(
            one("{ I2 {}.get_val() }"),
            StmtKind::Expr(Expr::MethodCall { ref recv, .. })
                if matches!(**recv, Expr::Struct { .. })
        ));
        assert!(matches!(
            one("{ Self { a: 1, b: 2, } }"),
            StmtKind::Expr(Expr::Struct { ref fields, .. }) if fields.len() == 2
        ));
        assert!(matches!(
            one("{ T::Assoc::default() }"),
            StmtKind::Expr(Expr::Call { ref func, .. }) if matches!(**func, Expr::Path(_))
        ));

        let kinds = stmts("{ a += 1; b += 2; (a, b) }");
        assert_eq!(kinds.len(), 3);
        assert!(matches!(kinds[0].kind, StmtKind::Expr(Expr::Assign { .. })));
        assert!(matches!(kinds[1].kind, StmtKind::Expr(Expr::Assign { .. })));
        assert!(matches!(kinds[2].kind, StmtKind::Expr(Expr::Tuple { .. })));

        let kinds = stmts("{ async {}.await; (x, y) }");
        assert_eq!(kinds.len(), 2);
        assert!(matches!(kinds[0].kind, StmtKind::Expr(Expr::Await { .. })));
        assert!(matches!(kinds[1].kind, StmtKind::Expr(Expr::Tuple { .. })));

        let kinds = stmts("{ #[allow(dead_code)] let x = 1; x }");
        assert_eq!(kinds.len(), 2);
        assert_eq!(kinds[0].attrs.len(), 1);
        assert!(matches!(kinds[0].kind, StmtKind::Let { .. }));
        assert!(matches!(kinds[1].kind, StmtKind::Expr(Expr::Path(_))));

        let kinds = stmts("{ drop(a); drop(b); }");
        assert_eq!(kinds.len(), 2);
        assert!(kinds
            .iter()
            .all(|stmt| matches!(stmt.kind, StmtKind::Expr(Expr::Call { .. }))));
    }

    #[test]
    fn statement_attributes_and_items() {
        let stmts =
            stmts("{ #[cfg(a)] let x = 1; #[derive(Clone)] struct S { a: u8 } S { a: 1 } }");
        assert_eq!(stmts[0].attrs.len(), 1);
        assert!(
            matches!(&stmts[1].kind, StmtKind::Item(tokens) if tokens.to_string().starts_with("# [derive"))
        );
        assert!(matches!(stmts[2].kind, StmtKind::Expr(Expr::Struct { .. })));
        for src in [
            "{ unsafe fn f() {} f() }",
            "{ unsafe extern \"C\" { fn f(); } x }",
            "{ pub(crate) const X: u8 = 1; X }",
        ] {
            let stmts = self::stmts(src);
            assert!(matches!(stmts[0].kind, StmtKind::Item(_)), "{src}");
            assert_eq!(stmts.len(), 2, "{src}");
        }
        // Not items: a const block, a static closure and a field named `union`.
        for src in ["{ const { 1 } }", "{ static || 1 }", "{ union.x }"] {
            assert!(
                matches!(self::stmts(src)[0].kind, StmtKind::Expr(_)),
                "{src}"
            );
        }
    }

    #[test]
    fn let_chains() {
        let Expr::If { cond, .. } = p("if let Some(x) = a && b.c() && let Some(y) = d {}") else {
            panic!()
        };
        let Cond::Chain(parts) = cond else { panic!() };
        assert!(matches!(
            parts[..],
            [Cond::Let { .. }, Cond::Expr(_), Cond::Let { .. }]
        ));
        assert_eq!(
            emitted("while let A = b && let C = d {}"),
            "while let A = b && let C = d { }"
        );
        // Without a `let`, `&&` stays an operator, under a `||`.
        let Expr::If { cond, .. } = p("if a && b || c {}") else {
            panic!()
        };
        assert!(
            matches!(cond, Cond::Expr(e) if matches!(*e, Expr::Binary { op: BinOp::OrOr, .. }))
        );
    }

    #[test]
    fn match_arms_with_block_bodies_need_no_comma() {
        let Expr::Match { arms, .. } = p("match x { A => {} B => match y { _ => 1 } C => 2 }")
        else {
            panic!()
        };
        assert_eq!(arms.len(), 3);
        assert!(parse_expr("match x { A => 1 B => 2 }".parse().unwrap()).is_err());
        assert_eq!(
            emitted("match x { A => {} B => {}, C => 2 }"),
            "match x { A => { } B => { } , C => 2 }"
        );
        // The pattern parser stops before a half-open range's `..`, which must not be dropped.
        assert_eq!(emitted("match n { 3.. => b }"), "match n { 3 .. => b }");
    }

    #[test]
    fn if_let_and_else_if() {
        assert!(matches!(p("if x { 1 } else { 2 }"), Expr::If { .. }));
        match p("if let Some(x) = opt { x } else if let Some(y) = other { y } else { 0 }") {
            Expr::If { cond, else_, .. } => {
                assert!(matches!(cond, Cond::Let { .. }));
                assert!(matches!(*else_.unwrap(), Expr::If { .. }));
            }
            other => panic!("unexpected: {other:?}"),
        }
    }

    #[cfg(feature = "pat")]
    #[test]
    fn typed_patterns_in_expressions() {
        use crate::pat::PatKind;

        match p("if let Some(x) = opt { 1 }") {
            Expr::If { cond, .. } => {
                assert!(matches!(
                    cond.pattern().unwrap().kind,
                    PatKind::TupleStruct(_)
                ));
                match &cond {
                    Cond::Let { pat, .. } => assert_eq!(pat.to_string(), "Some (x)"),
                    _ => panic!("expected let condition"),
                }
            }
            other => panic!("unexpected: {other:?}"),
        }
        // The old `=` scan split `..=`; the pattern parser keeps it intact.
        match p("if let 1..=5 = x { 1 }") {
            Expr::If { cond, .. } => {
                assert!(matches!(cond.pattern().unwrap().kind, PatKind::Range(_)));
            }
            other => panic!("unexpected: {other:?}"),
        }
        match p("while let (a, b) = pair { }") {
            Expr::While { cond, .. } => {
                assert!(matches!(cond.pattern().unwrap().kind, PatKind::Tuple(_)));
            }
            other => panic!("unexpected: {other:?}"),
        }
        match p("match x { Some(y) if y > 0 => 1, _ => 2 }") {
            Expr::Match { arms, .. } => {
                assert!(matches!(
                    arms[0].pattern().unwrap().kind,
                    PatKind::TupleStruct(_)
                ));
                assert!(
                    matches!(&arms[0].guard, Some(Cond::Expr(e)) if matches!(**e, Expr::Binary { .. }))
                );
                assert!(matches!(arms[1].pattern().unwrap().kind, PatKind::Wildcard));
            }
            other => panic!("unexpected: {other:?}"),
        }
        match p("for (a, b) in xs { }") {
            ref e @ Expr::For { ref pat, .. } => {
                assert_eq!(pat.to_string(), "(a , b)");
                assert!(matches!(e.for_pattern().unwrap().kind, PatKind::Tuple(_)));
            }
            other => panic!("unexpected: {other:?}"),
        }
        match p("{ let Some(x) = f(); x }") {
            Expr::Block(b) => match &b.stmts[0].kind {
                StmtKind::Let { pat, .. } => {
                    assert_eq!(pat.to_string(), "Some (x)");
                    assert!(matches!(
                        typed_pattern(pat).unwrap().kind,
                        PatKind::TupleStruct(_)
                    ));
                }
                other => panic!("unexpected statement: {other:?}"),
            },
            other => panic!("unexpected: {other:?}"),
        }
        match p("|a, &b| a") {
            e @ Expr::Closure { .. } => {
                let patterns = e.closure_patterns().unwrap();
                assert_eq!(patterns.len(), 2);
                assert!(matches!(patterns[1].kind, PatKind::Ref(_)));
            }
            other => panic!("unexpected: {other:?}"),
        }
        // The type of a parameter is apart from its pattern, and a `|` inside a group is not the end.
        assert_eq!(p("move |x, y: u8| x").closure_patterns().unwrap().len(), 2);
        assert_eq!(
            emitted("|(A | B): T, #[cfg(x)] c| 1"),
            "| (A | B) : T , # [cfg (x)] c | 1"
        );
    }

    #[test]
    fn match_with_and_without_guard() {
        match p("match x { 1 => a, Some(y) if y > 0 => b, _ => c }") {
            Expr::Match { arms, .. } => {
                assert_eq!(arms.len(), 3);
                assert!(arms[0].guard.is_none());
                assert!(arms[1].guard.is_some());
                assert!(matches!(arms[1].body, Expr::Path(_)));
            }
            other => panic!("unexpected: {other:?}"),
        }
        for src in [
            "match x { Some (y) if let Some (z) = f (y) && z > 0 => z , _ => 0 }",
            "match x { y if y == S { a : 1 , } => 1 , _ => 0 }",
        ] {
            assert_eq!(emitted(src), src);
        }
        assert!(parse_expr("match x { y if => 1 }".parse().unwrap()).is_err());
    }

    #[test]
    fn arm_head_boundaries() {
        // A leading `|` stays in the pattern, and the guard starts after the or-pattern.
        let Expr::Match { arms, .. } = p("match x { | A | B if g => 1, _ => 0 }") else {
            panic!()
        };
        assert_eq!(arms[0].pat.to_string(), "| A | B");
        assert!(matches!(&arms[0].guard, Some(Cond::Expr(e)) if matches!(**e, Expr::Path(_))));
        // A block in the guard does not move the pattern boundary.
        let Expr::Match { arms, .. } =
            p("match x { A | B if { if c { 1 } else { 2 } } > 0 => 1, _ => 0 }")
        else {
            panic!()
        };
        assert_eq!(arms[0].pat.to_string(), "A | B");
        assert!(arms[0].guard.is_some());
    }

    #[test]
    fn loops_and_jumps() {
        assert!(matches!(
            p("loop { break; }"),
            Expr::Loop { label: None, .. }
        ));
        assert!(matches!(p("while x < 3 { x += 1; }"), Expr::While { .. }));
        assert!(matches!(
            p("while let Some(x) = it.next() { use(x); }"),
            Expr::While { .. }
        ));
        assert!(matches!(p("for x in items { f(x); }"), Expr::For { .. }));
        assert!(matches!(
            p("'outer: loop { break 'outer; }"),
            Expr::Loop { label: Some(_), .. }
        ));
        assert!(matches!(
            p("'outer: for x in xs { continue 'outer; }"),
            Expr::For { label: Some(_), .. }
        ));
        assert!(matches!(p("'block: { 1 }"), Expr::Labeled { .. }));
        assert!(matches!(p("return"), Expr::Return { expr: None, .. }));
        assert_eq!(emitted("return { 1 }"), "return { 1 }");
        assert_eq!(emitted("loop { break { 1 } }"), "loop { break { 1 } }");
        assert!(parse_expr("return -".parse().unwrap()).is_err());
        assert_eq!(emitted("become f (x) . g ()"), "become f (x) . g ()");
        assert!(parse_expr("become".parse().unwrap()).is_err());
        assert!(matches!(p("try!(f())"), Expr::Macro { .. }));
        assert!(matches!(p("try { f()? }"), Expr::TryBlock { .. }));
        assert!(matches!(
            p("return x + 1"),
            Expr::Return { expr: Some(_), .. }
        ));
        assert!(matches!(
            p("break 'a"),
            Expr::Break {
                label: Some(_),
                expr: None,
                ..
            }
        ));
        assert!(matches!(p("continue"), Expr::Continue { label: None, .. }));
    }

    #[test]
    fn closures_async_try_and_unsafe() {
        assert!(matches!(p("|x| x + 1"), Expr::Closure { .. }));
        assert!(matches!(p("|| 1"), Expr::Closure { params, .. } if params.is_empty()));
        for src in [
            "for < 'a , 'b > async move | x : & 'a u8 | -> & 'b u8 { x }",
            "for < > | | 1",
            "for < # [a] 'a : 'b , 'b > | x : & 'a u8 | x",
        ] {
            assert_eq!(emitted(src), src);
        }
        assert!(matches!(p("for <T as Tr>::A in x {}"), Expr::For { .. }));
        assert_eq!(emitted("| x @ Some (_) | x"), "| x @ Some (_) | x");
        assert!(matches!(
            p("move |x, y: u8| x"),
            Expr::Closure {
                move_span: Some(_),
                ..
            }
        ));
        assert!(matches!(p("async { 1 }"), Expr::Async { .. }));
        assert!(matches!(p("async move { 1 }"), Expr::Async { .. }));
        assert!(matches!(
            p("async move |x| x"),
            Expr::Closure {
                async_span: Some(_),
                move_span: Some(_),
                ..
            }
        ));
        assert!(matches!(p("try { 1? }"), Expr::TryBlock { .. }));
        assert!(matches!(p("unsafe { f() }"), Expr::Unsafe { .. }));
    }

    #[test]
    fn invisible_groups_in_match_arms_are_transparent() {
        // `$p:pat` and `$e:expr` arrive as invisible groups inside the arm.
        let pattern = crate::test_support::invisible("Some(x) | None");
        let body = crate::test_support::invisible("1 + 2");
        let Expr::Match { arms, .. } =
            parse_expr(quote::quote! { match v { #pattern => #body, _ => 0 } }).unwrap()
        else {
            panic!("expected a match")
        };
        assert_eq!(arms.len(), 2);
        assert!(matches!(arms[0].body, Expr::Binary { .. }));
    }
}
