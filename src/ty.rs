//! Feature `types`: Rust types, as [`Type`].
//!
//! [`parse_type`] reads a whole stream, and [`ty()`] reads one type from a parser's input.
//! Emit a type with `quote!`, or keep the tokens it was written with, like [`Field::ty_tokens`](crate::derive::Field::ty_tokens).

use crate::*;

/// A path in a type, such as `std::vec::Vec<T>`.
#[derive(Debug, Clone)]
pub struct PathType {
    /// Whether it starts with `::`.
    pub leading_colon: bool,
    /// The segments between the `::`s.
    pub segments: Vec<PathSegment>,
}

/// One segment of a [`PathType`], with its generic arguments.
#[derive(Debug, Clone)]
pub struct PathSegment {
    /// The name.
    pub ident: Ident,
    /// What is inside `<...>`: lifetimes are [`Type::Lifetime`], and `Item = T` is [`Type::AssocBinding`].
    pub args: Vec<Type>,
}

/// A type.  Lifetimes are stored without their `'`.
#[derive(Debug, Clone)]
pub enum Type {
    /// `a::B<C>`.
    Path(PathType),
    /// `&'a mut T`.
    Ref {
        /// The lifetime, if one is written.
        lifetime: Option<Ident>,
        /// Whether it is `&mut`.
        mutable: bool,
        /// What it refers to.
        inner: Box<Type>,
    },
    /// `*const T` / `*mut T`.
    Ptr {
        /// Whether it is `*mut`.
        mutable: bool,
        /// What it points to.
        inner: Box<Type>,
    },
    /// The `Self` keyword in type position (`Self::Assoc` is a `Path`).
    SelfType,
    /// `(A, B)`, and `()`.
    Tuple(Vec<Type>),
    /// `[T; N]`.
    Array {
        /// The element type.
        elem: Box<Type>,
        /// The length as written; [`Type::array_len`] parses it.
        len: TokenStream,
    },
    /// `[T]`, as distinct from the counted `Array`.
    Slice(Box<Type>),
    /// A macro invocation in type position: `m!(...)`, `m!{...}`, `m![...]`.
    Macro {
        /// The macro's name.
        path: PathType,
        /// The `!`.
        bang: Span,
        /// The group after the `!`, with its delimiters.
        args: TokenStream,
    },
    /// `unsafe extern "C" fn(A) -> B`.  Parameter names are dropped: they are
    /// not part of the type.
    BareFn {
        /// Whether it is `unsafe`.
        unsafety: bool,
        /// The `extern`, if written.
        abi: Option<FnAbi>,
        /// The parameter types.
        inputs: Vec<Type>,
        /// The type after `->`.
        output: Option<Box<Type>>,
    },
    /// A parenthesized trait bound: `Fn(&'a str) -> bool`.
    TraitFn {
        /// The trait: `Fn`, `FnMut`, `FnOnce` or another path.
        path: PathType,
        /// The parameter types.
        inputs: Vec<Type>,
        /// The type after `->`.
        output: Option<Box<Type>>,
    },
    /// An associated binding `Item = u8` inside generic arguments.
    AssocBinding {
        /// The associated type's name.
        ident: Ident,
        /// The type it is bound to.
        value: Box<Type>,
    },
    /// `for<'a> T`: a higher-ranked type (usually a fn pointer or trait bound).
    Forall {
        /// The lifetimes in `for<...>`.
        lifetimes: Vec<Ident>,
        /// What they apply to.
        inner: Box<Type>,
    },
    /// `'a`, used in bound lists.
    Lifetime(Ident),
    /// `?Trait`, used in bound lists.
    Maybe(Box<Type>),
    /// `<T as Trait>::Assoc`: a qualified path in type position.
    Qualified {
        /// Whether the trait path starts with `::`.
        leading_colon: bool,
        /// The type before `as`.
        qself: Box<Type>,
        /// The trait after `as`; `None` for `<T>::Assoc`.
        trait_path: Option<PathType>,
        /// What follows `>::`.
        assoc: PathType,
    },
    /// `dyn A + B`, with its bounds.
    TraitObject(Vec<Type>),
    /// `impl A + B`, with its bounds.
    ImplTrait(Vec<Type>),
    /// `(T)`.
    Paren(Box<Type>),
    /// `!`.
    Never,
    /// `_`.
    Infer,
    /// Anything outside the subset, kept verbatim.
    Opaque(TokenStream),
}

/// The `extern "C"` of a fn pointer; the name is optional.
#[derive(Debug, Clone)]
pub struct FnAbi {
    /// The `extern`.
    pub span: Span,
    /// The string after it.
    pub name: Option<Literal>,
}

impl Type {
    /// Every identifier in the type, lifetimes included, to find which type parameters it uses.
    pub fn idents(&self) -> Vec<Ident> {
        let mut out = Vec::new();
        self.collect_idents(&mut out);
        out
    }

