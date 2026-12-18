//! Feature `pat`: Rust patterns.
//!
//! The grammar follows the Rust reference's pattern chapter, but keeps the
//! same subset philosophy as the rest of the crate: forms outside the common
//! derive-shaped set are preserved verbatim as [`PatKind::Opaque`] instead of
//! being rejected.  Every node carries the span of its first token, matching
//! the node-level span convention used by `ty` and `expr`.
//!
//! Paths inside patterns are deliberately parsed locally (a `::`-separated
//! list of identifiers) because `path.rs` is still being filled in; the
//! representation is intentionally small so it can be swapped for the shared
//! path type later without changing the rest of this module.

use crate::*;

// Pattern paths reuse the shared path grammar; the full path AST (qualified
// paths, generic args) is harmless here and keeps the path parser single-owned.
pub use crate::path::Path as PatPath;

// ---------------------------------------------------------------------------
// Token helpers (all built on the frozen foundation)
// ---------------------------------------------------------------------------

fn is_punct(tt: &TokenTree, c: char) -> bool {
    matches!(tt, TokenTree::Punct(p) if p.as_char() == c)
}

fn peek_punct(input: &Tokens<'_>, c: char) -> bool {
    input.first().is_some_and(|tt| is_punct(tt, c))
}

fn peek_puncts(input: &Tokens<'_>, cs: &[char]) -> bool {
    input.len() >= cs.len() && cs.iter().enumerate().all(|(i, c)| is_punct(&input[i], *c))
}

fn eat_punct(input: &mut Tokens<'_>, c: char) -> Option<Span> {
    if peek_punct(input, c) {
        let span = input[0].span();
        input.next_token();
        Some(span)
    } else {
        None
    }
}

fn peek_ident(input: &Tokens<'_>, name: &str) -> bool {
    matches!(input.first(), Some(TokenTree::Ident(i)) if i == name)
}

fn first_span(input: &Tokens<'_>) -> Span {
    input
        .first()
        .map(TokenTree::span)
        .unwrap_or_else(Span::call_site)
}

fn err(input: &Tokens<'_>, expected: &'static str) -> SpanError {
    SpanError::at(input, expected)
}

/// Consume raw tokens up to a top-level `,`, `|` or `=>` boundary.  Used for
/// the opaque fallback so a pattern never swallows the arms around it.
fn raw_until_pat_boundary(input: &mut Tokens<'_>) -> TokenStream {
    let mut out = TokenStream::new();
    while let Some(tt) = input.peek_token() {
        if is_punct(tt, ',') || is_punct(tt, '|') || peek_puncts(input, &['=', '>']) {
            break;
        }
        out.extend(std::iter::once(tt.clone()));
        input.next_token();
    }
    out
}

/// Consume a guard expression up to the end of the match arm (`=>`) or a
/// following comma.  The tokens are kept verbatim; interpreting expressions
/// is `expr`'s job.
fn raw_until_arm(input: &mut Tokens<'_>) -> TokenStream {
    let mut out = TokenStream::new();
    while let Some(tt) = input.peek_token() {
        if is_punct(tt, ',') || peek_puncts(input, &['=', '>']) {
            break;
        }
        out.extend(std::iter::once(tt.clone()));
        input.next_token();
    }
    out
}

fn take_group(input: &mut Tokens<'_>, delim: Delimiter) -> Result<Vec<TokenTree>> {
    match input.peek_token() {
        Some(TokenTree::Group(g)) if g.delimiter() == delim => {
            let toks: Vec<TokenTree> = g.stream().into_iter().collect();
            input.next_token();
            Ok(toks)
        }
        _ => Err(err(input, "delimited group")),
    }
}

fn take_any_group(input: &mut Tokens<'_>) -> Result<(Delimiter, TokenStream)> {
    match input.peek_token() {
        Some(TokenTree::Group(g)) => {
            let group = (g.delimiter(), g.stream());
            input.next_token();
            Ok(group)
        }
        _ => Err(err(input, "macro arguments")),
    }
}

// ---------------------------------------------------------------------------
// AST
// ---------------------------------------------------------------------------

/// A pattern node.  `span` covers the first token of the pattern.
///
/// Equality and hashing compare the emitted token text, so spans and source
/// whitespace do not matter.
#[derive(Debug, Clone)]
pub struct Pat {
    pub kind: PatKind,
    pub span: Span,
}

#[derive(Debug, Clone)]
pub enum PatKind {
    /// `_`
    Wildcard,
    /// `..` in a tuple, slice, struct pattern or on its own.
    Rest,
    /// A literal pattern, including `-1` and `true`/`false`.
    Lit(PatLit),
    /// `ident`, `ref ident`, `mut ident`, `ref mut ident`, optional `@ pat`.
    Ident(Binding),
    /// A bare path pattern such as `Foo::Bar`.
    Path(PatPath),
    /// `Foo { field: pat, shorthand, .. }`
    Struct(StructPat),
    /// `Foo(a, b)`
    TupleStruct(TupleStructPat),
    /// `(a, b,)` — a tuple, including the empty tuple `()`.
    Tuple(Vec<Pat>),
    /// `(a)` — parentheses around a single pattern with no trailing comma.
    Grouped(Box<Pat>),
    /// `pat: ty`, syn's `PatType`.
    Type(TypePat),
    /// `[a, b, ..]`
    Slice(Vec<Pat>),
    /// `&`, `&&`, optionally `mut`.
    Ref(RefPat),
    /// `A | B | C`, or `| A | B` with a leading `|`, which can have a single case.
    Or {
        /// The leading `|`.
        leading: Option<Span>,
        cases: Vec<Pat>,
    },
    /// `a..=b`
    Range(RangePat),
    /// `path!(...)`
    Macro(MacroPat),
    /// Anything outside the subset, with its tokens preserved.
    Opaque(TokenStream),
}

#[derive(Debug, Clone)]
pub enum PatLit {
    /// A literal token: integer, float, char, string, byte or byte string.
    Token(Literal),
    /// `true` / `false` (keyword literals in pattern position).
    Bool(bool),
    /// A negative literal; the `Span` is the minus sign.
    Negative(Box<PatLit>, Span),
}

impl PatLit {
    pub fn span(&self) -> Span {
        match self {
            PatLit::Token(lit) => lit.span(),
            PatLit::Negative(_, minus) => *minus,
            // `true`/`false` are identifiers; their span is carried by the
            // enclosing `Pat::span`.
            PatLit::Bool(_) => Span::call_site(),
        }
    }
}

