//! Feature `types`: Rust types, as [`Type`].
//!
//! [`parse_type`] reads a whole stream, and [`ty()`] reads one type from a parser's input.
//! Emit a type with `quote!`: [`Type`] is [`ToTokens`](quote::ToTokens).

pub use crate::const_arg::ConstArg;
use crate::path::{GenericArg, Path};
use crate::*;

/// A type.  Lifetimes are stored without their `'`.
///
/// Equality and hashing compare the emitted token text, so spans and source
/// whitespace do not matter.
#[derive(Debug, Clone)]
pub enum Type {
    /// `a::B<C>`, or the qualified `<T as Trait>::Assoc`.
    Path(Path),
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
    SelfType(Ident),
    /// `(A, B)`, and `()`; `span` is the opening parenthesis.
    Tuple {
        /// Where the tuple starts.
        span: Span,
        /// Its elements, empty for `()`.
        elems: Vec<Type>,
    },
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
        path: Path,
        /// The `!`.
        bang: Span,
        /// The delimiter of the group after the `!`.
        delimiter: Delimiter,
        /// What is inside that group.
        args: TokenStream,
    },
    /// `unsafe extern "C" fn(A) -> B`.  A named parameter (`x: A`) keeps both
    /// its name and its parsed type in [`BareFnArg`]; a named `...`
    /// (`args: ...`) is an ordinary input, so `variadic` only records a bare
    /// `...`.
    BareFn {
        /// Whether it is `unsafe`.
        unsafety: bool,
        /// The `extern`, if written.
        abi: Option<FnAbi>,
        /// The parameters.
        inputs: Vec<BareFnArg>,
        /// A last C-variadic `...`, as in `extern "C" fn(*const u8, ...)`.
        variadic: bool,
        /// The type after `->`.
        output: Option<Box<Type>>,
    },
    /// A parenthesized trait bound: `Fn(&'a str) -> bool`.
    TraitFn {
        /// The trait: `Fn`, `FnMut`, `FnOnce` or another path.
        path: Path,
        /// The parameter types.
        inputs: Vec<Type>,
        /// The type after `->`.
        output: Option<Box<Type>>,
    },
    /// `for<'a> T`: a higher-ranked type (usually a fn pointer or trait bound).
    Forall {
        /// The lifetimes in `for<...>`.
        lifetimes: Vec<ForLifetime>,
        /// What they apply to.
        inner: Box<Type>,
    },
    /// `'a`, used in bound lists.
    Lifetime(Ident),
    /// `?Trait`, used in bound lists.
    Maybe(Box<Type>),
    /// `dyn A + B`, or `A + B` without `dyn` as edition 2015 allows.
    TraitObject {
        /// Whether `dyn` was written.
        dyn_: bool,
        /// The bounds.
        bounds: Vec<Type>,
    },
    /// `impl A + B`, with its bounds.
    ImplTrait(Vec<Type>),
    /// `use<'a, T>` in the bounds of `impl Trait`: what it captures.
    PreciseCapture(Vec<GenericArg>),
    /// `(T)`.
    Paren(Box<Type>),
    /// `!`, at its span.
    Never(Span),
    /// `_`, at its span.
    Infer(Span),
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

/// A parameter of a fn pointer: `T`, or `x: T` with its name.
///
/// syn 3's `NamedArg`, without attributes.
#[derive(Debug, Clone)]
pub struct BareFnArg {
    /// The parameter name, if one is written.
    pub name: Option<Ident>,
    /// The `:` after the name; `None` exactly when [`Self::name`] is.
    pub colon: Option<Span>,
    /// The parameter type.
    pub ty: Type,
}

impl BareFnArg {
    fn collect_idents(&self, out: &mut Vec<Ident>) {
        if let Some(name) = &self.name {
            out.push(name.clone());
        }
        self.ty.collect_idents(out);
    }