    fn collect_idents(&self, out: &mut Vec<Ident>) {
        match self {
            Type::Path(p) => collect_path_idents(p, out),
            Type::Ref {
                lifetime, inner, ..
            } => {
                if let Some(l) = lifetime {
                    out.push(l.clone());
                }
                inner.collect_idents(out);
            }
            Type::Ptr { inner, .. } | Type::Slice(inner) | Type::Paren(inner) => {
                inner.collect_idents(out)
            }
            Type::SelfType => out.push(Ident::new("Self", Span::call_site())),
            Type::Macro { path, args, .. } => {
                collect_path_idents(path, out);
                idents_from_tokens(args, out);
            }
            Type::Tuple(tys) | Type::TraitObject(tys) | Type::ImplTrait(tys) => {
                for ty in tys {
                    ty.collect_idents(out);
                }
            }
            Type::Array { elem, len } => {
                elem.collect_idents(out);
                match parse_array_len(len.clone()) {
                    Ok(len) => len.collect_idents(out),
                    Err(_) => idents_from_tokens(len, out),
                }
            }
            Type::BareFn { inputs, output, .. } => {
                for ty in inputs {
                    ty.collect_idents(out);
                }
                if let Some(out_ty) = output {
                    out_ty.collect_idents(out);
                }
            }
            Type::TraitFn {
                path,
                inputs,
                output,
            } => {
                collect_path_idents(path, out);
                for ty in inputs {
                    ty.collect_idents(out);
                }
                if let Some(out_ty) = output {
                    out_ty.collect_idents(out);
                }
            }
            Type::AssocBinding { ident, value } => {
                out.push(ident.clone());
                value.collect_idents(out);
            }
            Type::Forall { lifetimes, inner } => {
                out.extend(lifetimes.iter().cloned());
                inner.collect_idents(out);
            }
            Type::Lifetime(ident) => out.push(ident.clone()),
            Type::Maybe(inner) => inner.collect_idents(out),
            Type::Qualified {
                qself,
                trait_path,
                assoc,
                ..
            } => {
                qself.collect_idents(out);
                if let Some(path) = trait_path {
                    collect_path_idents(path, out);
                }
                collect_path_idents(assoc, out);
            }
            Type::Opaque(ts) => idents_from_tokens(ts, out),
            Type::Never | Type::Infer => {}
        }
    }

    /// The span of its first name or nested type: for `&T`, `T`'s.  The call site for
    /// `Self`, `!`, `_` and `()`.  [`Field::ty_tokens`](crate::derive::Field::ty_tokens) keeps every span.
    pub fn span(&self) -> Span {
        match self {
            Type::Path(p) => p
                .segments
                .first()
                .map(|s| s.ident.span())
                .unwrap_or_else(Span::call_site),
            Type::Ref { inner, .. }
            | Type::Ptr { inner, .. }
            | Type::Array { elem: inner, .. }
            | Type::Slice(inner)
            | Type::Paren(inner) => inner.span(),
            Type::SelfType => Span::call_site(),
            Type::Macro { bang, .. } => *bang,
            Type::AssocBinding { ident, .. } | Type::Lifetime(ident) => ident.span(),
            Type::Forall { inner, .. } | Type::Maybe(inner) => inner.span(),
            Type::Qualified { qself, .. } => qself.span(),
            Type::Tuple(tys) | Type::TraitObject(tys) | Type::ImplTrait(tys) => {
                tys.first().map(Type::span).unwrap_or_else(Span::call_site)
            }
            Type::BareFn { inputs, .. } | Type::TraitFn { inputs, .. } => inputs
                .first()
                .map(Type::span)
                .unwrap_or_else(Span::call_site),
            Type::Opaque(ts) => ts
                .clone()
                .into_iter()
                .next()
                .map(|tt| tt.span())
                .unwrap_or_else(Span::call_site),
            Type::Never | Type::Infer => Span::call_site(),
        }
    }

    /// The structured length of an `Array` type, if this is one.
    pub fn array_len(&self) -> Option<ArrayLen> {
        match self {
            Type::Array { len, .. } => parse_array_len(len.clone()).ok(),
            _ => None,
        }
    }
}

/// The length of a counted array `[T; N]`, parsed into its basic shape.
///
/// A literal, a path-like constant, a braced const block, an invocation or a
/// binary expression is recognised; anything else stays verbatim in `Opaque`.
#[derive(Debug, Clone)]
pub enum ArrayLen {
    /// `3`.
    Lit(Literal),
    /// `N` or `Self::LEN`.
    Path(PathType),
    /// The tokens *inside* `{ ... }`.
    ConstBlock(TokenStream),
    /// `lhs op rhs`, for a one-character operator.
    Binary {
        /// The operator.
        op: char,
        /// The left operand.
        lhs: Box<ArrayLen>,
        /// The right operand.
        rhs: Box<ArrayLen>,
    },
    /// `m!(...)`.
    Macro {
        /// The macro's name.
        path: PathType,
        /// The `!`.
        bang: Span,
        /// The group after the `!`.
        args: TokenStream,
    },
    /// Anything else, as written.
    Opaque(TokenStream),
}

impl ArrayLen {
    /// Every identifier in it.
    pub fn idents(&self) -> Vec<Ident> {
        let mut out = Vec::new();
        self.collect_idents(&mut out);
        out
    }

    fn collect_idents(&self, out: &mut Vec<Ident>) {
        match self {
            ArrayLen::Lit(_) => {}
            ArrayLen::Path(path) => collect_path_idents(path, out),
            ArrayLen::ConstBlock(tokens) => idents_from_tokens(tokens, out),
            ArrayLen::Binary { lhs, rhs, .. } => {
                lhs.collect_idents(out);
                rhs.collect_idents(out);
            }
            ArrayLen::Macro { path, args, .. } => {
                collect_path_idents(path, out);
                idents_from_tokens(args, out);
            }
            ArrayLen::Opaque(tokens) => idents_from_tokens(tokens, out),
        }
    }