/// An identifier pattern with its `ref`/`mut` modifiers and `@` subpattern.
///
/// Each modifier is stored twice: `by_ref == ref_span.is_some()` and
/// `mutable == mut_span.is_some()`.
#[derive(Debug, Clone)]
pub struct Binding {
    pub by_ref: bool,
    pub ref_span: Option<Span>,
    pub mutable: bool,
    pub mut_span: Option<Span>,
    pub ident: Ident,
    pub subpat: Option<Box<Pat>>,
    pub span: Span,
}

/// `&`/`&&` with an optional `mut`, where `mutable == mut_span.is_some()`.
#[derive(Debug, Clone)]
pub struct RefPat {
    pub amp_count: usize,
    pub amp_span: Span,
    pub mutable: bool,
    pub mut_span: Option<Span>,
    pub pat: Box<Pat>,
    pub span: Span,
}

#[derive(Debug, Clone)]
pub struct StructPat {
    pub path: PatPath,
    pub fields: Vec<FieldPat>,
    pub rest: Option<Span>,
    pub span: Span,
}

/// A field of a struct pattern, with its attributes: `#[cfg(x)] ref name`.
#[derive(Debug, Clone)]
pub struct FieldPat {
    pub attrs: Vec<crate::attrs::Attribute>,
    pub kind: FieldPatKind,
}

#[derive(Debug, Clone)]
pub enum FieldPatKind {
    /// `ident: pattern`, or `0: pattern`.
    Field {
        member: crate::expr::Member,
        colon: Span,
        pat: Pat,
        span: Span,
    },
    /// `ident`, `ref ident`, `mut ident` or `ref mut ident`.
    Shorthand(Binding),
}

#[derive(Debug, Clone)]
pub struct TupleStructPat {
    pub path: PatPath,
    pub fields: Vec<Pat>,
    pub span: Span,
}

/// A pattern with a type, `pat: ty`: syn's `PatType`.
#[derive(Debug, Clone)]
pub struct TypePat {
    /// The pattern.
    pub pat: Box<Pat>,
    /// The `:`.
    pub colon: Span,
    /// The type.
    pub ty: Box<crate::ty::Type>,
}

#[derive(Debug, Clone)]
pub struct RangePat {
    /// `None` in `..=b`.
    pub start: Option<Box<Pat>>,
    /// `..` or `..=`; the old `...` is read as `..=`.
    pub op: crate::expr::RangeOp,
    pub dots_span: Span,
    /// `None` in `a..`.
    pub end: Option<Box<Pat>>,
    pub span: Span,
}

#[derive(Debug, Clone)]
pub struct MacroPat {
    pub path: PatPath,
    pub bang: Span,
    pub delimiter: Delimiter,
    pub args: TokenStream,
    pub span: Span,
}

/// The `if <expr>` part of a guarded pattern (match arm / `if let`).
#[derive(Debug, Clone)]
pub struct Guard {
    pub if_span: Span,
    pub expr: TokenStream,
    pub span: Span,
}

/// A pattern together with an optional guard.
#[derive(Debug, Clone)]
pub struct PatWithGuard {
    pub pat: Pat,
    pub guard: Option<Guard>,
    pub span: Span,
}

// ---------------------------------------------------------------------------
// AST helpers
// ---------------------------------------------------------------------------

impl Pat {
    pub fn span(&self) -> Span {
        self.span
    }

    /// Every identifier mentioned in the pattern, in source order.  Mirrors
    /// `Type::idents()` so the derive layer can use the same bound analysis.
    pub fn idents(&self) -> Vec<Ident> {
        let mut out = Vec::new();
        self.collect_idents(&mut out);
        out
    }

    /// Only the identifiers *bound* by the pattern (identifier patterns and
    /// struct shorthands), in source order.
    pub fn bindings(&self) -> Vec<Ident> {
        let mut out = Vec::new();
        self.collect_bindings(&mut out);
        out
    }

    fn collect_idents(&self, out: &mut Vec<Ident>) {
        match &self.kind {
            PatKind::Wildcard | PatKind::Rest | PatKind::Lit(_) => {}
            PatKind::Ident(b) => {
                out.push(b.ident.clone());
                if let Some(sub) = &b.subpat {
                    sub.collect_idents(out);
                }
            }
            PatKind::Path(p) => collect_path_idents(p, out),
            PatKind::Struct(s) => {
                collect_path_idents(&s.path, out);
                for field in &s.fields {
                    match &field.kind {
                        FieldPatKind::Field { member, pat, .. } => {
                            out.extend(member.as_ident().cloned());
                            pat.collect_idents(out);
                        }
                        FieldPatKind::Shorthand(b) => {
                            out.push(b.ident.clone());
                            if let Some(sub) = &b.subpat {
                                sub.collect_idents(out);
                            }
                        }
                    }
                }
            }
            PatKind::TupleStruct(t) => {
                collect_path_idents(&t.path, out);
                for p in &t.fields {
                    p.collect_idents(out);
                }
            }
            PatKind::Tuple(pats) | PatKind::Slice(pats) | PatKind::Or { cases: pats, .. } => {
                for p in pats {
                    p.collect_idents(out);
                }
            }
            PatKind::Grouped(p) | PatKind::Ref(RefPat { pat: p, .. }) => p.collect_idents(out),
            PatKind::Type(t) => {
                t.pat.collect_idents(out);
                out.extend(t.ty.idents());
            }
            PatKind::Range(r) => {
                for bound in r.start.iter().chain(&r.end) {
                    bound.collect_idents(out);
                }
            }
            PatKind::Macro(m) => {
                collect_path_idents(&m.path, out);
                collect_stream_idents(&m.args, out);
            }
            PatKind::Opaque(ts) => collect_stream_idents(ts, out),
        }
    }

    fn collect_bindings(&self, out: &mut Vec<Ident>) {
        match &self.kind {
            PatKind::Ident(b) => {
                out.push(b.ident.clone());
                if let Some(sub) = &b.subpat {
                    sub.collect_bindings(out);
                }
            }
            PatKind::Struct(s) => {
                for field in &s.fields {
                    match &field.kind {
                        FieldPatKind::Field { pat, .. } => pat.collect_bindings(out),
                        FieldPatKind::Shorthand(b) => {
                            out.push(b.ident.clone());
                            if let Some(sub) = &b.subpat {
                                sub.collect_bindings(out);
                            }
                        }
                    }
                }
            }
            PatKind::TupleStruct(t) => {
                for p in &t.fields {
                    p.collect_bindings(out);
                }
            }
            PatKind::Tuple(t) | PatKind::Slice(t) | PatKind::Or { cases: t, .. } => {
                for p in t {
                    p.collect_bindings(out);
                }
            }
            PatKind::Grouped(p) | PatKind::Ref(RefPat { pat: p, .. }) => p.collect_bindings(out),
            PatKind::Type(t) => t.pat.collect_bindings(out),
            PatKind::Range(r) => {
                for bound in r.start.iter().chain(&r.end) {
                    bound.collect_bindings(out);
                }
            }
            PatKind::Wildcard
            | PatKind::Rest
            | PatKind::Lit(_)
            | PatKind::Path(_)
            | PatKind::Macro(_)
            | PatKind::Opaque(_) => {}
        }
    }
}

