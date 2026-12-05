//! Feature `paths`: paths, qualified paths and generic arguments.
//!
//! [`parse_path`] reads a whole stream and [`path()`] one path.  Types and expressions use
//! this grammar too.  Generic arguments are kept as tokens, so `paths` does not need `types`.

use crate::*;

/// A Rust path: `std::vec::Vec<u8>`, `::core::marker::PhantomData<T>` or the
/// qualified `<T as Trait<Item = u8>>::Assoc`.
#[derive(Debug, Clone)]
pub struct Path {
    /// A leading `::`.
    pub leading_colon: bool,
    /// Present for `<T as Trait>::Assoc` (also `<T>::Assoc`).
    pub qself: Option<QSelf>,
    /// Every segment, including the trait path of a qualified path.
    pub segments: Vec<PathSegment>,
}

/// The `<T as Trait>` part of a qualified path.
#[derive(Debug, Clone)]
pub struct QSelf {
    /// Tokens of the type before `as` (verbatim, with their spans).
    pub ty: TokenStream,
    /// Segments of the trait after `as`; empty for `<T>::Assoc`.
    pub trait_path: Vec<PathSegment>,
    /// Whether the trait path starts with `::`.
    pub trait_leading_colon: bool,
    /// How many leading [`Path::segments`] belong to the trait.
    pub position: usize,
    /// Span of the opening `<`.
    pub span: Span,
}

/// One `ident` with its optional `<...>` arguments.
#[derive(Debug, Clone)]
pub struct PathSegment {
    /// The name.
    pub ident: Ident,
    /// What is inside `<...>`, possibly nothing.
    pub args: GenericArgs,
}

/// The `<...>` attached to a segment.
#[derive(Debug, Clone, Default)]
pub struct GenericArgs {
    /// The arguments, in order.
    pub args: Vec<GenericArg>,
    /// Whether the brackets were actually present (vs. a bare segment).
    pub bracketed: bool,
    /// Span of the opening `<`, when present.
    pub open_span: Option<Span>,
}

/// One comma-separated generic argument.
#[derive(Debug, Clone)]
pub enum GenericArg {
    /// `'a`.
    Lifetime(Ident),
    /// A type (or a path-like const that cannot be distinguished here), kept
    /// verbatim so the owning layer can parse it with its own type parser.
    Type(TokenStream),
    /// A literal, braced block or other const expression.
    Const(ConstArg),
    /// `Item = u8` / `N = 3`.
    Binding(Binding),
    /// `_`.
    Infer(Span),
}

/// A const generic argument.
#[derive(Debug, Clone)]
pub enum ConstArg {
    /// A literal such as `3` or `true` (represented as raw tokens).
    Lit(Literal),
    /// `{ N + 1 }`; `tokens` are the tokens *inside* the braces.
    Block {
        /// Inside the braces.
        tokens: TokenStream,
        /// The braces.
        span: Span,
    },
    /// Any other const expression, e.g. `-1`, kept verbatim.
    Expr {
        /// As written.
        tokens: TokenStream,
        /// The first token.
        span: Span,
    },
}

/// An associated type/const binding inside `<...>`.
#[derive(Debug, Clone)]
pub struct Binding {
    /// The associated item's name.
    pub ident: Ident,
    /// Tokens after `=`.
    pub value: TokenStream,
    /// Span of the `=`.
    pub eq_span: Span,
}

/// A generic argument whose type arguments have been parsed by a caller.
///
/// This is the bridge `ty.rs` uses to consume the shared path grammar while
/// building its own `Vec<Type>`.
#[derive(Debug, Clone)]
pub enum MappedArg<T> {
    /// [`GenericArg::Lifetime`].
    Lifetime(Ident),
    /// A type, as the caller's function made it.
    Type(T),
    /// [`GenericArg::Const`].
    Const(ConstArg),
    /// [`GenericArg::Binding`].
    Binding(Binding),
    /// [`GenericArg::Infer`].
    Infer(Span),
}

