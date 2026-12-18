//! Feature `types`: paths, qualified paths and generic arguments, shared by types, expressions
//! and patterns.
//!
//! [`parse_path`] reads a whole stream and [`path()`] one path in type position, where
//! `Vec<u8>` has arguments.  In an expression or a pattern only `Vec::<u8>` does.

use crate::ty::{bounds_after_colon_tokens, ty_tokens, Type};
use crate::*;

pub use crate::const_arg::ConstArg;

/// A path: `std::vec::Vec<u8>`, `::core::marker::PhantomData<T>`, `f::<T>`, or the
/// qualified `<T as Trait<Item = u8>>::Assoc`.
#[derive(Debug, Clone)]
pub struct Path {
    /// A leading `::`.
    pub leading_colon: bool,
    /// The `<T as Trait>` of a qualified path.
    pub qself: Option<Box<QSelf>>,
    /// The segments, after `<T as Trait>::` when there is a qself.
    pub segments: Vec<PathSegment>,
}

/// The `<T as Trait>` of a qualified path, or `<T>`.
#[derive(Debug, Clone)]
pub struct QSelf {
    /// The type before `as`.
    pub ty: Box<Type>,
    /// The trait after `as`; `None` for `<T>::Assoc`.
    pub trait_: Option<Path>,
    /// The `<`.
    pub span: Span,
}

/// One name with its generic arguments.
#[derive(Debug, Clone)]
pub struct PathSegment {
    /// The name.
    pub ident: Ident,
    /// What is inside `<...>`, possibly nothing.
    pub args: GenericArgs,
}

/// The `<...>` of a segment, an associated binding or a bound.
///
/// `bracketed == open_span.is_some()`, and `turbofish` implies `bracketed`.
#[derive(Debug, Clone, Default)]
pub struct GenericArgs {
    /// The arguments, in order.
    pub args: Vec<GenericArg>,
    /// Whether `<>` was written, even with nothing inside.
    pub bracketed: bool,
    /// Whether it was written `::<…>`.
    pub turbofish: bool,
    /// The `<`, when written.
    pub open_span: Option<Span>,
}

/// One generic argument.
#[derive(Debug, Clone)]
pub enum GenericArg {
    /// `'a`, without the `'`.
    Lifetime(Ident),
    /// A type, or a const named by a path, which cannot be told apart here.
    Type(Type),
    /// A literal, `{ … }` block, `-1`, `true` or `false`.
    Const(ConstArg),
    /// `Item = u8` or `Assoc<T> = U`.
    Binding(Binding),
    /// `Item: Clone` or `Assoc<'a>: Hash`.
    Bound(AssocBound),
    /// `_`.
    Infer(Span),
}

/// An associated type binding: `Item = u8`.
#[derive(Debug, Clone)]
pub struct Binding {
    /// The associated type.
    pub ident: Ident,
    /// Its own generic arguments: `Assoc<T> = U`.
    pub args: GenericArgs,
    /// The `=`.
    pub eq_span: Span,
    /// The type after `=`.
    pub value: Type,
}

/// Bounds on an associated type: `Item: Clone + Send`.
#[derive(Debug, Clone)]
pub struct AssocBound {
    /// The associated type.
    pub ident: Ident,
    /// Its own generic arguments: `Assoc<'a>: Hash`.
    pub args: GenericArgs,
    /// The bounds after `:`.
    pub bounds: Vec<Type>,
}

impl Path {
    /// A path of one segment without arguments, such as `T`.
    pub fn ident(ident: Ident) -> Path {
        Path {
            leading_colon: false,
            qself: None,
            segments: vec![PathSegment {
                ident,
                args: GenericArgs::default(),
            }],
        }
    }

    /// The name, when the path is a single segment with no arguments, no
    /// leading `::` and no qself: `T`, but not `Vec<T>`, `a::T` or `<T>::A`.
    pub fn get_ident(&self) -> Option<&Ident> {
        match self.segments.as_slice() {
            [segment] if !self.leading_colon && self.qself.is_none() && segment.args.is_empty() => {
                Some(&segment.ident)
            }
            _ => None,
        }
    }