    /// The span of its first token.
    pub fn span(&self) -> Span {
        match self {
            ArrayLen::Lit(lit) => lit.span(),
            ArrayLen::Path(path) => path
                .segments
                .first()
                .map(|s| s.ident.span())
                .unwrap_or_else(Span::call_site),
            ArrayLen::ConstBlock(tokens)
            | ArrayLen::Macro { args: tokens, .. }
            | ArrayLen::Opaque(tokens) => tokens
                .clone()
                .into_iter()
                .next()
                .map(|tt| tt.span())
                .unwrap_or_else(Span::call_site),
            ArrayLen::Binary { lhs, .. } => lhs.span(),
        }
    }
}

/// Lifetime tokens are `'` + ident in proc-macro2.
fn lifetime(input: &mut Input<'_>) -> Result<Ident> {
    if !matches!(input.first(), Some(TokenTree::Punct(p)) if p.as_char() == '\'') {
        return Err(SpanError::at(&*input, "lifetime"));
    }
    *input = &input[1..];
    ident(input)
}

fn is_punct(tt: &TokenTree, c: char) -> bool {
    matches!(tt, TokenTree::Punct(p) if p.as_char() == c)
}

fn is_kw(tt: &TokenTree, kw: &str) -> bool {
    matches!(tt, TokenTree::Ident(i) if i == kw)
}

/// Collect every identifier in a token stream, including inside groups.
fn idents_from_tokens(tokens: &TokenStream, out: &mut Vec<Ident>) {
    for tt in tokens.clone() {
        match tt {
            TokenTree::Ident(i) => out.push(i),
            TokenTree::Group(g) => idents_from_tokens(&g.stream(), out),
            _ => {}
        }
    }
}

fn collect_path_idents(path: &PathType, out: &mut Vec<Ident>) {
    for seg in &path.segments {
        out.push(seg.ident.clone());
        for arg in &seg.args {
            arg.collect_idents(out);
        }
    }
}

fn comma_separated_types(input: &mut Input<'_>) -> Result<Vec<Type>> {
    let mut out = Vec::new();
    for part in split_commas(input) {
        if part.is_empty() {
            continue;
        }
        let mut part: Input<'_> = &part;
        out.push(ty(&mut part)?);
        if !part.is_empty() {
            return Err(SpanError::at(&part, "`,`"));
        }
    }
    // The list parser consumes the whole slice it was handed.
    *input = &[];
    Ok(out)
}

/// The parameters of a fn pointer; each may be named (`x: u8`).
fn bare_fn_params(input: &mut Input<'_>) -> Result<Vec<Type>> {
    let mut out = Vec::new();
    for part in split_commas(input) {
        if part.is_empty() {
            continue;
        }
        let mut part: Input<'_> = &part;
        if let [TokenTree::Ident(_), colon, rest @ ..] = part {
            // `x: T` and `x: ::a::T`, but not the path `x::T`.
            let colons = rest.iter().take_while(|tt| is_punct(tt, ':')).count();
            if is_punct(colon, ':') && colons != 1 {
                part = rest;
            }
        }
        out.push(ty(&mut part)?);
        if !part.is_empty() {
            return Err(SpanError::at(&part, "`,`"));
        }
    }
    *input = &[];
    Ok(out)
}

/// `(A, B) -> C`, after `fn`.
fn bare_fn(input: &mut Input<'_>) -> Result<Type> {
    let unsafety = input.first().is_some_and(|tt| is_kw(tt, "unsafe"));
    if unsafety {
        *input = &input[1..];
    }
    let mut abi = None;
    if let Some(tt) = input.first().filter(|tt| is_kw(tt, "extern")) {
        let span = tt.span();
        *input = &input[1..];
        let name = match input.first() {
            Some(TokenTree::Literal(lit)) => {
                *input = &input[1..];
                Some(lit.clone())
            }
            _ => None,
        };
        abi = Some(FnAbi { span, name });
    }
    keyword("fn").parse_next(input)?;
    let inputs = group_with(Delimiter::Parenthesis, bare_fn_params)(input)?;
    Ok(Type::BareFn {
        unsafety,
        abi,
        inputs,
        output: return_type(input)?,
    })
}

/// An optional `-> T`.
pub(crate) fn return_type(input: &mut Input<'_>) -> Result<Option<Box<Type>>> {
    if input.len() >= 2 && is_punct(&input[0], '-') && is_punct(&input[1], '>') {
        *input = &input[2..];
        Ok(Some(Box::new(ty(input)?)))
    } else {
        Ok(None)
    }
}

#[cfg(not(feature = "paths"))]
fn path_segment(input: &mut Input<'_>) -> Result<PathSegment> {
    let name = ident(input)?;
    let args = if input.first().is_some_and(|tt| is_punct(tt, '<')) {
        let inner = angle_args(input)?;
        let sub: Input<'_> = &inner;
        parse_type_args(sub)?
    } else {
        Vec::new()
    };
    Ok(PathSegment { ident: name, args })
}

