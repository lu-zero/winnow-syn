//! WP4 — blocks, closures and control-flow expressions.
//! Owned by the expression agent; declared from `super::expr`.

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
    crate::pat::parse_pattern(slice.iter().cloned().collect()).ok()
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
            Expr::Closure { params, .. } => params.iter().map(typed_pattern).collect(),
            _ => None,
        }
    }
}

/// Dispatch a leading control-flow token.  `Ok(None)` means "not a control
/// expression", so the operator parser can try its own atoms.
pub(crate) fn parse_control(input: &mut Input<'_>) -> PResult<Option<Expr>> {
    let expr = match input.first() {
        Some(TokenTree::Ident(i)) if i == "if" => parse_if(input)?,
        Some(TokenTree::Ident(i)) if i == "match" => parse_match(input)?,
        Some(TokenTree::Ident(i)) if i == "loop" || i == "while" || i == "for" => {
            parse_loop_kw(input, None)?
        }
        Some(TokenTree::Ident(i)) if i == "return" => parse_return(input)?,
        Some(TokenTree::Ident(i)) if i == "break" => parse_break(input)?,
        Some(TokenTree::Ident(i)) if i == "continue" => parse_continue(input)?,
        Some(TokenTree::Ident(i)) if i == "unsafe" => {
            let span = input[0].span();
            *input = &input[1..];
            Expr::Unsafe {
                span,
                expr: Box::new(Expr::Block(parse_block(input)?)),
            }
        }
        Some(TokenTree::Ident(i)) if i == "try" => {
            let span = input[0].span();
            *input = &input[1..];
            Expr::TryBlock {
                span,
                expr: Box::new(Expr::Block(parse_block(input)?)),
            }
        }
        Some(TokenTree::Ident(i)) if i == "async" => parse_async(input)?,
        Some(TokenTree::Ident(i)) if i == "move" => {
            // Only a `move |...|` closure is an expression here.
            let mut probe = *input;
            let move_span = eat_keyword(&mut probe, "move").unwrap();
            if probe.first().is_some_and(|tt| is_punct(tt, '|')) {
                *input = probe;
                parse_closure(input, None, Some(move_span))?
            } else {
                return Ok(None);
            }
        }
        Some(TokenTree::Punct(p)) if p.as_char() == '|' => parse_closure(input, None, None)?,
        Some(TokenTree::Punct(p)) if p.as_char() == '\'' => {
            let label = parse_label(input)?;
            match input.first() {
                Some(TokenTree::Ident(i)) if i == "loop" || i == "while" || i == "for" => {
                    parse_loop_kw(input, Some(label))?
                }
                Some(TokenTree::Group(g)) if g.delimiter() == Delimiter::Brace => Expr::Labeled {
                    label,
                    expr: Box::new(Expr::Block(parse_block(input)?)),
                },
                _ => {
                    return Err(ErrMode::Backtrack(SpanError::at(
                        &*input,
                        "loop, while, for or block after label",
                    )));
                }
            }
        }
        _ => return Ok(None),
    };
    Ok(Some(expr))
}

/// `'label:` — the colon is part of the label, not of the labelled form.
pub(crate) fn parse_label(input: &mut Input<'_>) -> PResult<Label> {
    if !input.first().is_some_and(|tt| is_punct(tt, '\'')) {
        return Err(ErrMode::Backtrack(SpanError::at(&*input, "label")));
    }
    *input = &input[1..];
    let name = crate::ident(input)?;
    let colon = eat_punct(input, ':')
        .ok_or_else(|| ErrMode::Backtrack(SpanError::at(&*input, "`:` after label")))?;
    Ok(Label { name, colon })
}

/// A bare `'label` (without the colon), used by `break` and `continue`.
fn peek_label_name(input: &Input<'_>) -> Option<(Ident, usize)> {
    if input.len() < 2 || !is_punct(&input[0], '\'') || !matches!(input[1], TokenTree::Ident(_)) {
        return None;
    }
    let TokenTree::Ident(name) = &input[1] else {
        return None;
    };
    Some((name.clone(), 2))
}