fn is_punct(tt: &TokenTree, c: char) -> bool {
    matches!(tt, TokenTree::Punct(p) if p.as_char() == c)
}

fn at_double_colon(input: &[TokenTree]) -> bool {
    input.len() >= 2 && is_punct(&input[0], ':') && is_punct(&input[1], ':')
}

fn tokens_of(parts: &[TokenTree]) -> TokenStream {
    let mut out = TokenStream::new();
    out.extend(parts.iter().cloned());
    out
}

fn first_span(parts: &[TokenTree]) -> Span {
    parts
        .first()
        .map(TokenTree::span)
        .unwrap_or_else(Span::call_site)
}

/// Collect every identifier in a token stream, recursing into groups.
pub fn idents_in(tokens: TokenStream, out: &mut Vec<Ident>) {
    for tt in tokens {
        match tt {
            TokenTree::Ident(i) => out.push(i),
            TokenTree::Group(g) => idents_in(g.stream(), out),
            _ => {}
        }
    }
}

impl Path {
    /// Span of the path: the `<` of a qself, otherwise the first segment.
    pub fn span(&self) -> Span {
        if let Some(q) = &self.qself {
            return q.span;
        }
        self.segments
            .first()
            .map(PathSegment::span)
            .unwrap_or_else(Span::call_site)
    }

    /// All identifiers mentioned anywhere in the path, including lifetimes,
    /// const expressions and binding values.
    pub fn idents(&self) -> Vec<Ident> {
        let mut out = Vec::new();
        if let Some(q) = &self.qself {
            idents_in(q.ty.clone(), &mut out);
            for seg in &q.trait_path {
                seg.idents(&mut out);
            }
            // `segments` repeats the trait path; only emit what follows `<..>`.
            for seg in self.segments.iter().skip(q.position) {
                seg.idents(&mut out);
            }
        } else {
            for seg in &self.segments {
                seg.idents(&mut out);
            }
        }
        out
    }

    /// The first segment's identifier, when there is one.
    pub fn first_ident(&self) -> Option<&Ident> {
        self.segments.first().map(|s| &s.ident)
    }
}

impl PathSegment {
    /// The name's span.
    pub fn span(&self) -> Span {
        self.ident.span()
    }

    fn idents(&self, out: &mut Vec<Ident>) {
        out.push(self.ident.clone());
        self.args.idents(out);
    }
}

impl GenericArgs {
    /// Whether there are no arguments, with or without `<>`.
    pub fn is_empty(&self) -> bool {
        self.args.is_empty()
    }

    fn idents(&self, out: &mut Vec<Ident>) {
        for arg in &self.args {
            arg.idents(out);
        }
    }

    /// Run `f` over each type argument's tokens, leaving the other argument
    /// kinds intact.  [`crate::ty`] uses this to build `Vec<Type>`.
    pub fn map_types<T>(
        &self,
        mut f: impl FnMut(&TokenStream) -> Result<T>,
    ) -> Result<Vec<MappedArg<T>>> {
        self.args
            .iter()
            .map(|arg| match arg {
                GenericArg::Lifetime(i) => Ok(MappedArg::Lifetime(i.clone())),
                GenericArg::Type(ts) => f(ts).map(MappedArg::Type),
                GenericArg::Const(c) => Ok(MappedArg::Const(c.clone())),
                GenericArg::Binding(b) => Ok(MappedArg::Binding(b.clone())),
                GenericArg::Infer(s) => Ok(MappedArg::Infer(*s)),
            })
            .collect()
    }
}

impl GenericArg {
    /// The span of its first token.
    pub fn span(&self) -> Span {
        match self {
            GenericArg::Lifetime(i) => i.span(),
            GenericArg::Type(ts) => first_span(&token_vec(ts.clone())),
            GenericArg::Const(c) => c.span(),
            GenericArg::Binding(b) => b.ident.span(),
            GenericArg::Infer(s) => *s,
        }
    }