    /// Whether the path is exactly the unqualified `name`, as `T` is `T` but
    /// `a::T` is not.  A raw identifier keeps its `r#`.
    pub fn is_ident(&self, name: &str) -> bool {
        self.get_ident()
            .is_some_and(|ident| crate::ident_is(ident, name))
    }

    /// The `<` of a qself, otherwise the first segment's name.
    pub fn span(&self) -> Span {
        if let Some(q) = &self.qself {
            return q.span;
        }
        self.segments
            .first()
            .map(PathSegment::span)
            .unwrap_or_else(Span::call_site)
    }

    /// The last token the AST keeps: the last segment's, or the qself type's
    /// when there is no segment.
    pub(crate) fn last_span(&self) -> Span {
        self.segments
            .last()
            .map(PathSegment::last_span)
            .or_else(|| self.qself.as_ref().map(|q| q.ty.last_span()))
            .unwrap_or_else(|| self.span())
    }

    /// Every identifier in the path, lifetimes and argument types included.
    pub fn idents(&self) -> Vec<Ident> {
        let mut out = Vec::new();
        self.collect_idents(&mut out);
        out
    }

    pub(crate) fn collect_idents(&self, out: &mut Vec<Ident>) {
        if let Some(q) = &self.qself {
            out.extend(q.ty.idents());
            if let Some(trait_) = &q.trait_ {
                trait_.collect_idents(out);
            }
        }
        for segment in &self.segments {
            out.push(segment.ident.clone());
            segment.args.collect_idents(out);
        }
    }
}

impl PathSegment {
    /// The name's span.
    pub fn span(&self) -> Span {
        self.ident.span()
    }

    /// The last generic argument's kept span, or the name's.
    pub(crate) fn last_span(&self) -> Span {
        self.args
            .args
            .last()
            .map_or_else(|| self.ident.span(), GenericArg::last_span)
    }
}

impl GenericArgs {
    /// Whether there are no arguments, with or without `<>`.
    pub fn is_empty(&self) -> bool {
        self.args.is_empty()
    }

    /// The type arguments, in order.
    pub fn types(&self) -> impl Iterator<Item = &Type> {
        self.args.iter().filter_map(|arg| match arg {
            GenericArg::Type(ty) => Some(ty),
            _ => None,
        })
    }

    pub(crate) fn collect_idents(&self, out: &mut Vec<Ident>) {
        for arg in &self.args {
            arg.collect_idents(out);
        }
    }
}

impl GenericArg {
    /// The span of its first token.
    pub fn span(&self) -> Span {
        match self {
            GenericArg::Lifetime(i) => i.span(),
            GenericArg::Type(ty) => ty.span(),
            GenericArg::Const(c) => c.span(),
            GenericArg::Binding(b) => b.ident.span(),
            GenericArg::Bound(b) => b.ident.span(),
            GenericArg::Infer(s) => *s,
        }
    }

    /// The last token the AST keeps for the argument.
    pub(crate) fn last_span(&self) -> Span {
        match self {
            GenericArg::Lifetime(i) => i.span(),
            GenericArg::Type(ty) => ty.last_span(),
            GenericArg::Const(c) => c
                .tokens()
                .into_iter()
                .last()
                .map_or_else(|| c.span(), |tt| tt.span()),
            GenericArg::Binding(b) => b.value.last_span(),
            GenericArg::Bound(b) => b
                .bounds
                .last()
                .map_or_else(|| b.ident.span(), Type::last_span),
            GenericArg::Infer(s) => *s,
        }
    }

    pub(crate) fn collect_idents(&self, out: &mut Vec<Ident>) {
        match self {
            GenericArg::Lifetime(i) => out.push(i.clone()),
            GenericArg::Type(ty) => out.extend(ty.idents()),
            GenericArg::Const(ConstArg::Block { tokens, .. }) => idents_in(tokens.clone(), out),
            GenericArg::Const(_) => {}
            GenericArg::Binding(b) => {
                out.push(b.ident.clone());
                b.args.collect_idents(out);
                out.extend(b.value.idents());
            }
            GenericArg::Bound(b) => {
                out.push(b.ident.clone());
                b.args.collect_idents(out);
                b.bounds.iter().for_each(|ty| out.extend(ty.idents()));
            }
            GenericArg::Infer(_) => {}
        }
    }
}