/// Parse the comma-separated arguments of a path segment.  Bindings such as
/// `Item = u8` are first-class `Type::AssocBinding` values; other argument
/// kinds fall back to their type or opaque representation.
#[cfg(not(feature = "paths"))]
fn parse_type_args(tokens: &[TokenTree]) -> Result<Vec<Type>> {
    let mut out = Vec::new();
    for part in split_commas(tokens) {
        if part.is_empty() {
            continue;
        }
        // A top-level `name = value` is an associated binding.
        let mut eq = None;
        let mut angles = 0i32;
        for (i, tt) in part.iter().enumerate() {
            if let TokenTree::Punct(p) = tt {
                match p.as_char() {
                    '<' => angles += 1,
                    '>' => angles -= 1,
                    '=' if angles == 0 => {
                        eq = Some(i);
                        break;
                    }
                    _ => {}
                }
            }
        }
        if let Some(pos) = eq {
            if pos == 1 && matches!(part[0], TokenTree::Ident(_)) {
                let TokenTree::Ident(name) = &part[0] else {
                    unreachable!()
                };
                let value_tokens: TokenStream = part[pos + 1..].iter().cloned().collect();
                let value = match parse_stream(value_tokens.clone(), ty) {
                    Ok(value) => value,
                    Err(_) => Type::Opaque(value_tokens),
                };
                out.push(Type::AssocBinding {
                    ident: name.clone(),
                    value: Box::new(value),
                });
                continue;
            }
        }
        let mut sub: Input<'_> = &part;
        out.push(ty(&mut sub)?);
    }
    Ok(out)
}

#[cfg(not(feature = "paths"))]
pub fn path_type(input: &mut Input<'_>) -> Result<PathType> {
    let leading_colon = input.len() >= 2 && is_punct(&input[0], ':') && is_punct(&input[1], ':');
    if leading_colon {
        *input = &input[2..];
    }
    let mut segments = vec![path_segment(input)?];
    while input.len() >= 2 && is_punct(&input[0], ':') && is_punct(&input[1], ':') {
        *input = &input[2..];
        segments.push(path_segment(input)?);
    }
    Ok(PathType {
        leading_colon,
        segments,
    })
}

/// Parse a type argument's tokens with `ty`, keeping unknown syntax opaque.
fn arg_to_type(tokens: &TokenStream) -> Result<Type> {
    match parse_stream(tokens.clone(), ty) {
        Ok(t) => Ok(t),
        Err(_) => Ok(Type::Opaque(tokens.clone())),
    }
}

#[cfg(feature = "paths")]
fn mapped_to_type(arg: crate::path::MappedArg<Type>) -> Type {
    use crate::path::MappedArg;
    match arg {
        MappedArg::Lifetime(i) => Type::Lifetime(i),
        MappedArg::Type(t) => t,
        MappedArg::Const(c) => Type::Opaque(c.tokens()),
        MappedArg::Binding(b) => {
            let value = arg_to_type(&b.value).unwrap_or_else(|_| Type::Opaque(b.value.clone()));
            Type::AssocBinding {
                ident: b.ident,
                value: Box::new(value),
            }
        }
        MappedArg::Infer(_) => Type::Infer,
    }
}

#[cfg(feature = "paths")]
fn convert_segment(seg: &crate::path::PathSegment) -> Result<PathSegment> {
    let args = seg
        .args
        .map_types(arg_to_type)?
        .into_iter()
        .map(mapped_to_type)
        .collect();
    Ok(PathSegment {
        ident: seg.ident.clone(),
        args,
    })
}

#[cfg(feature = "paths")]
fn convert_path(path: &crate::path::Path) -> Result<PathType> {
    // For a qualified path the trait segments are also present in `segments`;
    // callers of `path_type` only see the part after `<..>`.
    let skip = path.qself.as_ref().map_or(0, |q| q.position);
    let segments = path
        .segments
        .iter()
        .skip(skip)
        .map(convert_segment)
        .collect::<Result<Vec<_>>>()?;
    Ok(PathType {
        leading_colon: path.leading_colon,
        segments,
    })
}

/// `path_type` backed by the shared path grammar (full-feature builds).
#[cfg(feature = "paths")]
pub fn path_type(input: &mut Input<'_>) -> Result<PathType> {
    convert_path(&crate::path::path(input)?)
}

#[cfg(feature = "paths")]
fn qualified_type(input: &mut Input<'_>) -> Result<Type> {
    let path = crate::path::path(input)?;
    let Some(q) = &path.qself else {
        return Err(SpanError::at(&*input, "qualified path"));
    };
    let qself = arg_to_type(&q.ty).unwrap_or_else(|_| Type::Opaque(q.ty.clone()));
    let trait_path = if q.trait_path.is_empty() {
        None
    } else {
        let segments = q
            .trait_path
            .iter()
            .map(convert_segment)
            .collect::<Result<Vec<_>>>()?;
        Some(PathType {
            leading_colon: q.trait_leading_colon,
            segments,
        })
    };
    let segments = path
        .segments
        .iter()
        .skip(q.position)
        .map(convert_segment)
        .collect::<Result<Vec<_>>>()?;
    Ok(Type::Qualified {
        leading_colon: path.leading_colon,
        qself: Box::new(qself),
        trait_path,
        assoc: PathType {
            leading_colon: false,
            segments,
        },
    })
}