    /// The span of the name, or of the type when there is none.
    pub fn span(&self) -> Span {
        self.name
            .as_ref()
            .map_or_else(|| self.ty.span(), Ident::span)
    }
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
            Type::Path(p) => p.collect_idents(out),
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
            Type::SelfType(ident) => out.push(ident.clone()),
            Type::Macro { path, args, .. } => {
                path.collect_idents(out);
                idents_from_tokens(args, out);
            }
            Type::Tuple { elems: tys, .. }
            | Type::TraitObject { bounds: tys, .. }
            | Type::ImplTrait(tys) => {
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
                for arg in inputs {
                    arg.collect_idents(out);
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
                path.collect_idents(out);
                for ty in inputs {
                    ty.collect_idents(out);
                }
                if let Some(out_ty) = output {
                    out_ty.collect_idents(out);
                }
            }
            Type::Forall { lifetimes, inner } => {
                lifetimes.iter().for_each(|l| l.collect_idents(out));
                inner.collect_idents(out);
            }
            Type::Lifetime(ident) => out.push(ident.clone()),
            Type::PreciseCapture(args) => args.iter().for_each(|arg| arg.collect_idents(out)),
            Type::Maybe(inner) => inner.collect_idents(out),
            Type::Opaque(ts) => idents_from_tokens(ts, out),
            Type::Never(_) | Type::Infer(_) => {}
        }
    }

    /// The span of its first name or nested type: for `&T`, `T`'s.  The call site for
    /// `Self`, `!`, `_` and `()`.
    pub fn span(&self) -> Span {
        match self {
            Type::Path(p) => p.span(),
            Type::Ref { inner, .. }
            | Type::Ptr { inner, .. }
            | Type::Array { elem: inner, .. }
            | Type::Slice(inner)
            | Type::Paren(inner) => inner.span(),
            Type::SelfType(ident) => ident.span(),
            Type::Macro { bang, .. } => *bang,
            Type::Lifetime(ident) => ident.span(),
            Type::PreciseCapture(args) => args
                .first()
                .map(GenericArg::span)
                .unwrap_or_else(Span::call_site),
            Type::Forall { inner, .. } | Type::Maybe(inner) => inner.span(),
            Type::Tuple { span, .. } => *span,
            Type::TraitObject { bounds: tys, .. } | Type::ImplTrait(tys) => {
                tys.first().map(Type::span).unwrap_or_else(Span::call_site)
            }
            Type::BareFn { inputs, .. } => inputs
                .first()
                .map(BareFnArg::span)
                .unwrap_or_else(Span::call_site),
            Type::TraitFn { inputs, .. } => inputs
                .first()
                .map(Type::span)
                .unwrap_or_else(Span::call_site),
            Type::Opaque(ts) => ts
                .clone()
                .into_iter()
                .next()
                .map(|tt| tt.span())
                .unwrap_or_else(Span::call_site),
            Type::Never(span) | Type::Infer(span) => *span,
        }
    }

    /// The span of the last token the AST keeps, for callers that need where
    /// a type ends: it descends into the last child (the output type, the last
    /// tuple element, the last generic argument, and so on).
    ///
    /// The parser does not store every closing delimiter, so this is the last
    /// name, literal or kept token: just before the `)`, `]` or `>` of a
    /// tuple, slice, array, parenthesized type or generic path.  [`Type::span`]
    /// is the matching first-token span.
    pub(crate) fn last_span(&self) -> Span {
        match self {
            Type::Path(path) => path.last_span(),
            Type::Ref { inner, .. }
            | Type::Ptr { inner, .. }
            | Type::Slice(inner)
            | Type::Paren(inner)
            | Type::Forall { inner, .. }
            | Type::Maybe(inner) => inner.last_span(),
            Type::Array { elem, len } => len
                .clone()
                .into_iter()
                .last()
                .map_or_else(|| elem.last_span(), |tt| tt.span()),
            Type::Tuple { elems: tys, .. }
            | Type::TraitObject { bounds: tys, .. }
            | Type::ImplTrait(tys) => tys.last().map_or_else(|| self.span(), Type::last_span),
            Type::BareFn { inputs, output, .. } => output
                .as_deref()
                .or_else(|| inputs.last().map(|arg| &arg.ty))
                .map_or_else(|| self.span(), Type::last_span),
            Type::TraitFn { inputs, output, .. } => output
                .as_deref()
                .or_else(|| inputs.last())
                .map_or_else(|| self.span(), Type::last_span),
            Type::Macro { args, .. } => args
                .clone()
                .into_iter()
                .last()
                .map_or_else(|| self.span(), |tt| tt.span()),
            Type::Lifetime(ident) => ident.span(),
            Type::PreciseCapture(args) => args
                .last()
                .map_or_else(|| self.span(), GenericArg::last_span),
            Type::Opaque(tokens) => tokens
                .clone()
                .into_iter()
                .last()
                .map_or_else(|| self.span(), |tt| tt.span()),
            Type::SelfType(_) | Type::Never(_) | Type::Infer(_) => self.span(),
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
    Path(Path),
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
        path: Path,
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
            ArrayLen::Path(path) => path.collect_idents(out),
            ArrayLen::ConstBlock(tokens) => idents_from_tokens(tokens, out),
            ArrayLen::Binary { lhs, rhs, .. } => {
                lhs.collect_idents(out);
                rhs.collect_idents(out);
            }
            ArrayLen::Macro { path, args, .. } => {
                path.collect_idents(out);
                idents_from_tokens(args, out);
            }
            ArrayLen::Opaque(tokens) => idents_from_tokens(tokens, out),
        }
    }

    /// The span of its first token.
    pub fn span(&self) -> Span {
        match self {
            ArrayLen::Lit(lit) => lit.span(),
            ArrayLen::Path(path) => path.span(),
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
fn lifetime_tokens(input: &mut Tokens<'_>) -> Result<Ident> {
    if !matches!(input.first(), Some(TokenTree::Punct(p)) if p.as_char() == '\'') {
        return Err(SpanError::at(input, "lifetime"));
    }
    input.next_token();
    crate::tokens::ident(input).cloned()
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

fn comma_separated_types_tokens(input: &mut Tokens<'_>) -> Result<Vec<Type>> {
    let mut out = Vec::new();
    loop {
        // Empty entries between commas are skipped, as the split left them.
        while matches!(input.first(), Some(tt) if is_punct(tt, ',')) {
            input.next_token();
        }
        if input.is_empty() {
            break;
        }
        out.push(ty_tokens(input)?);
        if !input.is_empty() {
            if !matches!(input.first(), Some(tt) if is_punct(tt, ',')) {
                return Err(SpanError::at(&*input, "`,`"));
            }
            input.next_token();
        }
    }
    Ok(out)
}

/// The parameters of a fn pointer, each may be named (`x: u8`), and whether a `...` ends them.
fn bare_fn_params_tokens(input: &mut Tokens<'_>) -> Result<(Vec<BareFnArg>, bool)> {
    let mut out = Vec::new();
    let mut variadic = false;
    loop {
        // Empty entries between commas are skipped, as the split left them.
        while matches!(input.first(), Some(tt) if is_punct(tt, ',')) {
            input.next_token();
        }
        if input.is_empty() {
            break;
        }
        if variadic {
            return Err(SpanError::at(&*input, "`)` after `...`"));
        }
        // `x: T` and `x: ::a::T`, but not the path `x::T`.
        let named_arg = matches!(input.first(), Some(TokenTree::Ident(_)))
            && matches!(input.get(1), Some(colon) if is_punct(colon, ':'));
        if named_arg && input[2..].iter().take_while(|tt| is_punct(tt, ':')).count() != 1 {
            let Some(TokenTree::Ident(name)) = input.next_token() else {
                unreachable!()
            };
            let colon = input
                .next_token()
                .map(|tt| tt.span())
                .unwrap_or_else(Span::call_site);
            let ty = ty_tokens(input)?;
            if !input.is_empty() && !matches!(input.first(), Some(tt) if is_punct(tt, ',')) {
                return Err(SpanError::at(&*input, "`,`"));
            }
            out.push(BareFnArg {
                name: Some(name.clone()),
                colon: Some(colon),
                ty,
            });
        } else if matches!((input.first(), input.get(1), input.get(2)), (Some(a), Some(b), Some(c)) if is_punct(a, '.') && is_punct(b, '.') && is_punct(c, '.'))
            && !matches!(input.get(3), Some(tt) if !is_punct(tt, ','))
        {
            input.next_slice(3);
            variadic = true;
        } else {
            let ty = ty_tokens(input)?;
            if !input.is_empty() && !matches!(input.first(), Some(tt) if is_punct(tt, ',')) {
                return Err(SpanError::at(&*input, "`,`"));
            }
            out.push(BareFnArg {
                name: None,
                colon: None,
                ty,
            });
        }
        if !input.is_empty() {
            input.next_token();
        }
    }
    Ok((out, variadic))
}

/// `(A, B) -> C`, after `fn`.
fn bare_fn_tokens(input: &mut Tokens<'_>) -> Result<Type> {
    let unsafety = input.first().is_some_and(|tt| is_kw(tt, "unsafe"));
    if unsafety {
        input.next_token();
    }
    let mut abi = None;
    if let Some(tt) = input.first().filter(|tt| is_kw(tt, "extern")) {
        let span = tt.span();
        input.next_token();
        let name = match input.peek_token() {
            Some(TokenTree::Literal(lit)) => {
                input.next_token();
                Some(lit.clone())
            }
            _ => None,
        };
        abi = Some(FnAbi { span, name });
    }
    crate::tokens::keyword("fn").parse_next(input)?;
    let (inputs, variadic) =
        group_with_tokens(Delimiter::Parenthesis, bare_fn_params_tokens)(input)?;
    Ok(Type::BareFn {
        unsafety,
        abi,
        inputs,
        variadic,
        output: return_type_tokens(input)?,
    })
}

/// An optional `-> T`.
pub(crate) fn return_type_tokens(input: &mut Tokens<'_>) -> Result<Option<Box<Type>>> {
    if input.len() >= 2 && is_punct(&input[0], '-') && is_punct(&input[1], '>') {
        input.next_slice(2);
        Ok(Some(Box::new(ty_no_plus_tokens(input)?)))
    } else {
        Ok(None)
    }
}

/// Parse an array-length expression into a small AST.
pub fn parse_array_len(tokens: TokenStream) -> Result<ArrayLen> {
    let parts = crate::flatten_invisible_vec(tokens);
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
        let mut input = Tokens::new(parts);
        if let Ok(path) = crate::path::expr_path_tokens(&mut input) {
            if matches!(input.first(), Some(TokenTree::Punct(p)) if p.as_char() == '!') {
                let bang = input[0].span();
                input.next_token();
                if let Some(TokenTree::Group(g)) = input.peek_token() {
                    let args = g.stream();
                    input.next_token();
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
fn one_bound_tokens(input: &mut Tokens<'_>) -> Result<Type> {
    if matches!(input.first(), Some(TokenTree::Punct(p)) if p.as_char() == '\'') {
        return Ok(Type::Lifetime(lifetime_tokens(input)?));
    }
    if matches!(input.first(), Some(TokenTree::Punct(p)) if p.as_char() == '?') {
        input.next_token();
        return Ok(Type::Maybe(Box::new(ty_no_plus_tokens(input)?)));
    }
    ty_no_plus_tokens(input)
}

/// Parse a `+`-separated bound list; lifetimes may appear anywhere in it.
pub fn bounds(input: &mut Input<'_>) -> Result<Vec<Type>> {
    crate::tokens::borrowed(input, bounds_tokens)
}

pub(crate) fn bounds_tokens(input: &mut Tokens<'_>) -> Result<Vec<Type>> {
    let first = one_bound_tokens(input)?;
    more_bounds_tokens(input, first)
}

pub(crate) fn bounds_after_colon_tokens(input: &mut Tokens<'_>) -> Result<Vec<Type>> {
    if starts_bound(input) {
        bounds_tokens(input)
    } else {
        Ok(Vec::new())
    }
}

fn starts_bound(input: &[TokenTree]) -> bool {
    match input.first() {
        Some(TokenTree::Ident(i)) => i != "where",
        Some(TokenTree::Punct(p)) => matches!(p.as_char(), '\'' | '?' | ':' | '<' | '~'),
        Some(TokenTree::Group(g)) => g.delimiter() == Delimiter::Parenthesis,
        _ => false,
    }
}

/// The rest of a bound list after its first bound.
fn more_bounds_tokens(input: &mut Tokens<'_>, first: Type) -> Result<Vec<Type>> {
    let mut out = vec![first];
    while matches!(input.first(), Some(TokenTree::Punct(p)) if p.as_char() == '+') {
        input.next_token();
        // A trailing `+` is legal wherever the list can end: `trait A: Copy + {}`.
        if !starts_bound(input) {
            break;
        }
        out.push(one_bound_tokens(input)?);
    }
    Ok(out)
}

/// A lifetime that `for<…>` introduces: `'a`, `'a: 'b + 'c` or `#[cfg(x)] 'a`.
#[derive(Debug, Clone)]
pub struct ForLifetime {
    /// Its attributes.
    pub attrs: Vec<crate::attrs::Attribute>,
    /// The name, without the `'`.
    pub ident: Ident,
    /// The lifetimes after `:`; rustc parses them, then rejects them.
    pub bounds: Vec<Ident>,
}

/// The `<…>` after `for`, which can be empty.
pub(crate) fn for_lifetimes_tokens(input: &mut Tokens<'_>) -> Result<Vec<ForLifetime>> {
    if !matches!(input.first(), Some(TokenTree::Punct(p)) if p.as_char() == '<') {
        return Err(SpanError::at(input, "`<` after `for`"));
    }
    let inner = crate::tokens::angle_args(input)?;
    let mut rest = Tokens::new(inner);
    let mut out = Vec::new();
    loop {
        // Empty entries between commas are skipped, as the split left them.
        while matches!(rest.first(), Some(tt) if is_punct(tt, ',')) {
            rest.next_token();
        }
        if rest.is_empty() {
            break;
        }
        let attrs = crate::attrs::any_attributes_tokens(&mut rest)?;
        let ident = lifetime_tokens(&mut rest)?;
        let mut bounds = Vec::new();
        if matches!(rest.first(), Some(TokenTree::Punct(p)) if p.as_char() == ':') {
            rest.next_token();
            while !rest.is_empty() {
                bounds.push(lifetime_tokens(&mut rest)?);
                if !matches!(rest.first(), Some(TokenTree::Punct(p)) if p.as_char() == '+') {
                    break;
                }
                rest.next_token();
            }
        }
        if !rest.is_empty() && !matches!(rest.first(), Some(tt) if is_punct(tt, ',')) {
            return Err(SpanError::at(&rest, "`,` or `>`"));
        }
        out.push(ForLifetime {
            attrs,
            ident,
            bounds,
        });
        if !rest.is_empty() {
            rest.next_token();
        }
    }
    Ok(out)
}

impl ForLifetime {
    fn collect_idents(&self, out: &mut Vec<Ident>) {
        out.push(self.ident.clone());
        out.extend(self.bounds.iter().cloned());
    }
}

/// Parse `for<'a, 'b> T` in type position.
fn for_type_tokens(input: &mut Tokens<'_>) -> Result<Type> {
    input.next_token(); // `for`
    Ok(Type::Forall {
        lifetimes: for_lifetimes_tokens(input)?,
        inner: Box::new(ty_no_plus_tokens(input)?),
    })
}

/// Parse a path in type position, promoting a trailing `!` group to `Macro`.
fn path_or_macro_type_tokens(input: &mut Tokens<'_>) -> Result<Type> {
    // Bare `Self` is a first-class type; `Self::Assoc` stays a path.
    if matches!(input.first(), Some(TokenTree::Ident(i)) if i == "Self")
        && !matches!(input.get(1), Some(TokenTree::Punct(p)) if p.as_char() == ':')
    {
        let Some(TokenTree::Ident(ident)) = input.peek_token() else {
            return Err(SpanError::at(input, "`Self`"));
        };
        let ident = ident.clone();
        input.next_token();
        return Ok(Type::SelfType(ident));
    }
    let path = crate::path::path_tokens(input)?;
    // `x as usize != y` compares: a type macro's `!` is followed by its group.
    if matches!(input.first(), Some(TokenTree::Punct(p)) if p.as_char() == '!')
        && matches!(input.get(1), Some(TokenTree::Group(_)))
    {
        let bang = input[0].span();
        input.next_token();
        let Some(TokenTree::Group(group)) = input.peek_token() else {
            return Err(SpanError::at(input, "macro arguments"));
        };
        let (delimiter, args) = (group.delimiter(), group.stream());
        input.next_token();
        Ok(Type::Macro {
            path,
            bang,
            delimiter,
            args,
        })
    } else if matches!(input.first(), Some(TokenTree::Group(g)) if g.delimiter() == Delimiter::Parenthesis)
    {
        // `Fn(A) -> B` and friends: a parenthesized trait bound.
        let inputs =
            group_with_tokens(Delimiter::Parenthesis, comma_separated_types_tokens)(input)?;
        let output = return_type_tokens(input)?;
        Ok(Type::TraitFn {
            path,
            inputs,
            output,
        })
    } else {
        Ok(Type::Path(path))
    }
}

/// Parse one type, which can be a trait object without `dyn`: `Box<Error + Send>`.
pub fn ty(input: &mut Input<'_>) -> Result<Type> {
    crate::tokens::borrowed(input, ty_tokens)
}

pub(crate) fn ty_tokens(input: &mut Tokens<'_>) -> Result<Type> {
    let first = ty_no_plus_tokens(input)?;
    let trait_like = matches!(first, Type::Path(_) | Type::TraitFn { .. });
    if !trait_like || !matches!(input.first(), Some(TokenTree::Punct(p)) if p.as_char() == '+') {
        return Ok(first);
    }
    Ok(Type::TraitObject {
        dyn_: false,
        bounds: more_bounds_tokens(input, first)?,
    })
}

/// A type where a `+` after it is not part of it: a cast target, a return type or a bound.
pub(crate) fn ty_no_plus_tokens(input: &mut Tokens<'_>) -> Result<Type> {
    match input.first() {
        Some(TokenTree::Punct(p)) if p.as_char() == '&' => {
            input.next_token();
            let lt = if matches!(input.first(), Some(TokenTree::Punct(p)) if p.as_char() == '\'') {
                Some(lifetime_tokens(input)?)
            } else {
                None
            };
            let mutable = if matches!(input.first(), Some(TokenTree::Ident(i)) if i == "mut") {
                input.next_token();
                true
            } else {
                false
            };
            Ok(Type::Ref {
                lifetime: lt,
                mutable,
                inner: Box::new(ty_no_plus_tokens(input)?),
            })
        }
        Some(TokenTree::Punct(p)) if p.as_char() == '*' => {
            input.next_token();
            let mutable = match input.first() {
                Some(tt) if is_kw(tt, "mut") => {
                    input.next_token();
                    true
                }
                Some(tt) if is_kw(tt, "const") => {
                    input.next_token();
                    false
                }
                _ => return Err(SpanError::at(input, "`const` or `mut` after `*`")),
            };
            Ok(Type::Ptr {
                mutable,
                inner: Box::new(ty_no_plus_tokens(input)?),
            })
        }
        Some(TokenTree::Group(g)) if g.delimiter() == Delimiter::Parenthesis => {
            let span = g.span_open();
            let (mut tys, trailing_comma) =
                group_with_tokens(Delimiter::Parenthesis, |input: &mut Tokens<'_>| {
                    let trailing_comma = input.last().is_some_and(|tt| is_punct(tt, ','));
                    Ok((comma_separated_types_tokens(input)?, trailing_comma))
                })(input)?;
            Ok(if tys.len() == 1 && !trailing_comma {
                Type::Paren(Box::new(tys.remove(0)))
            } else {
                Type::Tuple { span, elems: tys }
            })
        }
        Some(TokenTree::Group(g)) if g.delimiter() == Delimiter::Bracket => {
            let (elem, len): (Type, Option<TokenStream>) =
                group_with_tokens(Delimiter::Bracket, |input: &mut Tokens<'_>| {
                    let elem = ty_tokens(input)?;
                    if matches!(input.first(), Some(TokenTree::Punct(p)) if p.as_char() == ';') {
                        input.next_token();
                        let rest = input.peek_finish();
                        let mut len = TokenStream::new();
                        len.extend(rest.iter().cloned());
                        input.next_slice(rest.len());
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
            let span = p.span();
            input.next_token();
            Ok(Type::Never(span))
        }
        Some(TokenTree::Punct(p)) if p.as_char() == '_' => {
            let span = p.span();
            input.next_token();
            Ok(Type::Infer(span))
        }
        // proc-macro2 lexes `_` as an identifier.
        Some(TokenTree::Ident(i)) if i == "_" => {
            let span = i.span();
            input.next_token();
            Ok(Type::Infer(span))
        }
        Some(TokenTree::Punct(p)) if p.as_char() == '<' => {
            Ok(Type::Path(crate::path::path_tokens(input)?))
        }
        Some(TokenTree::Ident(i))
            if i == "use"
                && matches!(input.get(1), Some(TokenTree::Punct(p)) if p.as_char() == '<') =>
        {
            input.next_token();
            Ok(Type::PreciseCapture(
                crate::path::angle_generic_args_tokens(input)?,
            ))
        }
        Some(TokenTree::Ident(i)) if i == "for" => for_type_tokens(input),
        Some(TokenTree::Ident(i)) if i == "fn" || i == "unsafe" || i == "extern" => {
            bare_fn_tokens(input)
        }
        Some(TokenTree::Punct(p)) if p.as_char() == '\'' => {
            lifetime_tokens(input).map(Type::Lifetime)
        }
        Some(TokenTree::Ident(i)) if i == "dyn" || i == "impl" => {
            let is_dyn = i == "dyn";
            input.next_token();
            let list = bounds_tokens(input)?;
            Ok(if is_dyn {
                Type::TraitObject {
                    dyn_: true,
                    bounds: list,
                }
            } else {
                Type::ImplTrait(list)
            })
        }
        Some(TokenTree::Ident(_)) => path_or_macro_type_tokens(input),
        Some(TokenTree::Punct(p)) if p.as_char() == ':' => path_or_macro_type_tokens(input),
        None => Err(SpanError::at(input, "type")),
        _ => Ok(Type::Opaque(crate::tokens::raw_until_comma(input)?)),
    }
}

/// Parse a standalone type token stream.
pub fn parse_type(tokens: TokenStream) -> Result<Type> {
    crate::parse_stream_tokens(tokens, ty_tokens)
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
    fn simple_types_span_their_first_token() {
        for (src, want) in [
            ("Self", "Self"),
            ("!", "!"),
            ("_", "_"),
            ("()", "("),
            ("(u8, u16)", "("),
        ] {
            let ty = parse_type(src.parse().unwrap()).unwrap();
            assert_eq!(ty.span().source_text().as_deref(), Some(want), "{src}");
        }
    }

    #[test]
    fn bare_fn_and_never() {
        parse_type("fn(u8, &str) -> bool".parse().unwrap()).unwrap();
        assert!(matches!(
            parse_type("!".parse().unwrap()).unwrap(),
            Type::Never(_)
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
            Type::SelfType(_)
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
    fn const_arguments() {
        let src = "A < 6 , - 1 , true , { N + 1 } , N >";
        let ty = parse_type(src.parse().unwrap()).unwrap();
        let Type::Path(path) = &ty else { panic!() };
        let args = &path.segments[0].args.args;
        assert!(
            args[..4].iter().all(|a| matches!(a, GenericArg::Const(_))),
            "{args:?}"
        );
        // A bare name could be a type or a const: it stays a path, as in syn.
        assert!(matches!(args[4], GenericArg::Type(Type::Path(_))));
        assert_eq!(crate::emit::type_tokens(&ty).to_string(), src);
        assert_eq!(names(&ty), ["A", "N", "N"]);
    }

    #[test]
    fn for_lifetimes_keep_bounds_and_attributes() {
        for src in [
            "for < 'a : 'b + 'static , # [cfg (x)] 'b > fn (& 'a u8)",
            "for < > fn ()",
        ] {
            let ty = parse_type(src.parse().unwrap()).unwrap();
            assert_eq!(crate::emit::type_tokens(&ty).to_string(), src);
        }
        assert!(parse_type("for<'a x> fn(&'a u8)".parse().unwrap()).is_err());
    }

    #[test]
    fn variadics_and_associated_type_bounds() {
        for src in [
            "unsafe extern \"C\" fn (u32 , ...) -> u32",
            "extern \"C\" fn (a : u32 , args : ...)",
            "Layout < Coords : IntoDyn + Send >",
            "Box < dyn Iterator < Item : Copy > >",
        ] {
            let ty = parse_type(src.parse().unwrap()).unwrap();
            assert_eq!(crate::emit::type_tokens(&ty).to_string(), src, "{src}");
        }
        assert!(parse_type("extern \"C\" fn (... , u32)".parse().unwrap()).is_err());
    }

    #[test]
    fn bare_fn_parameter_names_are_kept() {
        for src in ["fn(x: u8, y: a::B) -> u8", "fn(_: u8, args: ...)"] {
            let ty = parse_type(src.parse().unwrap()).unwrap();
            let emitted = crate::emit::type_tokens(&ty).to_string();
            assert_eq!(
                emitted,
                src.parse::<TokenStream>().unwrap().to_string(),
                "{src}"
            );
        }

        // A named parameter is a real node, not an opaque token run.
        let ty = parse_type("fn(x: u8, y: a::B) -> u8".parse().unwrap()).unwrap();
        let Type::BareFn { inputs, .. } = &ty else {
            panic!("expected a fn pointer");
        };
        assert_eq!(inputs[0].name.as_ref().unwrap().to_string(), "x");
        assert!(inputs[0].colon.is_some());
        assert!(matches!(inputs[0].ty, Type::Path(_)));
        assert_eq!(inputs[1].name.as_ref().unwrap().to_string(), "y");
        assert!(matches!(inputs[1].ty, Type::Path(_)));
        assert!(!format!("{ty:?}").contains("Opaque"));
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
        assert_eq!(crate::emit::type_tokens(&ty).to_string(), "m ! [u8 ; 4]");
    }

    #[test]
    fn associated_bindings_in_bounds() {
        let ty = parse_type("impl Iterator<Item = u8> + Send".parse().unwrap()).unwrap();
        match &ty {
            Type::ImplTrait(bounds) => {
                assert_eq!(bounds.len(), 2);
                assert!(matches!(
                    &bounds[0],
                    Type::Path(p) if matches!(&p.segments[0].args.args[0], GenericArg::Binding(_))
                ));
            }
            _ => panic!("expected impl trait"),
        }
        assert_eq!(names(&ty), ["Iterator", "Item", "u8", "Send"]);

        let ty = parse_type("dyn Trait<Assoc = Vec<u8>> + 'a".parse().unwrap()).unwrap();
        match &ty {
            Type::TraitObject { bounds, .. } => assert_eq!(bounds.len(), 2),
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
                assert_eq!(lifetimes[0].ident.to_string(), "a");
                assert!(matches!(inner.as_ref(), Type::BareFn { .. }));
            }
            _ => panic!("expected HRTB"),
        }
        // The HRTB lifetime, then each `&'a str`'s lifetime and path ident.
        assert_eq!(names(&ty), ["a", "a", "str", "a", "str"]);

        let ty = parse_type("dyn for<'a> Fn(&'a str) + Send".parse().unwrap()).unwrap();
        match &ty {
            Type::TraitObject { bounds, .. } => {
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
            Type::TraitObject { bounds, .. } => {
                assert_eq!(bounds.len(), 3);
                assert!(matches!(&bounds[1], Type::Maybe(_)));
            }
            _ => panic!("expected trait object"),
        }
        assert_eq!(names(&ty), ["Trait", "Sized", "a"]);
    }

    #[test]
    fn trait_objects_without_dyn() {
        let boxed = parse_type("Box<Error + Send + 'a>".parse().unwrap()).unwrap();
        let Type::Path(path) = &boxed else { panic!() };
        assert!(
            matches!(&path.segments[0].args.args[0], GenericArg::Type(Type::TraitObject { dyn_: false, bounds }) if bounds.len() == 3)
        );
        for src in [
            "Box < Error + Send + 'a >",
            "Box < dyn Fn () -> u8 + Send >",
            "Box < Fn () -> u8 + Send >",
            "io :: Write + 'a",
            "& 'a (Tr + Send)",
        ] {
            assert_eq!(
                crate::emit::type_tokens(&parse_type(src.parse().unwrap()).unwrap()).to_string(),
                src
            );
        }
        // rustc rejects `&A + B`: the `+` is left for the caller to report.
        let input: Vec<TokenTree> = "& A + B"
            .parse::<TokenStream>()
            .unwrap()
            .into_iter()
            .collect();
        let mut rest: Input<'_> = &input;
        assert!(matches!(ty(&mut rest).unwrap(), Type::Ref { .. }));
        assert_eq!(rest.len(), 2);
    }

    #[test]
    fn qualified_path_types() {
        for (src, want) in [
            ("< T as Trait > :: Assoc", &["T", "Trait", "Assoc"][..]),
            (
                "< Vec < T > as Trait < Item = u8 > > :: Item",
                &["Vec", "T", "Trait", "Item", "u8", "Item"],
            ),
            ("< T > :: Assoc < 'a >", &["T", "Assoc", "a"]),
            (":: a :: B < T > :: C", &["a", "B", "T", "C"]),
        ] {
            let ty = parse_type(src.parse().unwrap()).unwrap();
            assert!(matches!(ty, Type::Path(_)), "{src}");
            assert_eq!(names(&ty), want, "{src}");
            assert_eq!(crate::emit::type_tokens(&ty).to_string(), src);
        }
    }

    #[test]
    fn precise_capturing() {
        let src = "impl Iterator < Item = & 'a T > + use < 'a , T >";
        let ty = parse_type(src.parse().unwrap()).unwrap();
        let Type::ImplTrait(bounds) = &ty else {
            panic!()
        };
        assert!(matches!(&bounds[1], Type::PreciseCapture(args) if args.len() == 2));
        assert_eq!(crate::emit::type_tokens(&ty).to_string(), src);
    }

    #[test]
    fn lifetime_generic_arguments() {
        let ty = parse_type("Foo<'a>".parse().unwrap()).unwrap();
        match &ty {
            Type::Path(path) => {
                assert!(
                    matches!(&path.segments[0].args.args[0], GenericArg::Lifetime(name) if name == "a")
                );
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

    #[test]
    fn invisible_groups_are_transparent() {
        // `$t:ty` = `&'a mut usize` arrives as one invisible group.
        let ty = parse_type(crate::test_support::invisible("&'a mut usize")).unwrap();
        let Type::Ref {
            lifetime,
            mutable,
            inner,
        } = ty
        else {
            panic!("expected a reference, got {ty:?}")
        };
        // Lifetimes are stored without their `'`.
        assert_eq!(lifetime.unwrap().to_string(), "a");
        assert!(mutable);
        assert!(matches!(*inner, Type::Path(_)));
    }

    #[test]
    fn an_entry_point_splices_invisible_groups() {
        // A `$e:expr` fragment arrives as one invisible group.
        let len = parse_array_len(crate::test_support::invisible("N + 1")).unwrap();
        assert!(matches!(len, ArrayLen::Binary { .. }));
    }

    #[test]
    fn visible_groups_and_brace_bodies_stay_opaque() {
        // A parenthesis group is still a tuple, not its first element.
        let ty = parse_type("(u8, u16)".parse().unwrap()).unwrap();
        assert!(matches!(ty, Type::Tuple { span: _, ref elems } if elems.len() == 2));

        // An invisible group inside a brace group (a const-generic
        // expression) is left for the expression parser that reads it.
        let fragment = crate::test_support::invisible("N");
        let ty = parse_type(quote::quote! { [u8; { #fragment }] }).unwrap();
        match ty.array_len() {
            Some(ArrayLen::ConstBlock(tokens)) => assert!(tokens
                .into_iter()
                .any(|tt| matches!(tt, TokenTree::Group(g) if g.delimiter() == Delimiter::None))),
            other => panic!("expected a const block, got {other:?}"),
        }
    }
}