impl Binding {
    /// The name's span.
    pub fn span(&self) -> Span {
        self.ident.span()
    }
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

fn is_punct(tt: &TokenTree, c: char) -> bool {
    matches!(tt, TokenTree::Punct(p) if p.as_char() == c)
}

fn at_double_colon(input: &[TokenTree]) -> bool {
    input.len() >= 2 && is_punct(&input[0], ':') && is_punct(&input[1], ':')
}

/// `<` that opens generic arguments: `<=` after a cast's type, `x as usize <= y`, is a comparison.
fn at_angle(input: &[TokenTree]) -> bool {
    match input {
        [TokenTree::Punct(lt), TokenTree::Punct(eq), ..]
            if lt.spacing() == proc_macro2::Spacing::Joint && eq.as_char() == '=' =>
        {
            false
        }
        [first, ..] => is_punct(first, '<'),
        [] => false,
    }
}

/// The tokens inside the `<…>` at the head of `input`, and the `<`; the `>` of `->` closes nothing.
pub fn angle_inner(input: &mut Input<'_>) -> Result<(Vec<TokenTree>, Span)> {
    crate::tokens::borrowed(input, angle_inner_tokens).map(|(tokens, span)| (tokens.to_vec(), span))
}

pub(crate) fn angle_inner_tokens<'t>(input: &mut Tokens<'t>) -> Result<(&'t [TokenTree], Span)> {
    let open_span = match input.first() {
        Some(tt) if is_punct(tt, '<') => tt.span(),
        _ => return Err(SpanError::at(input, "`<`")),
    };
    let tokens = crate::tokens::angle_args(input)?;
    Ok((tokens, open_span))
}

/// The `<…>` at the head of `input`, `turbofish` if a `::` came before it.
fn generic_args(input: &mut Tokens<'_>, turbofish: bool) -> Result<GenericArgs> {
    let open_span = match input.first() {
        Some(tt) if is_punct(tt, '<') => tt.span(),
        _ => return Err(SpanError::at(input, "`<`")),
    };
    input.next_token();
    let mut args = Vec::new();
    loop {
        match input.first() {
            Some(tt) if is_punct(tt, '>') => {
                input.next_token();
                break;
            }
            Some(tt) if is_punct(tt, ',') => {
                return Err(SpanError::at(input, "generic argument"));
            }
            Some(_) => {}
            None => return Err(SpanError::at(input, "`>`")),
        }
        args.push(generic_arg_tokens(input, true)?);
        match input.first() {
            Some(tt) if is_punct(tt, ',') => {
                input.next_token();
            }
            Some(tt) if is_punct(tt, '>') => {}
            None => return Err(SpanError::at(input, "`>`")),
            _ => return Err(SpanError::at(input, "`,` or `>`")),
        }
    }
    Ok(GenericArgs {
        args,
        bracketed: true,
        turbofish,
        open_span: Some(open_span),
    })
}

/// The arguments in the `<…>` at the head of `input`, as in `use<'a, T>`.
pub(crate) fn angle_generic_args_tokens(input: &mut Tokens<'_>) -> Result<Vec<GenericArg>> {
    Ok(generic_args(input, false)?.args)
}

/// The arguments of a method call's `::<…>`, empty without one.
#[cfg(feature = "expr")]
pub(crate) fn turbofish_tokens(input: &mut Tokens<'_>) -> Result<GenericArgs> {
    if at_double_colon(input)
        && matches!(input.get(2), Some(TokenTree::Punct(p)) if p.as_char() == '<')
    {
        input.next_slice(2);
        return generic_args(input, true);
    }
    Ok(GenericArgs::default())
}