    /// The tokens of a plain type argument, if this is one.
    pub fn as_type_tokens(&self) -> Option<&TokenStream> {
        match self {
            GenericArg::Type(ts) => Some(ts),
            _ => None,
        }
    }

    fn idents(&self, out: &mut Vec<Ident>) {
        match self {
            GenericArg::Lifetime(i) => out.push(i.clone()),
            GenericArg::Type(ts) => idents_in(ts.clone(), out),
            GenericArg::Const(c) => idents_in(c.tokens(), out),
            GenericArg::Binding(b) => {
                out.push(b.ident.clone());
                idents_in(b.value.clone(), out);
            }
            GenericArg::Infer(_) => {}
        }
    }
}

impl ConstArg {
    /// The literal, the braces, or the first token.
    pub fn span(&self) -> Span {
        match self {
            ConstArg::Lit(l) => l.span(),
            ConstArg::Block { span, .. } | ConstArg::Expr { span, .. } => *span,
        }
    }

    /// The tokens of the const argument, with braces for [`ConstArg::Block`].
    pub fn tokens(&self) -> TokenStream {
        match self {
            ConstArg::Lit(l) => {
                let mut out = TokenStream::new();
                out.extend(std::iter::once(TokenTree::Literal(l.clone())));
                out
            }
            ConstArg::Block { tokens, .. } => {
                let mut g = Group::new(Delimiter::Brace, tokens.clone());
                g.set_span(self.span());
                let mut out = TokenStream::new();
                out.extend(std::iter::once(TokenTree::Group(g)));
                out
            }
            ConstArg::Expr { tokens, .. } => tokens.clone(),
        }
    }

    /// Whether this is a braced `{ ... }` const argument.
    pub fn is_block(&self) -> bool {
        matches!(self, ConstArg::Block { .. })
    }
}

impl Binding {
    /// The name's span.
    pub fn span(&self) -> Span {
        self.ident.span()
    }
}

/// Consume a balanced `<...>` from `input`, returning the inner tokens and
/// the span of `<`.  Unlike [`crate::angle_args`], this does not mistake the
/// `>` of a `->` inside a const/type expression for a closing angle.
pub fn angle_inner(input: &mut Input<'_>) -> Result<(Vec<TokenTree>, Span)> {
    let Some(first) = input.first() else {
        return Err(SpanError::at(&*input, "`<`"));
    };
    if !is_punct(first, '<') {
        return Err(SpanError::at(&*input, "`<`"));
    }
    let open_span = first.span();
    *input = &input[1..];
    let mut out = Vec::new();
    let mut depth = 1usize;
    let mut prev_dash = false;
    while let Some(tt) = input.first() {
        if let TokenTree::Punct(p) = tt {
            let c = p.as_char();
            if c == '<' {
                depth += 1;
            } else if c == '>' && !prev_dash {
                depth -= 1;
                if depth == 0 {
                    *input = &input[1..];
                    return Ok((out, open_span));
                }
            }
            prev_dash = c == '-';
        } else {
            prev_dash = false;
        }
        out.push(tt.clone());
        *input = &input[1..];
    }
    Err(SpanError::at(&*input, "`>`"))
}

/// Find a top-level `as` in qself tokens.
fn find_as(tokens: &[TokenTree]) -> Option<usize> {
    let mut depth = 0isize;
    let mut prev_dash = false;
    for (i, tt) in tokens.iter().enumerate() {
        if let TokenTree::Punct(p) = tt {
            match p.as_char() {
                '<' => depth += 1,
                '>' if !prev_dash => depth -= 1,
                _ => {}
            }
            prev_dash = p.as_char() == '-';
        } else {
            prev_dash = false;
            if depth == 0 && matches!(tt, TokenTree::Ident(i) if i == "as") {
                return Some(i);
            }
        }
    }
    None
}