fn collect_stream_idents(ts: &TokenStream, out: &mut Vec<Ident>) {
    for tt in ts.clone() {
        if let TokenTree::Ident(i) = tt {
            out.push(i);
        }
    }
}

fn collect_path_idents(path: &PatPath, out: &mut Vec<Ident>) {
    path.collect_idents(out);
}

impl FieldPat {
    pub fn span(&self) -> Span {
        if let Some(attr) = self.attrs.first() {
            return attr.span();
        }
        match &self.kind {
            FieldPatKind::Field { span, .. } => *span,
            FieldPatKind::Shorthand(b) => b.span,
        }
    }
}

impl Guard {
    /// Interpret the guard tokens with the shared expression grammar when
    /// they form a supported expression; otherwise return `None`.  The raw
    /// tokens stay available in [`Guard::expr`] for verbatim emission.
    pub fn parsed_expr(&self) -> Option<crate::expr::Expr> {
        crate::expr::parse_expr(self.expr.clone()).ok()
    }
}

impl PatWithGuard {
    pub fn span(&self) -> Span {
        self.span
    }

    pub fn idents(&self) -> Vec<Ident> {
        self.pat.idents()
    }

    pub fn bindings(&self) -> Vec<Ident> {
        self.pat.bindings()
    }
}

// ---------------------------------------------------------------------------
// Parsing entry points
// ---------------------------------------------------------------------------

/// Parse a single pattern, including top-level `|` alternatives.
pub fn pat(input: &mut Input<'_>) -> Result<Pat> {
    crate::tokens::borrowed(input, pat_tokens)
}

pub(crate) fn pat_tokens(input: &mut Tokens<'_>) -> Result<Pat> {
    pat_with(input, pat_alt_tokens)
}

/// A pattern without the `: Type` that may follow it: a `let` or a parameter
/// keeps the type in its own field.
pub(crate) fn pat_without_type_tokens(input: &mut Tokens<'_>) -> Result<Pat> {
    pat_with(input, pat_alt_without_type_tokens)
}