/// `types`-only builds get a small local qualified-path parser.
#[cfg(not(feature = "paths"))]
fn qualified_type(input: &mut Input<'_>) -> Result<Type> {
    let inner = angle_args(input)?;
    if input.len() < 2 || !is_punct(&input[0], ':') || !is_punct(&input[1], ':') {
        return Err(SpanError::at(&*input, "`::` after qualified path"));
    }
    *input = &input[2..];
    let mut as_pos = None;
    let mut angles = 0i32;
    for (i, tt) in inner.iter().enumerate() {
        if let TokenTree::Punct(p) = tt {
            match p.as_char() {
                '<' => angles += 1,
                '>' => angles -= 1,
                _ => {}
            }
        } else if angles == 0 && is_kw(tt, "as") {
            as_pos = Some(i);
            break;
        }
    }
    let (q_tokens, trait_tokens) = match as_pos {
        Some(i) => (&inner[..i], &inner[i + 1..]),
        None => (&inner[..], &inner[inner.len()..]),
    };
    let qself = if q_tokens.is_empty() {
        Type::Opaque(TokenStream::new())
    } else {
        let ts: TokenStream = q_tokens.iter().cloned().collect();
        arg_to_type(&ts).unwrap_or_else(|_| Type::Opaque(ts))
    };
    let trait_path = if trait_tokens.is_empty() {
        None
    } else {
        let mut sub: Input<'_> = trait_tokens;
        Some(path_type(&mut sub)?)
    };
    let assoc = path_type(input)?;
    Ok(Type::Qualified {
        leading_colon: false,
        qself: Box::new(qself),
        trait_path,
        assoc,
    })
}

/// Parse an array-length expression into a small AST.
pub fn parse_array_len(tokens: TokenStream) -> Result<ArrayLen> {
    let parts: Vec<TokenTree> = tokens.into_iter().collect();
    array_len_from_slice(&parts)
}

fn array_len_from_slice(parts: &[TokenTree]) -> Result<ArrayLen> {
    if parts.is_empty() {
        return Ok(ArrayLen::Opaque(TokenStream::new()));
    }
    // The rightmost top-level binary operator binds weakest, so split there
    // to get a left-associated tree (`N + 1 * 2` -> `(N + 1) * 2`).
    if let Some((pos, op)) = find_binop(parts) {
        let lhs = array_len_from_slice(&parts[..pos])?;
        let rhs = array_len_from_slice(&parts[pos + 1..])?;
        return Ok(ArrayLen::Binary {
            op,
            lhs: Box::new(lhs),
            rhs: Box::new(rhs),
        });
    }
    if parts.len() == 1 {
        match &parts[0] {
            TokenTree::Literal(l) => return Ok(ArrayLen::Lit(l.clone())),
            TokenTree::Group(g) if g.delimiter() == Delimiter::Brace => {
                return Ok(ArrayLen::ConstBlock(g.stream()))
            }
            _ => {}
        }
    }
    if matches!(parts[0], TokenTree::Ident(_)) || is_punct(&parts[0], ':') {
        let mut input: Input<'_> = parts;
        if let Ok(path) = path_type(&mut input) {
            if input.first().is_some_and(|tt| is_punct(tt, '!')) {
                let bang = input[0].span();
                input = &input[1..];
                if let Some(TokenTree::Group(g)) = input.first() {
                    let args = g.stream();
                    input = &input[1..];
                    if input.is_empty() {
                        return Ok(ArrayLen::Macro { path, bang, args });
                    }
                }
            } else if input.is_empty() {
                return Ok(ArrayLen::Path(path));
            }
        }
    }
    let mut out = TokenStream::new();
    out.extend(parts.iter().cloned());
    Ok(ArrayLen::Opaque(out))
}

/// Find the rightmost top-level binary operator in an array-length token run.
fn find_binop(parts: &[TokenTree]) -> Option<(usize, char)> {
    let ops = "+-*/%&|^";
    let mut angles = 0i32;
    let mut found = None;
    for (i, tt) in parts.iter().enumerate() {
        if let TokenTree::Punct(p) = tt {
            let c = p.as_char();
            match c {
                '<' => angles += 1,
                '>' => angles -= 1,
                _ if angles == 0 && ops.contains(c) => {
                    // A unary sign at the start or right after another
                    // operator is not a binary operator.
                    let prev_is_op = i > 0
                        && matches!(&parts[i - 1], TokenTree::Punct(prev) if ops.contains(prev.as_char()));
                    if i > 0 && !prev_is_op {
                        found = Some((i, c));
                    }
                }
                _ => {}
            }
        }
    }
    found
}

/// Parse one bound: a lifetime, an optional `?` trait, or an ordinary type.
fn one_bound(input: &mut Input<'_>) -> Result<Type> {
    if input.first().is_some_and(|tt| is_punct(tt, '\'')) {
        return Ok(Type::Lifetime(lifetime(input)?));
    }
    if input.first().is_some_and(|tt| is_punct(tt, '?')) {
        *input = &input[1..];
        return Ok(Type::Maybe(Box::new(ty(input)?)));
    }
    ty(input)
}

/// Parse a `+`-separated bound list; lifetimes may appear anywhere in it.
pub fn bounds(input: &mut Input<'_>) -> Result<Vec<Type>> {
    let mut out = vec![one_bound(input)?];
    while input.first().is_some_and(|tt| is_punct(tt, '+')) {
        *input = &input[1..];
        // A trailing `+` is legal before `>` or the end of a list.
        if input.is_empty()
            || input
                .first()
                .is_some_and(|tt| is_punct(tt, '>') || is_punct(tt, ','))
        {
            break;
        }
        out.push(one_bound(input)?);
    }
    Ok(out)
}

/// Parse `for<'a, 'b> T` in type position.
fn for_type(input: &mut Input<'_>) -> Result<Type> {
    *input = &input[1..]; // `for`
    if !input.first().is_some_and(|tt| is_punct(tt, '<')) {
        return Err(SpanError::at(&*input, "`<` after `for`"));
    }
    let inner = angle_args(input)?;
    let mut lifetimes = Vec::new();
    for part in split_commas(&inner) {
        if part.len() < 2 || !is_punct(&part[0], '\'') {
            return Err(SpanError::at(&part.as_slice(), "lifetime parameter"));
        }
        let mut sub: Input<'_> = &part[1..];
        lifetimes.push(ident(&mut sub)?);
    }
    Ok(Type::Forall {
        lifetimes,
        inner: Box::new(ty(input)?),
    })
}