/// Split a condition/scrutinee from the `{ ... }` block that follows it.
/// Without this, `if x { .. }` would be read as a struct literal `x { .. }`.
fn split_before_block<'a>(input: &&'a [TokenTree]) -> (&'a [TokenTree], usize) {
    for (n, tt) in input.iter().enumerate() {
        if matches!(tt, TokenTree::Group(g) if g.delimiter() == Delimiter::Brace) {
            return (&input[..n], n);
        }
    }
    (input, input.len())
}

fn parse_condition(input: &mut Input<'_>) -> PResult<Expr> {
    let (tokens, len) = split_before_block(input);
    let value = parse_part(tokens)?;
    *input = &input[len..];
    Ok(value)
}

fn parse_cond(input: &mut Input<'_>) -> PResult<Cond> {
    let mut probe = *input;
    if let Some(let_span) = eat_keyword(&mut probe, "let") {
        #[cfg(feature = "pat")]
        {
            let pattern_start = probe;
            let mut pattern_probe = probe;
            if crate::pat::pat(&mut pattern_probe).is_ok() {
                let pattern_end = pattern_probe;
                let mut after_eq = pattern_probe;
                if eat_punct(&mut after_eq, '=').is_some() {
                    let pat: TokenStream = pattern_start[..pattern_start.len() - pattern_end.len()]
                        .iter()
                        .cloned()
                        .collect();
                    *input = after_eq;
                    return Ok(Cond::Let {
                        pat,
                        expr: Box::new(parse_condition(input)?),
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
            probe = &probe[1..];
        }
        if eat_punct(&mut probe, '=').is_none() {
            return Err(ErrMode::Backtrack(SpanError::at(&probe, "`=` in `if let`")));
        }
        *input = probe;
        Ok(Cond::Let {
            pat,
            expr: Box::new(parse_condition(input)?),
            let_span,
        })
    } else {
        Ok(Cond::Expr(Box::new(parse_condition(input)?)))
    }
}

fn parse_if(input: &mut Input<'_>) -> PResult<Expr> {
    let span = eat_keyword(input, "if").unwrap();
    let cond = parse_cond(input)?;
    let then = parse_block(input)?;
    let else_ = if eat_keyword(input, "else").is_some() {
        if input.first().is_some_and(|tt| is_ident(tt, "if")) {
            Some(Box::new(parse_if(input)?))
        } else {
            Some(Box::new(Expr::Block(parse_block(input)?)))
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

fn parse_match(input: &mut Input<'_>) -> PResult<Expr> {
    let span = eat_keyword(input, "match").unwrap();
    let scrutinee = parse_condition(input)?;
    let (_, inner) = eat_group(input, Delimiter::Brace)?;
    let mut arms = Vec::new();
    for part in split_expr_commas(&inner) {
        if part.is_empty() {
            continue;
        }
        let arm_input: Input<'_> = &part;
        let arrow = (0..part.len().saturating_sub(1))
            .find(|&n| is_punct(&part[n], '=') && is_punct(&part[n + 1], '>'))
            .ok_or_else(|| ErrMode::Backtrack(SpanError::at(&arm_input, "`=>` in match arm")))?;
        let arm_span = part[0].span();
        let (head, body) = (&part[..arrow], &part[arrow + 2..]);
        let mut guard = None;
        let mut guard_span = None;
        let mut pat_end = head.len();
        let mut typed_boundary = false;
        #[cfg(feature = "pat")]
        {
            let mut pattern_probe: Input<'_> = head;
            if pattern_probe.first().is_some_and(|tt| is_punct(tt, '|')) {
                pattern_probe = &pattern_probe[1..];
            }
            if crate::pat::pat(&mut pattern_probe).is_ok() {
                pat_end = head.len() - pattern_probe.len();
                if pattern_probe.is_empty() {
                    typed_boundary = true;
                } else if pattern_probe.first().is_some_and(|tt| is_ident(tt, "if")) {
                    guard_span = Some(pattern_probe[0].span());
                    let guard_tokens = &pattern_probe[1..];
                    if !guard_tokens.is_empty() {
                        guard = Some(parse_part(guard_tokens)?);
                    }
                    typed_boundary = true;
                }
            }
        }
        if !typed_boundary {
            if let Some(n) = head.iter().position(|tt| is_ident(tt, "if")) {
                pat_end = n;
                guard_span = Some(head[n].span());
                let guard_tokens = &head[n + 1..];
                if !guard_tokens.is_empty() {
                    guard = Some(parse_part(guard_tokens)?);
                }
            }
        }
        let pat: TokenStream = head[..pat_end].iter().cloned().collect();
        arms.push(MatchArm {
            pat,
            guard,
            guard_span,
            body: parse_part(body)?,
            span: arm_span,
        });
    }
    Ok(Expr::Match {
        span,
        expr: Box::new(scrutinee),
        arms,
    })
}

fn parse_loop_kw(input: &mut Input<'_>, label: Option<Label>) -> PResult<Expr> {
    let mut probe = *input;
    if let Some(span) = eat_keyword(&mut probe, "loop") {
        *input = probe;
        return Ok(Expr::Loop {
            span,
            label,
            body: parse_block(input)?,
        });
    }
    let mut probe = *input;
    if let Some(span) = eat_keyword(&mut probe, "while") {
        *input = probe;
        let cond = parse_cond(input)?;
        return Ok(Expr::While {
            span,
            label,
            cond,
            body: parse_block(input)?,
        });
    }
    let mut probe = *input;
    if let Some(span) = eat_keyword(&mut probe, "for") {
        *input = probe;
        #[cfg(feature = "pat")]
        {
            let pattern_start = *input;
            let mut pattern_probe = pattern_start;
            if crate::pat::pat(&mut pattern_probe).is_ok() {
                let pattern_end = pattern_probe;
                let mut after_in = pattern_probe;
                if eat_keyword(&mut after_in, "in").is_some() {
                    let pat: TokenStream = pattern_start[..pattern_start.len() - pattern_end.len()]
                        .iter()
                        .cloned()
                        .collect();
                    *input = after_in;
                    return Ok(Expr::For {
                        span,
                        label,
                        pat,
                        expr: Box::new(parse_condition(input)?),
                        body: parse_block(input)?,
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
            *input = &input[1..];
        }
        if eat_keyword(input, "in").is_none() {
            return Err(ErrMode::Backtrack(SpanError::at(
                &*input,
                "`in` in `for` loop",
            )));
        }
        return Ok(Expr::For {
            span,
            label,
            pat,
            expr: Box::new(parse_condition(input)?),
            body: parse_block(input)?,
        });
    }
    Err(ErrMode::Backtrack(SpanError::at(
        &*input,
        "loop, while or for",
    )))
}

/// `return`, with an optional value.  A value is absent at `;`, `,`, `}`-group
/// or end of input.
fn optional_expr(input: &mut Input<'_>) -> PResult<Option<Expr>> {
    if input.is_empty()
        || is_punct(&input[0], ',')
        || is_punct(&input[0], ';')
        || input.first().is_some_and(
            |tt| matches!(tt, TokenTree::Group(g) if g.delimiter() == Delimiter::Brace),
        )
    {
        return Ok(None);
    }
    let mut probe = *input;
    match expr(&mut probe) {
        Ok(value) if probe.len() < input.len() => {
            *input = probe;
            Ok(Some(value))
        }
        _ => Ok(None),
    }
}

fn parse_return(input: &mut Input<'_>) -> PResult<Expr> {
    let span = eat_keyword(input, "return").unwrap();
    Ok(Expr::Return {
        span,
        expr: optional_expr(input)?.map(Box::new),
    })
}

fn parse_break(input: &mut Input<'_>) -> PResult<Expr> {
    let span = eat_keyword(input, "break").unwrap();
    let label = peek_label_name(input).map(|(name, len)| {
        *input = &input[len..];
        name
    });
    Ok(Expr::Break {
        span,
        label,
        expr: optional_expr(input)?.map(Box::new),
    })
}

fn parse_continue(input: &mut Input<'_>) -> PResult<Expr> {
    let span = eat_keyword(input, "continue").unwrap();
    let label = peek_label_name(input).map(|(name, len)| {
        *input = &input[len..];
        name
    });
    Ok(Expr::Continue { span, label })
}

fn parse_async(input: &mut Input<'_>) -> PResult<Expr> {
    let span = eat_keyword(input, "async").unwrap();
    let move_span = eat_keyword(input, "move");
    if input.first().is_some_and(|tt| is_punct(tt, '|')) {
        parse_closure(input, Some(span), move_span)
    } else {
        Ok(Expr::Async {
            span,
            move_span,
            expr: Box::new(Expr::Block(parse_block(input)?)),
        })
    }
}

fn parse_closure(
    input: &mut Input<'_>,
    async_span: Option<Span>,
    move_span: Option<Span>,
) -> PResult<Expr> {
    let span = async_span.or(move_span).unwrap_or_else(|| input[0].span());
    eat_punct(input, '|')
        .ok_or_else(|| ErrMode::Backtrack(SpanError::at(&*input, "`|` to start closure")))?;
    let mut params = Vec::new();
    // `||` has no parameters; the two `|` tokens are adjacent punctuation.
    if eat_punct(input, '|').is_none() {
        let mut raw = Vec::new();
        loop {
            let Some(tt) = input.first() else {
                return Err(ErrMode::Backtrack(SpanError::at(
                    &*input,
                    "`|` to end closure parameters",
                )));
            };
            if is_punct(tt, '|') {
                *input = &input[1..];
                break;
            }
            raw.push(tt.clone());
            *input = &input[1..];
        }
        params = split_commas(&raw)
            .into_iter()
            .map(|tokens| tokens.into_iter().collect())
            .collect();
    }
    let output = crate::ty::return_type(input)?;
    Ok(Expr::Closure {
        span,
        async_span,
        move_span,
        params,
        output,
        body: Box::new(expr(input)?),
    })
}

/// Parse a `{ ... }` group as a block.  Statements are split on top-level
/// semicolons; the last segment without a semicolon is the block's value.
pub(crate) fn parse_block(input: &mut Input<'_>) -> PResult<Block> {
    let (span, inner) = eat_group(input, Delimiter::Brace)?;
    let mut stmts = Vec::new();
    let mut start = 0usize;
    for (n, tt) in inner.iter().enumerate() {
        if is_punct(tt, ';') {
            if n > start {
                stmts.push(parse_stmt(&inner[start..n], true)?);
            }
            start = n + 1;
        }
    }
    if start < inner.len() {
        stmts.push(parse_stmt(&inner[start..], false)?);
    }
    Ok(Block { span, stmts })
}

fn parse_stmt(tokens: &[TokenTree], semi: bool) -> PResult<Stmt> {
    let span = tokens[0].span();
    if is_ident(&tokens[0], "let") {
        #[cfg(feature = "pat")]
        {
            let mut pattern_probe: Input<'_> = &tokens[1..];
            if crate::pat::pat(&mut pattern_probe).is_ok() {
                let pattern_end = pattern_probe;
                let mut after_eq = pattern_probe;
                if eat_punct(&mut after_eq, '=').is_some() {
                    let pat: TokenStream = tokens[1..tokens.len() - pattern_end.len()]
                        .iter()
                        .cloned()
                        .collect();
                    let expr = Some(parse_part(&tokens[tokens.len() - after_eq.len()..])?);
                    return Ok(Stmt {
                        kind: StmtKind::Let { pat, expr },
                        semi,
                        span,
                    });
                }
            }
        }
        let mut end = tokens.len();
        for (n, tt) in tokens.iter().enumerate().skip(1) {
            if is_punct(tt, '=') {
                end = n;
                break;
            }
        }
        let pat: TokenStream = tokens[1..end].iter().cloned().collect();
        let expr = if end < tokens.len() {
            Some(parse_part(&tokens[end + 1..])?)
        } else {
            None
        };
        return Ok(Stmt {
            kind: StmtKind::Let { pat, expr },
            semi,
            span,
        });
    }
    const ITEM_KEYWORDS: &[&str] = &[
        "use",
        "fn",
        "struct",
        "enum",
        "impl",
        "const",
        "static",
        "mod",
        "type",
        "trait",
        "union",
        "extern",
        "macro_rules",
    ];
    if matches!(&tokens[0], TokenTree::Ident(i) if ITEM_KEYWORDS.contains(&i.to_string().as_str()))
    {
        return Ok(Stmt {
            kind: StmtKind::Item(tokens.iter().cloned().collect()),
            semi,
            span,
        });
    }
    Ok(Stmt {
        kind: StmtKind::Expr(parse_part(tokens)?),
        semi,
        span,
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
                assert!(matches!(arms[0].guard, Some(Expr::Binary { .. })));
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
        // Annotated closure parameters keep the raw-token path.
        assert!(p("move |x, y: u8| x").closure_patterns().is_none());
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
}