fn pat_with(
    input: &mut Tokens<'_>,
    mut alt: impl FnMut(&mut Tokens<'_>) -> Result<Pat>,
) -> Result<Pat> {
    let leading = peek_punct(input, '|').then(|| first_span(input));
    if leading.is_some() {
        input.next_token();
    }
    let mut cases = vec![alt(input)?];
    while peek_punct(input, '|') {
        input.next_token();
        cases.push(alt(input)?);
    }
    if leading.is_none() && cases.len() == 1 {
        return Ok(cases.remove(0));
    }
    let span = cases[0].span;
    Ok(Pat {
        kind: PatKind::Or { leading, cases },
        span,
    })
}

/// Parse a whole `TokenStream` as one pattern.
pub fn parse_pattern(tokens: TokenStream) -> Result<Pat> {
    crate::parse_stream_tokens(tokens, pat_tokens)
}

/// Parse a pattern followed by an optional `if` guard (match arms, `if let`).
pub fn pat_with_guard(input: &mut Input<'_>) -> Result<PatWithGuard> {
    crate::tokens::borrowed(input, pat_with_guard_tokens)
}

fn pat_with_guard_tokens(input: &mut Tokens<'_>) -> Result<PatWithGuard> {
    let span = first_span(input);
    let pattern = pat_tokens(input)?;
    let guard = if peek_ident(input, "if") {
        let if_span = first_span(input);
        input.next_token();
        let expr = raw_until_arm(input);
        Some(Guard {
            if_span,
            span: expr
                .clone()
                .into_iter()
                .next()
                .map(|tt| tt.span())
                .unwrap_or(if_span),
            expr,
        })
    } else {
        None
    };
    Ok(PatWithGuard {
        pat: pattern,
        guard,
        span,
    })
}

/// Parse a whole `TokenStream` as a pattern with an optional guard.
pub fn parse_pattern_with_guard(tokens: TokenStream) -> Result<PatWithGuard> {
    crate::parse_stream_tokens(tokens, pat_with_guard_tokens)
}

// ---------------------------------------------------------------------------
// Core grammar
// ---------------------------------------------------------------------------

pub(crate) fn pat_alt_tokens(input: &mut Tokens<'_>) -> Result<Pat> {
    let pattern = pat_alt_without_type_tokens(input)?;
    maybe_type(input, pattern)
}

/// One alternative, without the `: Type` that may follow it.
pub(crate) fn pat_alt_without_type_tokens(input: &mut Tokens<'_>) -> Result<Pat> {
    let pattern = pat_no_top_alt(input)?;
    maybe_range(input, pattern)
}

/// The `: Type` after a pattern, syn's `PatType`.
fn maybe_type(input: &mut Tokens<'_>, pattern: Pat) -> Result<Pat> {
    let colon = match input.first() {
        Some(TokenTree::Punct(p)) if p.as_char() == ':' => p.span(),
        _ => return Ok(pattern),
    };
    // `::` is a path separator, not a type ascription.
    if matches!(input.get(1), Some(TokenTree::Punct(p)) if p.as_char() == ':') {
        return Ok(pattern);
    }
    input.next_token();
    let ty = crate::ty::ty_tokens(input)?;
    let span = pattern.span;
    Ok(Pat {
        kind: PatKind::Type(TypePat {
            pat: Box::new(pattern),
            colon,
            ty: Box::new(ty),
        }),
        span,
    })
}

fn pat_no_top_alt(input: &mut Tokens<'_>) -> Result<Pat> {
    let span = first_span(input);
    match input.peek_token() {
        None => Err(err(input, "pattern")),
        Some(TokenTree::Ident(i)) if i == "_" => {
            input.next_token();
            Ok(Pat {
                kind: PatKind::Wildcard,
                span,
            })
        }
        Some(TokenTree::Ident(i)) if i == "true" || i == "false" => {
            let value = i == "true";
            input.next_token();
            Ok(Pat {
                kind: PatKind::Lit(PatLit::Bool(value)),
                span,
            })
        }
        Some(TokenTree::Ident(i)) if i == "ref" || i == "mut" => binding_pat(input),
        Some(TokenTree::Ident(i)) if i == "Self" || i == "self" || i == "crate" || i == "super" => {
            path_like_pat(input)
        }
        Some(TokenTree::Ident(_)) => ident_pat(input),
        Some(TokenTree::Literal(_)) => literal_pat(input),
        Some(TokenTree::Punct(p)) if p.as_char() == '-' => literal_pat(input),
        Some(TokenTree::Punct(p)) if p.as_char() == '&' => ref_pat(input),
        Some(TokenTree::Punct(p)) if p.as_char() == '.' => {
            if peek_puncts(input, &['.', '.', '=']) {
                let dots_span = span;
                input.next_slice(3);
                let end = range_bound(input)?;
                Ok(Pat {
                    kind: PatKind::Range(RangePat {
                        start: None,
                        op: crate::expr::RangeOp::Inclusive,
                        dots_span,
                        end: Some(Box::new(end)),
                        span,
                    }),
                    span,
                })
            } else if peek_puncts(input, &['.', '.']) {
                input.next_slice(2);
                if !range_end_follows(input) {
                    return Ok(Pat {
                        kind: PatKind::Rest,
                        span,
                    });
                }
                let end = range_bound(input)?;
                Ok(Pat {
                    kind: PatKind::Range(RangePat {
                        start: None,
                        op: crate::expr::RangeOp::HalfOpen,
                        dots_span: span,
                        end: Some(Box::new(end)),
                        span,
                    }),
                    span,
                })
            } else {
                Err(err(input, "`..`"))
            }
        }
        Some(TokenTree::Punct(p)) if p.as_char() == '<' => path_like_pat(input),
        Some(TokenTree::Punct(p)) if p.as_char() == ':' => {
            if peek_puncts(input, &[':', ':']) {
                path_like_pat(input)
            } else {
                Err(err(input, "pattern"))
            }
        }
        Some(TokenTree::Group(g)) if g.delimiter() == Delimiter::Parenthesis => {
            tuple_or_group_pat(input, span)
        }
        Some(TokenTree::Group(g)) if g.delimiter() == Delimiter::Bracket => slice_pat(input, span),
        Some(_) => {
            let ts = raw_until_pat_boundary(input);
            Ok(Pat {
                kind: PatKind::Opaque(ts),
                span,
            })
        }
    }
}

fn literal_pat(input: &mut Tokens<'_>) -> Result<Pat> {
    let save = input.clone();
    let span = first_span(input);
    let minus = eat_punct(input, '-');
    let lit = match crate::tokens::literal(input).cloned() {
        Ok(l) => l,
        Err(e) => {
            *input = save;
            return Err(e);
        }
    };
    let lit = PatLit::Token(lit);
    let lit = match minus {
        Some(m) => PatLit::Negative(Box::new(lit), m),
        None => lit,
    };
    Ok(Pat {
        kind: PatKind::Lit(lit),
        span,
    })
}

/// A plain identifier is a binding unless it starts a path, macro call,
/// tuple-struct or struct pattern.
fn ident_pat(input: &mut Tokens<'_>) -> Result<Pat> {
    let save = input.clone();
    let _first = crate::tokens::ident(input)?;
    let path_like = peek_puncts(input, &[':', ':'])
        || peek_punct(input, '!')
        || matches!(
            input.first(),
            Some(TokenTree::Group(g))
                if matches!(g.delimiter(), Delimiter::Parenthesis | Delimiter::Brace)
        );
    *input = save;
    if path_like {
        path_like_pat(input)
    } else {
        binding_pat(input)
    }
}

fn binding_pat(input: &mut Tokens<'_>) -> Result<Pat> {
    let save = input.clone();
    let span = first_span(input);
    let ref_span = if peek_ident(input, "ref") {
        let s = first_span(input);
        input.next_token();
        Some(s)
    } else {
        None
    };
    let mut_span = if peek_ident(input, "mut") {
        let s = first_span(input);
        input.next_token();
        Some(s)
    } else {
        None
    };
    let ident = match crate::tokens::ident(input) {
        Ok(i) => i.clone(),
        Err(e) => {
            *input = save;
            return Err(e);
        }
    };
    // `x @ pattern` binds `x` to the whole subpattern (or-patterns included).
    // `x @ A | B` is `(x @ A) | B`.
    let subpat = if eat_punct(input, '@').is_some() {
        match pat_alt_without_type_tokens(input) {
            Ok(p) => Some(Box::new(p)),
            Err(e) => {
                *input = save;
                return Err(e);
            }
        }
    } else {
        None
    };
    let binding = Binding {
        by_ref: ref_span.is_some(),
        ref_span,
        mutable: mut_span.is_some(),
        mut_span,
        ident,
        subpat,
        span,
    };
    debug_assert_eq!(binding.by_ref, binding.ref_span.is_some());
    debug_assert_eq!(binding.mutable, binding.mut_span.is_some());
    Ok(Pat {
        kind: PatKind::Ident(binding),
        span,
    })
}

fn ref_pat(input: &mut Tokens<'_>) -> Result<Pat> {
    let save = input.clone();
    let span = first_span(input);
    let mut amp_count = 0usize;
    let mut amp_span = span;
    while peek_punct(input, '&') {
        if amp_count == 0 {
            amp_span = first_span(input);
        }
        amp_count += 1;
        input.next_token();
    }
    let mut_span = if peek_ident(input, "mut") {
        let s = first_span(input);
        input.next_token();
        Some(s)
    } else {
        None
    };
    let inner = match pat_no_top_alt(input) {
        Ok(p) => p,
        Err(e) => {
            *input = save;
            return Err(e);
        }
    };
    let ref_pat = RefPat {
        amp_count,
        amp_span,
        mutable: mut_span.is_some(),
        mut_span,
        pat: Box::new(inner),
        span,
    };
    debug_assert_eq!(ref_pat.mutable, ref_pat.mut_span.is_some());
    Ok(Pat {
        kind: PatKind::Ref(ref_pat),
        span,
    })
}

fn pat_path(input: &mut Tokens<'_>) -> Result<PatPath> {
    crate::path::expr_path_tokens(input)
}

/// An identifier followed by `::`, `!`, `(...)` or `{...}`, or a leading `::`.
fn path_like_pat(input: &mut Tokens<'_>) -> Result<Pat> {
    let save = input.clone();
    let span = first_span(input);
    let path = match pat_path(input) {
        Ok(p) => p,
        Err(e) => {
            *input = save;
            return Err(e);
        }
    };
    if peek_punct(input, '!') {
        let bang = first_span(input);
        input.next_token();
        let (delimiter, args) = match take_any_group(input) {
            Ok(a) => a,
            Err(e) => {
                *input = save;
                return Err(e);
            }
        };
        return Ok(Pat {
            kind: PatKind::Macro(MacroPat {
                path,
                bang,
                delimiter,
                args,
                span,
            }),
            span,
        });
    }
    match input.peek_token() {
        Some(TokenTree::Group(g)) if g.delimiter() == Delimiter::Parenthesis => {
            let toks = match take_group(input, Delimiter::Parenthesis) {
                Ok(t) => t,
                Err(e) => {
                    *input = save;
                    return Err(e);
                }
            };
            let fields = match parse_comma_pats(&toks, "tuple struct field") {
                Ok(f) => f,
                Err(e) => {
                    *input = save;
                    return Err(e);
                }
            };
            Ok(Pat {
                kind: PatKind::TupleStruct(TupleStructPat { path, fields, span }),
                span,
            })
        }
        Some(TokenTree::Group(g)) if g.delimiter() == Delimiter::Brace => {
            let toks = match take_group(input, Delimiter::Brace) {
                Ok(t) => crate::flatten_invisible_owned(t),
                Err(e) => {
                    *input = save;
                    return Err(e);
                }
            };
            match parse_struct_body(&toks, path, span) {
                Ok(p) => Ok(p),
                Err(e) => {
                    *input = save;
                    Err(e)
                }
            }
        }
        _ => Ok(Pat {
            kind: PatKind::Path(path),
            span,
        }),
    }
}

fn tuple_or_group_pat(input: &mut Tokens<'_>, span: Span) -> Result<Pat> {
    let toks = take_group(input, Delimiter::Parenthesis)?;
    let parts = comma_ranges(&toks);
    let trailing = parts.last().is_some_and(|p| p.start >= p.end);
    let pats = parse_comma_pats(&toks, "pattern")?;
    // `(a)` is a grouped pattern; `(a,)` and `(..)` are tuples.
    if pats.len() == 1 && !trailing && !matches!(pats[0].kind, PatKind::Rest) {
        Ok(Pat {
            kind: PatKind::Grouped(Box::new(pats.into_iter().next().unwrap())),
            span,
        })
    } else {
        Ok(Pat {
            kind: PatKind::Tuple(pats),
            span,
        })
    }
}

fn slice_pat(input: &mut Tokens<'_>, span: Span) -> Result<Pat> {
    let toks = take_group(input, Delimiter::Bracket)?;
    let pats = parse_comma_pats(&toks, "slice element")?;
    Ok(Pat {
        kind: PatKind::Slice(pats),
        span,
    })
}

/// One comma-separated part, already spliced, parsed to its end.
fn parse_part<T>(
    part: &[TokenTree],
    parser: impl FnOnce(&mut Tokens<'_>) -> Result<T>,
) -> Result<T> {
    let mut input = Tokens::new(part);
    let out = parser(&mut input)?;
    if input.is_empty() {
        Ok(out)
    } else {
        Err(SpanError::at(&input, "end of input"))
    }
}

fn parse_comma_pats(tokens: &[TokenTree], what: &'static str) -> Result<Vec<Pat>> {
    let parts = comma_ranges(tokens);
    let mut out = Vec::new();
    for (i, range) in parts.iter().enumerate() {
        let part = &tokens[range.clone()];
        if part.is_empty() {
            if i + 1 == parts.len() {
                continue; // trailing comma
            }
            return Err(err(&Tokens::new(part), what));
        }
        out.push(parse_part(part, pat_tokens)?);
    }
    Ok(out)
}

fn is_rest_tokens(tokens: &[TokenTree]) -> bool {
    tokens.len() == 2 && is_punct(&tokens[0], '.') && is_punct(&tokens[1], '.')
}

fn parse_struct_body(tokens: &[TokenTree], path: PatPath, span: Span) -> Result<Pat> {
    let parts = comma_ranges(tokens);
    let mut fields = Vec::new();
    let mut rest = None;
    for (i, range) in parts.iter().enumerate() {
        let part = &tokens[range.clone()];
        if part.is_empty() {
            if i + 1 == parts.len() {
                continue;
            }
            return Err(err(&Tokens::new(part), "struct field"));
        }
        if is_rest_tokens(part) {
            rest = Some(part[0].span());
            continue;
        }
        fields.push(parse_part(part, struct_field)?);
    }
    Ok(Pat {
        kind: PatKind::Struct(StructPat {
            path,
            fields,
            rest,
            span,
        }),
        span,
    })
}

fn struct_field(input: &mut Tokens<'_>) -> Result<FieldPat> {
    let attrs = crate::attrs::any_attributes_tokens(input)?;
    let kind = field_kind(input)?;
    Ok(FieldPat { attrs, kind })
}

fn field_kind(input: &mut Tokens<'_>) -> Result<FieldPatKind> {
    let save = input.clone();
    let span = first_span(input);
    let ref_span = if peek_ident(input, "ref") {
        let s = first_span(input);
        input.next_token();
        Some(s)
    } else {
        None
    };
    let mut_span = if peek_ident(input, "mut") {
        let s = first_span(input);
        input.next_token();
        Some(s)
    } else {
        None
    };
    let member = match crate::expr::field_member_tokens(input) {
        Ok(m) => m,
        Err(e) => {
            *input = save;
            return Err(e);
        }
    };
    let colon = first_span(input);
    if eat_punct(input, ':').is_some() {
        if ref_span.is_some() || mut_span.is_some() {
            *input = save;
            return Err(SpanError::new(colon, "`,` after a `ref` or `mut` binding"));
        }
        let sub = match pat_tokens(input) {
            Ok(p) => p,
            Err(e) => {
                *input = save;
                return Err(e);
            }
        };
        Ok(FieldPatKind::Field {
            member,
            colon,
            pat: sub,
            span,
        })
    } else {
        let crate::expr::Member::Named(ident) = member else {
            *input = save;
            return Err(err(input, "`:`"));
        };
        let binding = Binding {
            by_ref: ref_span.is_some(),
            ref_span,
            mutable: mut_span.is_some(),
            mut_span,
            ident,
            subpat: None,
            span,
        };
        debug_assert_eq!(binding.by_ref, binding.ref_span.is_some());
        debug_assert_eq!(binding.mutable, binding.mut_span.is_some());
        Ok(FieldPatKind::Shorthand(binding))
    }
}

/// Whether a range bound follows `..`: `a..` and `..` have none before a `,`, `|`, `)`, `=>` or `if`.
fn range_end_follows(input: &Tokens<'_>) -> bool {
    match input.first() {
        Some(TokenTree::Literal(_)) => true,
        Some(TokenTree::Punct(p)) => p.as_char() == '-' || p.as_char() == ':',
        Some(TokenTree::Ident(i)) => i != "if",
        _ => false,
    }
}

fn maybe_range(input: &mut Tokens<'_>, pattern: Pat) -> Result<Pat> {
    let (op, len) = if peek_puncts(input, &['.', '.', '=']) || peek_puncts(input, &['.', '.', '.'])
    {
        (crate::expr::RangeOp::Inclusive, 3)
    } else if peek_puncts(input, &['.', '.']) {
        (crate::expr::RangeOp::HalfOpen, 2)
    } else {
        return Ok(pattern);
    };
    let dots_span = first_span(input);
    input.next_slice(len);
    let span = pattern.span;
    let start = match pattern.kind {
        PatKind::Lit(_) | PatKind::Path(_) => pattern,
        // A bare identifier used as a range bound is a const path, not a
        // binding: `MIN..=MAX`.
        PatKind::Ident(b) if b.subpat.is_none() && !b.by_ref && !b.mutable => {
            let s = b.span;
            Pat {
                kind: PatKind::Path(PatPath::ident(b.ident)),
                span: s,
            }
        }
        _ => return Err(err(input, "range bound")),
    };
    let end = match (range_end_follows(input), op) {
        (true, _) => Some(Box::new(range_bound(input)?)),
        (false, crate::expr::RangeOp::HalfOpen) => None,
        (false, crate::expr::RangeOp::Inclusive) => return Err(err(input, "range bound")),
    };
    Ok(Pat {
        kind: PatKind::Range(RangePat {
            start: Some(Box::new(start)),
            op,
            dots_span,
            end,
            span,
        }),
        span,
    })
}

fn range_bound(input: &mut Tokens<'_>) -> Result<Pat> {
    match input.peek_token() {
        Some(TokenTree::Literal(_)) => literal_pat(input),
        Some(TokenTree::Punct(p)) if p.as_char() == '-' => literal_pat(input),
        Some(TokenTree::Ident(i)) if i == "true" || i == "false" => {
            let span = first_span(input);
            let value = i == "true";
            input.next_token();
            Ok(Pat {
                kind: PatKind::Lit(PatLit::Bool(value)),
                span,
            })
        }
        Some(TokenTree::Ident(_)) => {
            let path = pat_path(input)?;
            let span = path.span();
            Ok(Pat {
                span,
                kind: PatKind::Path(path),
            })
        }
        Some(TokenTree::Punct(p)) if p.as_char() == ':' => {
            let path = pat_path(input)?;
            let span = path.span();
            Ok(Pat {
                span,
                kind: PatKind::Path(path),
            })
        }
        _ => Err(err(input, "range bound")),
    }
}

// ---------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;

    fn p(src: &str) -> Pat {
        parse_pattern(src.parse().unwrap()).unwrap()
    }

    fn names(idents: Vec<Ident>) -> Vec<String> {
        idents.into_iter().map(|i| i.to_string()).collect()
    }

    #[test]
    fn wildcard_and_rest() {
        assert!(matches!(p("_").kind, PatKind::Wildcard));
        assert!(matches!(p("..").kind, PatKind::Rest));
        match p("(a, .., b)").kind {
            PatKind::Tuple(pats) => {
                assert_eq!(pats.len(), 3);
                assert!(matches!(pats[1].kind, PatKind::Rest));
            }
            other => panic!("expected tuple, got {:?}", other),
        }
        match p("[..]").kind {
            PatKind::Slice(pats) => assert!(matches!(pats[0].kind, PatKind::Rest)),
            other => panic!("expected slice, got {:?}", other),
        }
    }

    #[test]
    fn literal_patterns() {
        assert!(matches!(p("42").kind, PatKind::Lit(PatLit::Token(_))));
        assert!(matches!(p("\"hi\"").kind, PatKind::Lit(PatLit::Token(_))));
        assert!(matches!(p("'c'").kind, PatKind::Lit(PatLit::Token(_))));
        assert!(matches!(p("true").kind, PatKind::Lit(PatLit::Bool(true))));
        assert!(matches!(p("false").kind, PatKind::Lit(PatLit::Bool(false))));
        match p("-7").kind {
            PatKind::Lit(PatLit::Negative(inner, _)) => {
                assert!(matches!(*inner, PatLit::Token(_)));
            }
            other => panic!("expected negative literal, got {:?}", other),
        }
    }

    #[test]
    fn bindings_with_ref_mut_and_at() {
        match p("x").kind {
            PatKind::Ident(b) => {
                assert_eq!(b.ident, "x");
                assert!(!b.by_ref && !b.mutable && b.subpat.is_none());
            }
            other => panic!("expected binding, got {:?}", other),
        }
        match p("ref y").kind {
            PatKind::Ident(b) => assert!(b.by_ref && !b.mutable),
            other => panic!("expected binding, got {:?}", other),
        }
        match p("mut z").kind {
            PatKind::Ident(b) => assert!(!b.by_ref && b.mutable),
            other => panic!("expected binding, got {:?}", other),
        }
        match p("ref mut w").kind {
            PatKind::Ident(b) => assert!(b.by_ref && b.mutable),
            other => panic!("expected binding, got {:?}", other),
        }
        match p("all @ Some(v)").kind {
            PatKind::Ident(b) => {
                assert_eq!(b.ident, "all");
                assert!(matches!(
                    b.subpat.as_deref().unwrap().kind,
                    PatKind::TupleStruct(_)
                ));
            }
            other => panic!("expected @ binding, got {:?}", other),
        }
        assert_eq!(names(p("ref mut x @ (a, b)").bindings()), ["x", "a", "b"]);
    }

    #[test]
    fn path_patterns() {
        match p("Foo::Bar").kind {
            PatKind::Path(path) => {
                assert_eq!(path.segments.len(), 2);
                assert_eq!(path.segments[0].ident, "Foo");
                assert_eq!(path.segments[1].ident, "Bar");
            }
            other => panic!("expected path, got {:?}", other),
        }
        match p("::root::Value").kind {
            PatKind::Path(path) => {
                assert!(path.leading_colon);
                assert_eq!(path.segments.len(), 2);
            }
            other => panic!("expected path, got {:?}", other),
        }
    }

    #[test]
    fn struct_patterns() {
        match p("Foo { x, ref mut y, z: 1, .. }").kind {
            PatKind::Struct(s) => {
                assert_eq!(s.path.segments[0].ident, "Foo");
                assert_eq!(s.fields.len(), 3);
                assert!(matches!(&s.fields[0].kind, FieldPatKind::Shorthand(b) if b.ident == "x"));
                assert!(matches!(
                    &s.fields[1].kind,
                    FieldPatKind::Shorthand(b) if b.ident == "y" && b.by_ref && b.mutable
                ));
                assert!(matches!(
                    &s.fields[2].kind,
                    FieldPatKind::Field { member, .. } if member.as_ident().is_some_and(|i| i == "z")
                ));
                assert!(s.rest.is_some());
            }
            other => panic!("expected struct pattern, got {:?}", other),
        }
        match p("Point { x: a, y: b }").kind {
            PatKind::Struct(s) => {
                assert_eq!(s.fields.len(), 2);
                assert!(s.rest.is_none());
            }
            other => panic!("expected struct pattern, got {:?}", other),
        }
        match p("Empty {}").kind {
            PatKind::Struct(s) => assert!(s.fields.is_empty()),
            other => panic!("expected struct pattern, got {:?}", other),
        }
        assert_eq!(names(p("Foo { a, b: c }").idents()), ["Foo", "a", "b", "c"]);
    }

    #[test]
    fn type_patterns() {
        let pat = p("x: u8");
        let PatKind::Type(t) = &pat.kind else {
            panic!("expected a type pattern, got {pat:?}")
        };
        assert!(matches!(t.pat.kind, PatKind::Ident(_)));
        assert!(matches!(*t.ty, crate::ty::Type::Path(_)));
        assert_eq!(names(pat.bindings()), ["x"]);
        assert_eq!(names(pat.idents()), ["x", "u8"]);
        assert_eq!(crate::emit::pat_tokens(&pat).to_string(), "x : u8");

        // A struct field keeps `name: pattern` as a field, not a type pattern.
        match p("S { x: y }").kind {
            PatKind::Struct(s) => assert!(matches!(s.fields[0].kind, FieldPatKind::Field { .. })),
            other => panic!("expected a struct pattern, got {other:?}"),
        }
        // A type pattern nested in a tuple.
        match p("(a: u8, b)").kind {
            PatKind::Tuple(parts) => {
                assert!(matches!(parts[0].kind, PatKind::Type(_)));
                assert!(matches!(parts[1].kind, PatKind::Ident(_)));
            }
            other => panic!("expected a tuple pattern, got {other:?}"),
        }
    }

    #[test]
    fn tuple_grouped_and_slice_patterns() {
        assert!(matches!(p("()").kind, PatKind::Tuple(v) if v.is_empty()));
        match p("(a,)").kind {
            PatKind::Tuple(v) => assert_eq!(v.len(), 1),
            other => panic!("expected tuple, got {:?}", other),
        }
        match p("(a, b, c)").kind {
            PatKind::Tuple(v) => assert_eq!(v.len(), 3),
            other => panic!("expected tuple, got {:?}", other),
        }
        match p("(a)").kind {
            PatKind::Grouped(inner) => assert!(matches!(inner.kind, PatKind::Ident(_))),
            other => panic!("expected grouped, got {:?}", other),
        }
        assert!(matches!(p("[]").kind, PatKind::Slice(v) if v.is_empty()));
        match p("[first, .., last]").kind {
            PatKind::Slice(v) => {
                assert_eq!(v.len(), 3);
                assert!(matches!(v[1].kind, PatKind::Rest));
            }
            other => panic!("expected slice, got {:?}", other),
        }
    }

    #[test]
    fn tuple_struct_and_macro_patterns() {
        match p("Some(value)").kind {
            PatKind::TupleStruct(t) => {
                assert_eq!(t.path.segments[0].ident, "Some");
                assert_eq!(t.fields.len(), 1);
            }
            other => panic!("expected tuple struct, got {:?}", other),
        }
        match p("Pair(a, b)").kind {
            PatKind::TupleStruct(t) => assert_eq!(t.fields.len(), 2),
            other => panic!("expected tuple struct, got {:?}", other),
        }
        match p("m!(a, b)").kind {
            PatKind::Macro(m) => {
                assert_eq!(m.path.segments[0].ident, "m");
                assert_eq!(m.args.to_string(), "a , b");
            }
            other => panic!("expected macro pattern, got {:?}", other),
        }
    }

    #[test]
    fn reference_patterns() {
        match p("&x").kind {
            PatKind::Ref(r) => {
                assert_eq!(r.amp_count, 1);
                assert!(!r.mutable);
                assert!(matches!(r.pat.kind, PatKind::Ident(_)));
            }
            other => panic!("expected ref pattern, got {:?}", other),
        }
        match p("&mut x").kind {
            PatKind::Ref(r) => {
                assert_eq!(r.amp_count, 1);
                assert!(r.mutable);
            }
            other => panic!("expected ref pattern, got {:?}", other),
        }
        match p("&&x").kind {
            PatKind::Ref(r) => assert_eq!(r.amp_count, 2),
            other => panic!("expected ref pattern, got {:?}", other),
        }
        match p("&&mut x").kind {
            PatKind::Ref(r) => {
                assert_eq!(r.amp_count, 2);
                assert!(r.mutable);
            }
            other => panic!("expected ref pattern, got {:?}", other),
        }
    }

    #[test]
    fn or_patterns() {
        match p("A | B | 3").kind {
            PatKind::Or { cases: alts, .. } => {
                assert_eq!(alts.len(), 3);
                assert!(matches!(alts[0].kind, PatKind::Ident(_)));
                assert!(matches!(alts[2].kind, PatKind::Lit(_)));
            }
            other => panic!("expected or pattern, got {:?}", other),
        }
        match p("x @ A | B").kind {
            PatKind::Or { cases, .. } => {
                assert!(matches!(&cases[0].kind, PatKind::Ident(b) if b.subpat.is_some()))
            }
            other => panic!("expected `(x @ A) | B`, got {:?}", other),
        }
    }

    #[test]
    fn range_patterns() {
        match p("1..=5").kind {
            PatKind::Range(r) => {
                assert!(matches!(r.start.as_ref().unwrap().kind, PatKind::Lit(_)));
                assert!(matches!(r.end.as_ref().unwrap().kind, PatKind::Lit(_)));
            }
            other => panic!("expected range, got {:?}", other),
        }
        match p("MIN..=MAX").kind {
            PatKind::Range(r) => {
                assert!(matches!(r.start.as_ref().unwrap().kind, PatKind::Path(_)));
                assert!(matches!(r.end.as_ref().unwrap().kind, PatKind::Path(_)));
            }
            other => panic!("expected range, got {:?}", other),
        }
        for (src, start, end) in [
            ("1..5", true, true),
            ("1..", true, false),
            ("..=5", false, true),
            ("1...5", true, true),
        ] {
            let PatKind::Range(r) = p(src).kind else {
                panic!("{src}")
            };
            assert_eq!((r.start.is_some(), r.end.is_some()), (start, end), "{src}");
        }
        // A half-open range ends before what cannot start a bound.
        assert!(matches!(p("(1.., x)").kind, PatKind::Tuple(ref v) if v.len() == 2));
        assert!(matches!(p("1.. | 3").kind, PatKind::Or { .. }));
        assert!(
            matches!(p("| A").kind, PatKind::Or { leading: Some(_), ref cases } if cases.len() == 1)
        );
        match p("-5..=-1").kind {
            PatKind::Range(r) => {
                assert!(matches!(r.start.as_ref().unwrap().kind, PatKind::Lit(_)));
                assert!(matches!(r.end.as_ref().unwrap().kind, PatKind::Lit(_)));
            }
            other => panic!("expected range, got {:?}", other),
        }
    }

    #[test]
    fn guards() {
        let pw = parse_pattern_with_guard("Some(x) if x > 0".parse().unwrap()).unwrap();
        assert!(matches!(pw.pat.kind, PatKind::TupleStruct(_)));
        let guard = pw.guard.as_ref().unwrap();
        assert_eq!(guard.expr.to_string(), "x > 0");
        assert!(matches!(
            guard.parsed_expr(),
            Some(crate::expr::Expr::Binary { .. })
        ));
        assert_eq!(pw.bindings(), ["x"]);

        let pw = parse_pattern_with_guard("x".parse().unwrap()).unwrap();
        assert!(pw.guard.is_none());

        // A guard stops before a match arm's `=>`; the caller can then parse
        // the arm body from the remaining input.
        let all = token_vec("x if f(x) => 1".parse().unwrap());
        let mut input: Input<'_> = &all;
        let pw = pat_with_guard(&mut input).unwrap();
        assert_eq!(pw.guard.unwrap().expr.to_string(), "f (x)");
        assert_eq!(input.len(), 3); // `=`, `>`, `1`
    }

    #[test]
    fn spans_and_helpers() {
        let pat = p("wrapper { inner: ref v }");
        let span = pat.span();
        let _ = span;
        match &pat.kind {
            PatKind::Struct(s) => {
                let _ = s.fields[0].span();
            }
            other => panic!("expected struct, got {:?}", other),
        }
        let pw = PatWithGuard {
            pat: pat.clone(),
            guard: None,
            span: pat.span(),
        };
        let _ = pw.span();
        assert_eq!(names(pat.bindings()), ["v"]);

        let range = p("1..=2");
        match &range.kind {
            PatKind::Range(r) => {
                let _ = r.dots_span;
                let _ = r.start.as_ref().unwrap().span();
                let _ = r.end.as_ref().unwrap().span();
            }
            other => panic!("expected range, got {:?}", other),
        }
    }

    #[test]
    fn nested_patterns() {
        match p("Some(Foo { x: &y })").kind {
            PatKind::TupleStruct(t) => match &t.fields[0].kind {
                PatKind::Struct(s) => match &s.fields[0].kind {
                    FieldPatKind::Field { pat, .. } => match &pat.kind {
                        PatKind::Ref(r) => assert!(matches!(r.pat.kind, PatKind::Ident(_))),
                        other => panic!("expected ref, got {:?}", other),
                    },
                    other => panic!("expected field, got {:?}", other),
                },
                other => panic!("expected struct, got {:?}", other),
            },
            other => panic!("expected tuple struct, got {:?}", other),
        }
        assert_eq!(names(p("Some(Foo { x: &y })").bindings()), ["y"]);
        assert_eq!(
            names(p("Some(Foo { x: &y })").idents()),
            ["Some", "Foo", "x", "y"]
        );

        match p("Foo { x: A | B, .. }").kind {
            PatKind::Struct(s) => match &s.fields[0].kind {
                FieldPatKind::Field { pat, .. } => match &pat.kind {
                    PatKind::Or { cases: alts, .. } => assert_eq!(alts.len(), 2),
                    other => panic!("expected or, got {:?}", other),
                },
                other => panic!("expected field, got {:?}", other),
            },
            other => panic!("expected struct, got {:?}", other),
        }
    }

    #[test]
    fn qualifiers_trailing_commas_and_subpatterns() {
        match p("Foo(a, b,)").kind {
            PatKind::TupleStruct(t) => assert_eq!(t.fields.len(), 2),
            other => panic!("expected tuple struct, got {:?}", other),
        }
        match p("[a, b,]").kind {
            PatKind::Slice(v) => assert_eq!(v.len(), 2),
            other => panic!("expected slice, got {:?}", other),
        }
        match p("Foo { a, }").kind {
            PatKind::Struct(s) => assert_eq!(s.fields.len(), 1),
            other => panic!("expected struct, got {:?}", other),
        }
        assert!(matches!(p("(..)").kind, PatKind::Tuple(v) if v.len() == 1));
        match p("x @ _").kind {
            PatKind::Ident(b) => assert!(matches!(b.subpat.unwrap().kind, PatKind::Wildcard)),
            other => panic!("expected @ binding, got {:?}", other),
        }
        match p("m! { a }").kind {
            PatKind::Macro(m) => assert_eq!(m.args.to_string(), "a"),
            other => panic!("expected macro pattern, got {:?}", other),
        }
        match p("a::MIN..=a::MAX").kind {
            PatKind::Range(r) => {
                assert!(matches!(r.start.as_ref().unwrap().kind, PatKind::Path(_)));
                assert_eq!(names(r.end.as_ref().unwrap().idents()), ["a", "MAX"]);
            }
            other => panic!("expected range, got {:?}", other),
        }
    }

    #[test]
    fn opaque_fallback() {
        // A group in a position patterns do not use is kept verbatim.
        match p("{ weird }").kind {
            PatKind::Opaque(ts) => assert_eq!(ts.to_string(), "{ weird }"),
            other => panic!("expected opaque, got {:?}", other),
        }
    }

    #[test]
    fn invisible_groups_are_transparent() {
        // `$p:pat` arrives as one invisible group.
        let pat = parse_pattern(crate::test_support::invisible("Some(x) | Option::None")).unwrap();
        match pat.kind {
            PatKind::Or { cases, .. } => {
                assert_eq!(cases.len(), 2);
                assert!(matches!(&cases[0].kind, PatKind::TupleStruct(_)));
                assert!(matches!(&cases[1].kind, PatKind::Path(_)));
            }
            other => panic!("expected alternatives, got {other:?}"),
        }

        // A visible parenthesis group is still a grouped pattern.
        assert!(matches!(p("(x)").kind, PatKind::Grouped(_)));
        assert!(matches!(p("(x,)").kind, PatKind::Tuple(_)));
    }

    #[test]
    fn invisible_groups_in_a_struct_pattern_are_transparent() {
        let fragment = crate::test_support::invisible("x: a, y: b");
        let pat = parse_pattern(quote::quote! { Point { #fragment } }).unwrap();
        let PatKind::Struct(s) = pat.kind else {
            panic!("expected a struct pattern")
        };
        assert_eq!(s.fields.len(), 2);
    }

    #[test]
    fn a_struct_pattern_field_rejects_at() {
        // A struct-pattern field binds with `name: pattern`, not `name @ pattern`.
        assert!(parse_pattern("S { x @ Some(_) }".parse().unwrap()).is_err());
    }
}