fn generic_arg(part: &Tokens<'_>) -> Result<GenericArg> {
    parse_all(part, |input| generic_arg_tokens(input, false))
}

fn generic_arg_tokens(input: &mut Tokens<'_>, in_angle: bool) -> Result<GenericArg> {
    if matches!(&**input, [TokenTree::Punct(q), TokenTree::Ident(_), ..] if q.as_char() == '\'') {
        input.next_token();
        return Ok(GenericArg::Lifetime(crate::tokens::ident(input)?.clone()));
    }
    // proc-macro2 lexes `_` as an identifier.
    if matches!(&**input, [TokenTree::Ident(i), rest @ ..] if i == "_" && ends_arg(rest, in_angle))
    {
        let Some(TokenTree::Ident(ident)) = input.next_token() else {
            unreachable!()
        };
        return Ok(GenericArg::Infer(ident.span()));
    }
    if let Some(arg) = assoc_arg_tokens(input, in_angle)? {
        return Ok(arg);
    }
    if let Some(arg) = const_arg_tokens(input, in_angle) {
        return Ok(GenericArg::Const(arg));
    }
    ty_tokens(input).map(GenericArg::Type)
}

/// Whether the argument ends here: at the end of the input, or before a
/// separator when the caller is inside `<…>`.
fn ends_arg(tokens: &[TokenTree], in_angle: bool) -> bool {
    match tokens.first() {
        None => true,
        Some(tt) if in_angle => is_punct(tt, ',') || is_punct(tt, '>'),
        Some(_) => false,
    }
}

/// The tokens after a balanced `<…>` at the start of `tokens`.
fn skip_angle(tokens: &[TokenTree]) -> Option<&[TokenTree]> {
    let mut angles = crate::Angles::default();
    for (index, tt) in tokens.iter().enumerate() {
        angles.step(tt);
        if index > 0 && angles.depth == 0 {
            return Some(&tokens[index + 1..]);
        }
    }
    None
}

/// `Item = u8` or `Item: Clone`, each with optional arguments of its own: `Assoc<T> = U`.
fn assoc_arg_tokens(input: &mut Tokens<'_>, in_angle: bool) -> Result<Option<GenericArg>> {
    let Some(TokenTree::Ident(ident)) = input.first() else {
        return Ok(None);
    };
    let ident = ident.clone();
    // Look past the `<…>` before parsing it: parsing it here and again as a type doubles the work at each level of nesting.
    let rest = if at_angle(&input[1..]) {
        match skip_angle(&input[1..]) {
            Some(rest) => rest,
            None => return Ok(None),
        }
    } else {
        &input[1..]
    };
    let sep = match rest.first() {
        Some(TokenTree::Punct(p)) if p.as_char() == '=' => '=',
        // `Item::A` is a path.
        Some(TokenTree::Punct(p))
            if p.as_char() == ':' && !rest[1..].first().is_some_and(|tt| is_punct(tt, ':')) =>
        {
            ':'
        }
        _ => return Ok(None),
    };
    // An empty value is left to the type parser, which reports the `=`.
    if sep == '=' && ends_arg(&rest[1..], in_angle) {
        return Ok(None);
    }
    input.next_token();
    let args = if at_angle(input) {
        generic_args(input, false)?
    } else {
        GenericArgs::default()
    };
    match input.first() {
        Some(TokenTree::Punct(eq)) if eq.as_char() == '=' => {
            let eq_span = eq.span();
            input.next_token();
            Ok(Some(GenericArg::Binding(Binding {
                ident,
                args,
                eq_span,
                value: ty_tokens(input)?,
            })))
        }
        // `Item::A` is a path.
        Some(TokenTree::Punct(colon)) if colon.as_char() == ':' => {
            input.next_token();
            Ok(Some(GenericArg::Bound(AssocBound {
                ident,
                args,
                bounds: bounds_after_colon_tokens(input)?,
            })))
        }
        _ => unreachable!("the separator was looked ahead"),
    }
}