/// Find a top-level `=` (for associated bindings).
fn find_eq(tokens: &[TokenTree]) -> Option<usize> {
    let mut depth = 0isize;
    let mut prev_dash = false;
    for (i, tt) in tokens.iter().enumerate() {
        if let TokenTree::Punct(p) = tt {
            match p.as_char() {
                '<' => depth += 1,
                '>' if !prev_dash => depth -= 1,
                '=' if depth == 0 => return Some(i),
                _ => {}
            }
            prev_dash = p.as_char() == '-';
        } else {
            prev_dash = false;
        }
    }
    None
}

fn parse_generic_arg(part: &[TokenTree]) -> Result<GenericArg> {
    let span = first_span(part);
    if part.len() >= 2 && is_punct(&part[0], '\'') {
        let mut sub: Input<'_> = &part[1..];
        return ident(&mut sub).map(GenericArg::Lifetime);
    }
    // proc_macro2 lexes `_` as an identifier, not as punctuation.
    if part.len() == 1 && matches!(&part[0], TokenTree::Ident(i) if i == "_") {
        return Ok(GenericArg::Infer(span));
    }
    if let Some(eq) = find_eq(part) {
        if eq == 1 && matches!(part[0], TokenTree::Ident(_)) {
            let TokenTree::Ident(name) = &part[0] else {
                unreachable!()
            };
            let value = tokens_of(&part[eq + 1..]);
            if value.is_empty() {
                return Err(SpanError::at(&part, "`=` value"));
            }
            return Ok(GenericArg::Binding(Binding {
                ident: name.clone(),
                value,
                eq_span: part[eq].span(),
            }));
        }
    }
    if part.len() == 1 {
        match &part[0] {
            TokenTree::Group(g) if g.delimiter() == Delimiter::Brace => {
                return Ok(GenericArg::Const(ConstArg::Block {
                    tokens: g.stream(),
                    span: g.span(),
                }));
            }
            TokenTree::Literal(l) => {
                return Ok(GenericArg::Const(ConstArg::Lit(l.clone())));
            }
            TokenTree::Ident(i) if i == "true" || i == "false" => {
                return Ok(GenericArg::Const(ConstArg::Expr {
                    tokens: tokens_of(part),
                    span,
                }));
            }
            _ => {}
        }
    }
    if part.len() == 2 && is_punct(&part[0], '-') && matches!(part[1], TokenTree::Literal(_)) {
        return Ok(GenericArg::Const(ConstArg::Expr {
            tokens: tokens_of(part),
            span,
        }));
    }
    Ok(GenericArg::Type(tokens_of(part)))
}

/// Parse the `<...>` at the head of `input`.
pub fn generic_args(input: &mut Input<'_>) -> Result<GenericArgs> {
    let (inner, open_span) = angle_inner(input)?;
    let mut args = Vec::new();
    for part in split_commas(&inner) {
        if part.is_empty() {
            continue;
        }
        args.push(parse_generic_arg(&part)?);
    }
    Ok(GenericArgs {
        args,
        bracketed: true,
        open_span: Some(open_span),
    })
}

fn parse_segment(input: &mut Input<'_>) -> Result<PathSegment> {
    let ident = ident(input)?;
    let mut args = GenericArgs::default();
    // Turbofish (`Vec::<u8>`) and plain `Vec<u8>` both attach to this segment.
    if at_double_colon(input) && input.get(2).is_some_and(|tt| is_punct(tt, '<')) {
        *input = &input[2..];
    }
    if input.first().is_some_and(|tt| is_punct(tt, '<')) {
        args = generic_args(input)?;
    }
    Ok(PathSegment { ident, args })
}

fn push_trailing_segments(input: &mut Input<'_>, out: &mut Vec<PathSegment>) -> Result<()> {
    while at_double_colon(input) && matches!(input.get(2), Some(TokenTree::Ident(_))) {
        *input = &input[2..];
        out.push(parse_segment(input)?);
    }
    Ok(())
}