/// Parse a path in type position, promoting a trailing `!` group to `Macro`.
fn path_or_macro_type(input: &mut Input<'_>) -> Result<Type> {
    // Bare `Self` is a first-class type; `Self::Assoc` stays a path.
    if input.first().is_some_and(|tt| is_kw(tt, "Self"))
        && !input.get(1).is_some_and(|tt| is_punct(tt, ':'))
    {
        *input = &input[1..];
        return Ok(Type::SelfType);
    }
    let path = path_type(input)?;
    if input.first().is_some_and(|tt| is_punct(tt, '!')) {
        let bang = input[0].span();
        *input = &input[1..];
        let Some(TokenTree::Group(group)) = input.first() else {
            return Err(SpanError::at(&*input, "macro arguments"));
        };
        let args = group.stream();
        *input = &input[1..];
        Ok(Type::Macro { path, bang, args })
    } else if input.first().is_some_and(
        |tt| matches!(tt, TokenTree::Group(g) if g.delimiter() == Delimiter::Parenthesis),
    ) {
        // `Fn(A) -> B` and friends: a parenthesized trait bound.
        let inputs = group_with(Delimiter::Parenthesis, |input: &mut Input<'_>| {
            comma_separated_types(input)
        })(input)?;
        let output = return_type(input)?;
        Ok(Type::TraitFn {
            path,
            inputs,
            output,
        })
    } else {
        Ok(Type::Path(path))
    }
}

/// Parse one type from the subset.
pub fn ty(input: &mut Input<'_>) -> Result<Type> {
    match input.first() {
        Some(TokenTree::Punct(p)) if p.as_char() == '&' => {
            *input = &input[1..];
            let lt = if input.first().is_some_and(|tt| is_punct(tt, '\'')) {
                Some(lifetime(input)?)
            } else {
                None
            };
            let mutable = if input
                .first()
                .is_some_and(|tt| matches!(tt, TokenTree::Ident(i) if i == "mut"))
            {
                *input = &input[1..];
                true
            } else {
                false
            };
            Ok(Type::Ref {
                lifetime: lt,
                mutable,
                inner: Box::new(ty(input)?),
            })
        }
        Some(TokenTree::Punct(p)) if p.as_char() == '*' => {
            *input = &input[1..];
            let mutable = match input.first() {
                Some(tt) if is_kw(tt, "mut") => {
                    *input = &input[1..];
                    true
                }
                Some(tt) if is_kw(tt, "const") => {
                    *input = &input[1..];
                    false
                }
                _ => return Err(SpanError::at(&*input, "`const` or `mut` after `*`")),
            };
            Ok(Type::Ptr {
                mutable,
                inner: Box::new(ty(input)?),
            })
        }
        Some(TokenTree::Group(g)) if g.delimiter() == Delimiter::Parenthesis => {
            let (mut tys, trailing_comma) =
                group_with(Delimiter::Parenthesis, |input: &mut Input<'_>| {
                    let trailing_comma = input.last().is_some_and(|tt| is_punct(tt, ','));
                    Ok((comma_separated_types(input)?, trailing_comma))
                })(input)?;
            Ok(if tys.len() == 1 && !trailing_comma {
                Type::Paren(Box::new(tys.remove(0)))
            } else {
                Type::Tuple(tys)
            })
        }
        Some(TokenTree::Group(g)) if g.delimiter() == Delimiter::Bracket => {
            let (elem, len): (Type, Option<TokenStream>) =
                group_with(Delimiter::Bracket, |input: &mut Input<'_>| {
                    let elem = ty(input)?;
                    if input.first().is_some_and(|tt| is_punct(tt, ';')) {
                        *input = &input[1..];
                        let mut len = TokenStream::new();
                        len.extend(input.iter().cloned());
                        *input = &[];
                        Ok((elem, Some(len)))
                    } else {
                        Ok((elem, None))
                    }
                })(input)?;
            Ok(match len {
                Some(len) => Type::Array {
                    elem: Box::new(elem),
                    len,
                },
                None => Type::Slice(Box::new(elem)),
            })
        }
        Some(TokenTree::Punct(p)) if p.as_char() == '!' => {
            *input = &input[1..];
            Ok(Type::Never)
        }
        Some(TokenTree::Punct(p)) if p.as_char() == '_' => {
            *input = &input[1..];
            Ok(Type::Infer)
        }
        // proc-macro2 lexes `_` as an identifier.
        Some(TokenTree::Ident(i)) if i == "_" => {
            *input = &input[1..];
            Ok(Type::Infer)
        }
        Some(TokenTree::Punct(p)) if p.as_char() == '<' => qualified_type(input),
        Some(TokenTree::Ident(i)) if i == "for" => for_type(input),
        Some(TokenTree::Ident(i)) if i == "fn" || i == "unsafe" || i == "extern" => bare_fn(input),
        Some(TokenTree::Punct(p)) if p.as_char() == '\'' => lifetime(input).map(Type::Lifetime),
        Some(TokenTree::Ident(i)) if i == "dyn" || i == "impl" => {
            let is_dyn = i == "dyn";
            *input = &input[1..];
            let list = bounds(input)?;
            Ok(if is_dyn {
                Type::TraitObject(list)
            } else {
                Type::ImplTrait(list)
            })
        }
        Some(TokenTree::Ident(_)) => path_or_macro_type(input),
        Some(TokenTree::Punct(p)) if p.as_char() == ':' => path_or_macro_type(input),
        _ => Ok(Type::Opaque(raw_until_comma(input)?)),
    }
}