/// A literal, `-` and a literal, `true`, `false` or a `{ … }` block that fills the argument.
fn const_arg_tokens(input: &mut Tokens<'_>, in_angle: bool) -> Option<ConstArg> {
    let tokens = &**input;
    match tokens {
        [TokenTree::Group(g), rest @ ..] if g.delimiter() == Delimiter::Brace => {
            if !ends_arg(rest, in_angle) {
                return None;
            }
            let arg = ConstArg::Block {
                tokens: g.stream(),
                span: g.span(),
            };
            input.next_token();
            Some(arg)
        }
        [TokenTree::Literal(l), rest @ ..] => {
            if !ends_arg(rest, in_angle) {
                return None;
            }
            let arg = ConstArg::Lit(l.clone());
            input.next_token();
            Some(arg)
        }
        [TokenTree::Ident(i), rest @ ..] if i == "true" || i == "false" => {
            if !ends_arg(rest, in_angle) {
                return None;
            }
            let arg = ConstArg::Expr {
                tokens: std::iter::once(TokenTree::Ident(i.clone())).collect(),
                span: i.span(),
            };
            input.next_token();
            Some(arg)
        }
        [TokenTree::Punct(p), TokenTree::Literal(_), rest @ ..] if p.as_char() == '-' => {
            if !ends_arg(rest, in_angle) {
                return None;
            }
            let arg = ConstArg::Expr {
                tokens: tokens[..2].iter().cloned().collect(),
                span: p.span(),
            };
            input.next_slice(2);
            Some(arg)
        }
        _ => None,
    }
}