/// Parse a path from a token slice.
pub fn path(input: &mut Input<'_>) -> Result<Path> {
    let leading_colon = at_double_colon(input);
    if leading_colon {
        *input = &input[2..];
    }

    if input.first().is_some_and(|tt| is_punct(tt, '<')) {
        let qspan = input[0].span();
        let (inner, _) = angle_inner(input)?;
        if inner.is_empty() {
            return Err(SpanError::at(&*input, "qualified path"));
        }
        let as_pos = find_as(&inner);
        let (ty_tokens, trait_tokens) = match as_pos {
            Some(i) => (&inner[..i], &inner[i + 1..]),
            None => (&inner[..], &inner[inner.len()..]),
        };
        if ty_tokens.is_empty() {
            return Err(SpanError::at(&inner.as_slice(), "qself type"));
        }
        let mut trait_segments = Vec::new();
        let trait_leading_colon = at_double_colon(trait_tokens);
        if !trait_tokens.is_empty() {
            let mut sub: Input<'_> = trait_tokens;
            if trait_leading_colon {
                sub = &sub[2..];
            }
            trait_segments = parse_segments(&mut sub)?;
        }
        let position = trait_segments.len();
        if !at_double_colon(input) {
            return Err(SpanError::at(&*input, "`::` after qualified path"));
        }
        *input = &input[2..];
        let mut segments = trait_segments.clone();
        segments.push(parse_segment(input)?);
        push_trailing_segments(input, &mut segments)?;
        return Ok(Path {
            leading_colon,
            qself: Some(QSelf {
                ty: tokens_of(ty_tokens),
                trait_path: trait_segments,
                trait_leading_colon,
                position,
                span: qspan,
            }),
            segments,
        });
    }

    let segments = parse_segments(input)?;
    Ok(Path {
        leading_colon,
        qself: None,
        segments,
    })
}

fn parse_segments(input: &mut Input<'_>) -> Result<Vec<PathSegment>> {
    let mut out = vec![parse_segment(input)?];
    push_trailing_segments(input, &mut out)?;
    Ok(out)
}