/// Parse a standalone type token stream.
pub fn parse_type(tokens: TokenStream) -> Result<Type> {
    parse_stream(tokens, ty)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paths_and_generics() {
        let ty = parse_type(
            "std::collections::HashMap<String, Vec<u8>>"
                .parse()
                .unwrap(),
        )
        .unwrap();
        let names: Vec<String> = ty.idents().into_iter().map(|i| i.to_string()).collect();
        assert_eq!(
            names,
            ["std", "collections", "HashMap", "String", "Vec", "u8"]
        );
    }

    #[test]
    fn refs_tuples_arrays() {
        parse_type("&'a mut [u8; 32]".parse().unwrap()).unwrap();
        parse_type("(u32, String, ())".parse().unwrap()).unwrap();
        let ty = parse_type("Option<Box<dyn Trait + Send>>".parse().unwrap()).unwrap();
        let names: Vec<String> = ty.idents().into_iter().map(|i| i.to_string()).collect();
        assert_eq!(names, ["Option", "Box", "Trait", "Send"]);
    }

    #[test]
    fn bare_fn_and_never() {
        parse_type("fn(u8, &str) -> bool".parse().unwrap()).unwrap();
        assert!(matches!(
            parse_type("!".parse().unwrap()).unwrap(),
            Type::Never
        ));
    }

    fn names(ty: &Type) -> Vec<String> {
        ty.idents().into_iter().map(|i| i.to_string()).collect()
    }

    #[test]
    fn raw_pointers() {
        let ty = parse_type("*const u8".parse().unwrap()).unwrap();
        assert!(matches!(ty, Type::Ptr { mutable: false, .. }));
        assert_eq!(names(&ty), ["u8"]);

        let ty = parse_type("*mut Vec<u8>".parse().unwrap()).unwrap();
        assert!(matches!(ty, Type::Ptr { mutable: true, .. }));
        assert_eq!(names(&ty), ["Vec", "u8"]);

        let ty = parse_type("&'a *const [u8]".parse().unwrap()).unwrap();
        assert!(matches!(
            ty,
            Type::Ref {
                ref inner,
                ..
            } if matches!(inner.as_ref(), Type::Ptr { .. })
        ));
        assert_eq!(names(&ty), ["a", "u8"]);
    }

    #[test]
    fn self_and_slices() {
        assert!(matches!(
            parse_type("Self".parse().unwrap()).unwrap(),
            Type::SelfType
        ));
        let ty = parse_type("Self::Assoc".parse().unwrap()).unwrap();
        assert!(matches!(ty, Type::Path(_)));
        assert_eq!(names(&ty), ["Self", "Assoc"]);

        let ty = parse_type("[u8]".parse().unwrap()).unwrap();
        assert!(matches!(ty, Type::Slice(_)));
        assert_eq!(names(&ty), ["u8"]);

        let ty = parse_type("&mut [Option<T>]".parse().unwrap()).unwrap();
        assert!(matches!(
            ty,
            Type::Ref {
                ref inner,
                ..
            } if matches!(inner.as_ref(), Type::Slice(_))
        ));
        assert_eq!(names(&ty), ["Option", "T"]);
    }

    #[test]
    fn macro_types() {
        let ty = parse_type("m!{}".parse().unwrap()).unwrap();
        assert!(matches!(ty, Type::Macro { .. }));

        let ty = parse_type("foo::bar!(T)".parse().unwrap()).unwrap();
        match &ty {
            Type::Macro { path, args, .. } => {
                assert_eq!(names(&Type::Path(path.clone())), ["foo", "bar"]);
                assert_eq!(args.to_string(), "T");
            }
            _ => panic!("expected macro type"),
        }
        assert_eq!(names(&ty), ["foo", "bar", "T"]);

        let ty = parse_type("m![u8; 4]".parse().unwrap()).unwrap();
        assert!(matches!(ty, Type::Macro { .. }));
        assert_eq!(names(&ty), ["m", "u8"]);
    }

    #[test]
    fn associated_bindings_in_bounds() {
        let ty = parse_type("impl Iterator<Item = u8> + Send".parse().unwrap()).unwrap();
        match &ty {
            Type::ImplTrait(bounds) => {
                assert_eq!(bounds.len(), 2);
                assert!(matches!(
                    &bounds[0],
                    Type::Path(p) if matches!(&p.segments[0].args[0], Type::AssocBinding { .. })
                ));
            }
            _ => panic!("expected impl trait"),
        }
        assert_eq!(names(&ty), ["Iterator", "Item", "u8", "Send"]);

        let ty = parse_type("dyn Trait<Assoc = Vec<u8>> + 'a".parse().unwrap()).unwrap();
        match &ty {
            Type::TraitObject(bounds) => assert_eq!(bounds.len(), 2),
            _ => panic!("expected trait object"),
        }
        assert_eq!(names(&ty), ["Trait", "Assoc", "Vec", "u8", "a"]);

        let ty = parse_type("Option<Item = T>".parse().unwrap()).unwrap();
        assert!(matches!(ty, Type::Path(_)));
        assert_eq!(names(&ty), ["Option", "Item", "T"]);
    }

    #[test]
    fn higher_ranked_and_maybe_bounds() {
        let ty = parse_type("for<'a> fn(&'a str) -> &'a str".parse().unwrap()).unwrap();
        match &ty {
            Type::Forall { lifetimes, inner } => {
                assert_eq!(lifetimes.len(), 1);
                assert_eq!(lifetimes[0].to_string(), "a");
                assert!(matches!(inner.as_ref(), Type::BareFn { .. }));
            }
            _ => panic!("expected HRTB"),
        }
        // The HRTB lifetime, then each `&'a str`'s lifetime and path ident.
        assert_eq!(names(&ty), ["a", "a", "str", "a", "str"]);

        let ty = parse_type("dyn for<'a> Fn(&'a str) + Send".parse().unwrap()).unwrap();
        match &ty {
            Type::TraitObject(bounds) => {
                assert_eq!(bounds.len(), 2);
                assert!(matches!(
                    &bounds[0],
                    Type::Forall { inner, .. }
                        if matches!(inner.as_ref(), Type::TraitFn { .. })
                ));
            }
            _ => panic!("expected trait object"),
        }
        assert_eq!(names(&ty), ["a", "Fn", "a", "str", "Send"]);

        let ty = parse_type("dyn Trait + ?Sized + 'a".parse().unwrap()).unwrap();
        match &ty {
            Type::TraitObject(bounds) => {
                assert_eq!(bounds.len(), 3);
                assert!(matches!(&bounds[1], Type::Maybe(_)));
            }
            _ => panic!("expected trait object"),
        }
        assert_eq!(names(&ty), ["Trait", "Sized", "a"]);
    }

    #[test]
    fn qualified_path_types() {
        let ty = parse_type("<T as Trait>::Assoc".parse().unwrap()).unwrap();
        match &ty {
            Type::Qualified {
                qself,
                trait_path,
                assoc,
                ..
            } => {
                assert!(matches!(qself.as_ref(), Type::Path(_)));
                assert_eq!(names(qself), ["T"]);
                assert!(trait_path.is_some());
                assert_eq!(names(&Type::Path(trait_path.clone().unwrap())), ["Trait"]);
                assert_eq!(names(&Type::Path(assoc.clone())), ["Assoc"]);
            }
            _ => panic!("expected qualified path"),
        }
        assert_eq!(names(&ty), ["T", "Trait", "Assoc"]);

        let ty = parse_type("<Vec<T> as Trait<Item = u8>>::Item".parse().unwrap()).unwrap();
        assert!(matches!(ty, Type::Qualified { .. }));
        assert_eq!(names(&ty), ["Vec", "T", "Trait", "Item", "u8", "Item"]);

        let ty = parse_type("<T>::Assoc<'a>".parse().unwrap()).unwrap();
        match &ty {
            Type::Qualified { trait_path, .. } => assert!(trait_path.is_none()),
            _ => panic!("expected qualified path"),
        }
        assert_eq!(names(&ty), ["T", "Assoc", "a"]);
    }

    #[test]
    fn lifetime_generic_arguments() {
        let ty = parse_type("Foo<'a>".parse().unwrap()).unwrap();
        match &ty {
            Type::Path(path) => {
                assert!(matches!(&path.segments[0].args[0], Type::Lifetime(name) if name == "a"));
            }
            _ => panic!("expected path type"),
        }
        // Bound analysis still sees the lifetime name.
        assert_eq!(names(&ty), ["Foo", "a"]);
        #[cfg(feature = "expr")]
        assert_eq!(crate::emit::type_tokens(&ty).to_string(), "Foo < 'a >");
    }

    #[test]
    fn array_length_expressions() {
        let ty = parse_type("[u8; 4]".parse().unwrap()).unwrap();
        assert!(matches!(ty.array_len(), Some(ArrayLen::Lit(_))));

        let ty = parse_type("[u8; MAX]".parse().unwrap()).unwrap();
        assert!(matches!(ty.array_len(), Some(ArrayLen::Path(_))));
        assert_eq!(names(&ty), ["u8", "MAX"]);

        let ty = parse_type("[u8; N + 1]".parse().unwrap()).unwrap();
        match ty.array_len() {
            Some(ArrayLen::Binary {
                op: '+', lhs, rhs, ..
            }) => {
                assert!(matches!(*lhs, ArrayLen::Path(_)));
                assert!(matches!(*rhs, ArrayLen::Lit(_)));
            }
            other => panic!("expected binary length, got {other:?}"),
        }
        assert_eq!(names(&ty), ["u8", "N"]);

        let ty = parse_type("[u8; { N * 2 }]".parse().unwrap()).unwrap();
        match ty.array_len() {
            Some(ArrayLen::ConstBlock(tokens)) => assert_eq!(tokens.to_string(), "N * 2"),
            other => panic!("expected const block, got {other:?}"),
        }
        assert_eq!(names(&ty), ["u8", "N"]);

        let ty = parse_type("[u8; LEN * 2 + 1]".parse().unwrap()).unwrap();
        match ty.array_len() {
            Some(ArrayLen::Binary { op: '+', lhs, .. }) => {
                assert!(matches!(*lhs, ArrayLen::Binary { op: '*', .. }))
            }
            other => panic!("expected nested binary, got {other:?}"),
        }

        let ty = parse_type("[u8; m!(N)]".parse().unwrap()).unwrap();
        assert!(matches!(ty.array_len(), Some(ArrayLen::Macro { .. })));
        assert_eq!(names(&ty), ["u8", "m", "N"]);
    }
}