fn parse_all<T>(
    tokens: &[TokenTree],
    parser: impl FnOnce(&mut Tokens<'_>) -> Result<T>,
) -> Result<T> {
    let mut input = Tokens::new(tokens);
    let out = parser(&mut input)?;
    if !input.is_empty() {
        return Err(SpanError::at(&input, "`,` or `>`"));
    }
    Ok(out)
}

/// A segment; in an expression or a pattern only `::<` opens its arguments.
fn segment(input: &mut Tokens<'_>, expr: bool) -> Result<PathSegment> {
    let ident = crate::tokens::ident(input)?.clone();
    let turbofish = at_double_colon(input)
        && matches!(input.get(2), Some(TokenTree::Punct(p)) if p.as_char() == '<');
    let args = if turbofish {
        input.next_slice(2);
        generic_args(input, true)?
    } else if !expr && at_angle(input) {
        generic_args(input, false)?
    } else {
        GenericArgs::default()
    };
    Ok(PathSegment { ident, args })
}

fn segments(input: &mut Tokens<'_>, expr: bool) -> Result<Vec<PathSegment>> {
    let mut out = vec![segment(input, expr)?];
    while at_double_colon(input) && matches!(input.get(2), Some(TokenTree::Ident(_))) {
        input.next_slice(2);
        out.push(segment(input, expr)?);
    }
    Ok(out)
}

/// `<T as Trait>::`, already at the `<`.
fn qself(input: &mut Tokens<'_>) -> Result<QSelf> {
    let (inner, span) = angle_inner_tokens(input)?;
    let mut sub = Tokens::new(inner);
    let qself_ty = ty_tokens(&mut sub)?;
    let trait_ = match sub.first() {
        Some(TokenTree::Ident(i)) if i == "as" => {
            sub.next_token();
            Some(path_tokens(&mut sub)?)
        }
        _ => None,
    };
    if !sub.is_empty() {
        return Err(SpanError::at(&sub, "`as` or `>`"));
    }
    if !at_double_colon(input) {
        return Err(SpanError::at(input, "`::` after a qualified path"));
    }
    input.next_slice(2);
    Ok(QSelf {
        ty: Box::new(qself_ty),
        trait_,
        span,
    })
}

fn path_with(input: &mut Tokens<'_>, expr: bool) -> Result<Path> {
    if matches!(input.first(), Some(TokenTree::Punct(p)) if p.as_char() == '<') {
        let qself = qself(input)?;
        return Ok(Path {
            leading_colon: false,
            qself: Some(Box::new(qself)),
            segments: segments(input, expr)?,
        });
    }
    let leading_colon = at_double_colon(input);
    if leading_colon {
        input.next_slice(2);
    }
    Ok(Path {
        leading_colon,
        qself: None,
        segments: segments(input, expr)?,
    })
}

/// A path in type position, where `Vec<u8>` has arguments.
pub fn path(input: &mut Input<'_>) -> Result<Path> {
    crate::tokens::borrowed(input, path_tokens)
}

pub(crate) fn path_tokens(input: &mut Tokens<'_>) -> Result<Path> {
    path_with(input, false)
}

/// A path in an expression or a pattern: `x < y` is a comparison, and only `f::<T>` has arguments.
pub fn expr_path(input: &mut Input<'_>) -> Result<Path> {
    crate::tokens::borrowed(input, expr_path_tokens)
}

pub(crate) fn expr_path_tokens(input: &mut Tokens<'_>) -> Result<Path> {
    path_with(input, true)
}

/// Parse one generic argument, as in `Vec<T>`'s `T`, `Vec<'a>`'s `'a` or
/// `Vec<3>`'s `3`.
pub fn parse_generic_arg(tokens: TokenStream) -> Result<GenericArg> {
    let all = token_vec(crate::flatten_invisible_groups(tokens));
    let span = all
        .first()
        .map(TokenTree::span)
        .unwrap_or_else(Span::call_site);
    if all.is_empty() {
        return Err(SpanError::new(span, "generic argument"));
    }
    generic_arg(&Tokens::new(&all))
}

/// Parse a whole token stream as one path in type position.
pub fn parse_path(tokens: TokenStream) -> Result<Path> {
    crate::parse_stream_tokens(tokens, path_tokens)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(src: &str) -> Path {
        parse_path(src.parse().unwrap()).unwrap()
    }

    fn names(path: &Path) -> Vec<String> {
        path.idents().into_iter().map(|i| i.to_string()).collect()
    }

    #[test]
    fn segments_and_turbofish() {
        let path = p("std::collections::HashMap<String, Vec<u8>>");
        assert!(!path.leading_colon && path.qself.is_none());
        assert_eq!(
            names(&path),
            ["std", "collections", "HashMap", "String", "Vec", "u8"]
        );
        assert!(p("::core::marker::PhantomData<T>").leading_colon);

        let args = &p("Vec::<u8>").segments[0].args;
        assert!(args.bracketed && args.turbofish && args.args.len() == 1);
        let args = &p("f::<>").segments[0].args;
        assert!(args.bracketed && args.turbofish && args.is_empty());
    }

    #[test]
    fn generic_args_flags_round_trip() {
        use quote::ToTokens;

        for (src, emitted, bracketed, turbofish) in [
            ("Vec", "Vec", false, false),
            ("Vec<>", "Vec < >", true, false),
            ("Vec::<>", "Vec :: < >", true, true),
            ("Vec<T>", "Vec < T >", true, false),
            ("Vec::<T>", "Vec :: < T >", true, true),
        ] {
            let path = p(src);
            let args = &path.segments[0].args;
            assert_eq!(args.bracketed, bracketed, "{src}");
            assert_eq!(args.turbofish, turbofish, "{src}");
            assert_eq!(args.open_span.is_some(), bracketed, "{src}");
            assert_eq!(path.to_token_stream().to_string(), emitted, "{src}");
        }
    }

    #[test]
    fn only_a_turbofish_opens_arguments_in_an_expression() {
        let tokens: Vec<TokenTree> = "a < b"
            .parse::<TokenStream>()
            .unwrap()
            .into_iter()
            .collect();
        let mut input: Input<'_> = &tokens;
        let path = expr_path(&mut input).unwrap();
        assert!(path.segments[0].args.is_empty());
        assert_eq!(input.len(), 2);
    }

    #[test]
    fn argument_kinds() {
        let path = p("Iterator<'a, Item = u8, 3, _, { N + 1 }, -1, fn() -> u8>");
        let args = &path.segments[0].args.args;
        assert!(matches!(args[0], GenericArg::Lifetime(_)));
        assert!(
            matches!(&args[1], GenericArg::Binding(b) if b.ident == "Item" && b.args.is_empty())
        );
        assert!(matches!(args[2], GenericArg::Const(ConstArg::Lit(_))));
        assert!(matches!(args[3], GenericArg::Infer(_)));
        assert!(matches!(args[4], GenericArg::Const(ConstArg::Block { .. })));
        assert!(matches!(args[5], GenericArg::Const(ConstArg::Expr { .. })));
        // The `->` closes no angle.
        assert!(matches!(args[6], GenericArg::Type(Type::BareFn { .. })));
    }

    #[test]
    fn associated_items_with_their_own_arguments() {
        let path = p("ArraySize<ArrayType<T> = [T; N]>");
        let GenericArg::Binding(b) = &path.segments[0].args.args[0] else {
            panic!()
        };
        assert!(b.ident == "ArrayType" && b.args.args.len() == 1);
        assert!(matches!(b.value, Type::Array { .. }));

        let path = p("IdOrd<Key<'a>: Hash + Eq, Item: Clone, T::A>");
        let args = &path.segments[0].args.args;
        assert!(
            matches!(&args[0], GenericArg::Bound(b) if b.args.args.len() == 1 && b.bounds.len() == 2)
        );
        assert!(matches!(&args[1], GenericArg::Bound(b) if b.args.is_empty()));
        assert!(
            matches!(&p("Iterator<Item:>").segments[0].args.args[0], GenericArg::Bound(b) if b.bounds.is_empty())
        );
        assert!(matches!(&args[2], GenericArg::Type(Type::Path(_))));
    }

    #[test]
    fn deep_nesting_is_parsed_once() {
        let src = format!("{}u8{}", "UInt<".repeat(64), ", B1>".repeat(64));
        let path = p(&src);
        assert_eq!(path.idents().len(), 1 + 64 * 2);
    }

    #[test]
    fn qualified_paths() {
        let path = p("<Vec<T> as ::some::Trait<Item = u8>>::Assoc<'a>");
        let q = path.qself.as_ref().unwrap();
        assert!(matches!(*q.ty, Type::Path(_)));
        let trait_ = q.trait_.as_ref().unwrap();
        assert!(trait_.leading_colon && trait_.segments.len() == 2);
        assert_eq!(path.segments.len(), 1);
        assert_eq!(
            names(&path),
            ["Vec", "T", "some", "Trait", "Item", "u8", "Assoc", "a"]
        );

        let path = p("<T>::Assoc");
        assert!(path.qself.as_ref().unwrap().trait_.is_none());
    }

    #[test]
    fn a_single_segment_without_arguments_is_an_ident() {
        let path = p("T");
        assert!(path.is_ident("T"));
        assert!(!path.is_ident("U"));
        assert_eq!(path.get_ident().unwrap().to_string(), "T");

        for not_an_ident in ["Vec<T>", "a::T", "::T", "<T>::A", "T::U"] {
            assert!(p(not_an_ident).get_ident().is_none(), "{not_an_ident}");
        }
    }

    #[test]
    fn malformed_arguments_are_errors() {
        for bad in [
            "Vec<u8 u8>",
            "Vec<, u8>",
            "Vec<Item = >",
            "<T as>::A",
            "<T>",
        ] {
            assert!(parse_path(bad.parse().unwrap()).is_err(), "{bad}");
        }
    }

    #[test]
    fn a_braced_const_argument_ends_at_its_own_brace() {
        let path = p("UInt<{ 1 > 0 }, u8,>");
        assert!(matches!(
            &path.segments[0].args.args[..],
            [
                GenericArg::Const(ConstArg::Block { .. }),
                GenericArg::Type(_)
            ]
        ));
    }

    #[test]
    fn an_entry_point_splices_invisible_groups() {
        // A `$t:ty` fragment arrives as one invisible group.
        let arg = parse_generic_arg(crate::test_support::invisible("Vec<u8>")).unwrap();
        assert!(matches!(arg, GenericArg::Type(_)));
    }
}