/// Parse a whole token stream as one path.
pub fn parse_path(tokens: TokenStream) -> Result<Path> {
    parse_stream(tokens, path)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(src: &str) -> Path {
        parse_path(src.parse().unwrap()).unwrap()
    }

    #[test]
    fn simple_leading_colon_and_turbofish() {
        let path = p("std::collections::HashMap<String, Vec<u8>>");
        assert!(!path.leading_colon);
        assert_eq!(path.segments.len(), 3);
        assert!(path.qself.is_none());
        assert_eq!(
            path.idents()
                .into_iter()
                .map(|i| i.to_string())
                .collect::<Vec<_>>(),
            ["std", "collections", "HashMap", "String", "Vec", "u8"]
        );

        let path = p("::core::marker::PhantomData<T>");
        assert!(path.leading_colon);
        assert_eq!(path.segments.len(), 3);

        let path = p("Vec::<u8>");
        assert_eq!(path.segments.len(), 1);
        assert!(path.segments[0].args.bracketed);
        assert_eq!(path.segments[0].args.args.len(), 1);
    }

    #[test]
    fn lifetimes_consts_bindings_and_infer() {
        let path = p("Iterator<'a, Item = u8, N = { 1 + 2 }, 3, _>");
        let args = &path.segments[0].args.args;
        assert_eq!(args.len(), 5);
        assert!(matches!(args[0], GenericArg::Lifetime(_)));
        match &args[1] {
            GenericArg::Binding(b) => {
                assert_eq!(b.ident.to_string(), "Item");
                assert_eq!(b.value.to_string(), "u8");
            }
            other => panic!("expected binding, got {other:?}"),
        }
        match &args[2] {
            GenericArg::Binding(b) => {
                assert_eq!(b.ident.to_string(), "N");
                match &b.value.clone().into_iter().next().unwrap() {
                    TokenTree::Group(g) => assert_eq!(g.delimiter(), Delimiter::Brace),
                    other => panic!("expected brace group, got {other:?}"),
                }
            }
            other => panic!("expected binding, got {other:?}"),
        }
        assert!(matches!(args[3], GenericArg::Const(ConstArg::Lit(_))));
        assert!(matches!(args[4], GenericArg::Infer(_)));
    }

    #[test]
    fn const_block_and_expression_args() {
        let path = p("Foo<{ N + 1 }, 3, -1, true, fn() -> u8>");
        let args = &path.segments[0].args.args;
        assert_eq!(args.len(), 5);
        match &args[0] {
            GenericArg::Const(ConstArg::Block { tokens, span }) => {
                assert_eq!(tokens.to_string(), "N + 1");
                // The stored span comes straight from the source group token.
                let _: Span = *span;
                assert!(matches!(
                    &args[0],
                    GenericArg::Const(c) if c.is_block()
                ));
            }
            other => panic!("expected block, got {other:?}"),
        }
        assert!(matches!(args[1], GenericArg::Const(ConstArg::Lit(_))));
        assert!(matches!(args[2], GenericArg::Const(ConstArg::Expr { .. })));
        assert!(matches!(args[3], GenericArg::Const(ConstArg::Expr { .. })));
        // The `->` must not be mistaken for a closing angle.
        assert!(matches!(args[4], GenericArg::Type(_)));
    }

    #[test]
    fn associated_bindings_exact_form() {
        let path = p("Iterator<Item = u8, N = 3>");
        let args = &path.segments[0].args.args;
        assert_eq!(args.len(), 2);
        match (&args[0], &args[1]) {
            (GenericArg::Binding(a), GenericArg::Binding(b)) => {
                assert_eq!(a.ident.to_string(), "Item");
                assert_eq!(a.value.to_string(), "u8");
                assert_eq!(b.ident.to_string(), "N");
                assert_eq!(b.value.to_string(), "3");
            }
            other => panic!("expected two bindings, got {other:?}"),
        }
    }

    #[test]
    fn qualified_path_with_bindings() {
        let path = p("<T as Trait<Item = u8>>::Assoc");
        let q = path.qself.as_ref().unwrap();
        assert_eq!(q.position, 1);
        assert_eq!(q.ty.to_string(), "T");
        assert_eq!(q.trait_path.len(), 1);
        assert!(matches!(
            &q.trait_path[0].args.args[0],
            GenericArg::Binding(_)
        ));
        assert_eq!(path.segments.len(), 2);
        assert_eq!(path.segments[1].ident.to_string(), "Assoc");
        let _: Span = q.span; // span of the source `<` token is retained

        let path = p("<T>::Assoc<'a>");
        let q = path.qself.as_ref().unwrap();
        assert_eq!(q.position, 0);
        assert!(q.trait_path.is_empty());
        assert_eq!(path.segments.len(), 1);
        assert!(matches!(
            path.segments[0].args.args[0],
            GenericArg::Lifetime(_)
        ));
    }

    #[test]
    fn qualified_path_deep_trait() {
        let path = p("<Vec<T> as ::some::Trait<N = 3>>::Item");
        let q = path.qself.as_ref().unwrap();
        assert_eq!(q.position, 2);
        assert_eq!(q.trait_path[0].ident.to_string(), "some");
        assert_eq!(q.trait_path[1].ident.to_string(), "Trait");
        assert_eq!(
            path.idents()
                .into_iter()
                .map(|i| i.to_string())
                .collect::<Vec<_>>(),
            ["Vec", "T", "some", "Trait", "N", "Item"]
        );
    }

    #[test]
    fn shared_path_grammar_via_map_types() {
        let path = p("Vec<Option<u8>, 'a, { 1 + 1 }>");
        let mapped = path.segments[0]
            .args
            .map_types(|ts: &TokenStream| -> Result<String> { Ok(ts.to_string()) })
            .unwrap();
        assert_eq!(mapped.len(), 3);
        match &mapped[0] {
            MappedArg::Type(s) => assert_eq!(s, "Option < u8 >"),
            other => panic!("expected mapped type, got {other:?}"),
        }
        assert!(matches!(mapped[1], MappedArg::Lifetime(_)));
        assert!(matches!(mapped[2], MappedArg::Const(_)));
    }
}
