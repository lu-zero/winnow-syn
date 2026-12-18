//! Feature `types`: nodes back to tokens, with their spans.
//!
//! [`Type`], [`WherePredicate`] and [`Path`] are `ToTokens`, so `quote!` takes them.
//! [`generics_for_impl`] is syn's `split_for_impl`.

#[cfg(feature = "expr")]
mod expression;
#[cfg(feature = "expr")]
pub use expression::expr_tokens;
#[cfg(feature = "pat")]
mod pattern;
#[cfg(feature = "pat")]
pub use pattern::pat_tokens;
#[cfg(feature = "item")]
mod item;
#[cfg(feature = "item")]
pub use item::item_tokens;

#[cfg(feature = "generics")]
use crate::generics::{Bound, GenericParam, Generics, WhereClause, WherePredicate};
use crate::path::{GenericArg, GenericArgs, Path};
use crate::ty::{BareFnArg, Type};
use crate::*;
use proc_macro2::{Punct, Spacing, TokenStream};
use quote::{quote, quote_spanned, ToTokens};
use std::collections::HashSet;

/// Render a lifetime identifier (which the grammar stores without the `'`).
///
/// The apostrophe must be `Joint`: rustc only recognizes a lifetime when the
/// `'` is joint with the following identifier.  An `Alone` apostrophe is a
/// separate token and makes generated generics unparsable (this is what
/// produces "expected `,`, `>`, or lifetime, found `'`" for borrowed types).
pub fn lifetime_tokens(l: &Ident) -> TokenStream {
    let mut apostrophe = Punct::new('\'', Spacing::Joint);
    apostrophe.set_span(l.span());
    let mut ident = l.clone();
    ident.set_span(l.span());
    [TokenTree::Punct(apostrophe), TokenTree::Ident(ident)]
        .into_iter()
        .collect()
}

/// `#[cfg(x)] 'a: 'b + 'c`, inside `for<…>`.
pub fn for_lifetime_tokens(l: &crate::ty::ForLifetime) -> TokenStream {
    let attrs = &l.attrs;
    let ident = lifetime_tokens(&l.ident);
    let bounds = (!l.bounds.is_empty()).then(|| {
        let bounds = l.bounds.iter().map(lifetime_tokens);
        quote! { : #(#bounds)+* }
    });
    quote! { #(#attrs)* #ident #bounds }
}

/// A punctuation token with an explicit span.
pub fn punct_tokens(c: char, span: Span) -> TokenStream {
    let mut p = Punct::new(c, Spacing::Alone);
    p.set_span(span);
    std::iter::once(TokenTree::Punct(p)).collect()
}

/// A `::` token pair with joint spacing (so it stringifies as `::`).
pub fn colon_pair_tokens(span: Span) -> TokenStream {
    let mut first = Punct::new(':', Spacing::Joint);
    first.set_span(span);
    let mut second = Punct::new(':', Spacing::Alone);
    second.set_span(span);
    [TokenTree::Punct(first), TokenTree::Punct(second)]
        .into_iter()
        .collect()
}

/// Span of a path (its first identifier).
pub trait TokenSpan {
    /// The first identifier's span.
    fn span(&self) -> Span;
}

impl TokenSpan for Path {
    fn span(&self) -> Span {
        Path::span(self)
    }
}

impl TokenSpan for TokenStream {
    fn span(&self) -> Span {
        self.clone()
            .into_iter()
            .next()
            .map(|tt| tt.span())
            .unwrap_or_else(Span::call_site)
    }
}

/// Token text for identity comparisons: spans and source whitespace are not
/// part of it, joint punctuation is.
pub(crate) fn identity_tokens<T: ToTokens>(value: &T) -> String {
    value.to_token_stream().to_string()
}

/// Hashes [`identity_tokens`], so that equal values hash alike.
pub(crate) fn identity_hash<T: ToTokens, H: std::hash::Hasher>(value: &T, state: &mut H) {
    use std::hash::Hash;
    identity_tokens(value).hash(state);
}

/// Appends punctuation with `call_site`, as `quote!` did.
fn push_punct(out: &mut TokenStream, c: char) {
    out.extend(std::iter::once(TokenTree::Punct(Punct::new(
        c,
        Spacing::Alone,
    ))));
}

/// Appends punctuation with an explicit span.
fn push_punct_at(out: &mut TokenStream, c: char, span: Span) {
    let mut p = Punct::new(c, Spacing::Alone);
    p.set_span(span);
    out.extend(std::iter::once(TokenTree::Punct(p)));
}

/// Appends a lifetime identifier, apostrophe included, with its span.
fn push_lifetime(out: &mut TokenStream, l: &Ident) {
    let mut apostrophe = Punct::new('\'', Spacing::Joint);
    apostrophe.set_span(l.span());
    let mut ident = l.clone();
    ident.set_span(l.span());
    out.extend([TokenTree::Punct(apostrophe), TokenTree::Ident(ident)]);
}

/// Appends `::` with joint spacing.
fn push_colon_pair(out: &mut TokenStream, span: Span) {
    let mut first = Punct::new(':', Spacing::Joint);
    first.set_span(span);
    let mut second = Punct::new(':', Spacing::Alone);
    second.set_span(span);
    out.extend([TokenTree::Punct(first), TokenTree::Punct(second)]);
}

/// Appends an identifier with `call_site`, as `quote!` did.
fn push_ident(out: &mut TokenStream, name: &str) {
    out.extend(std::iter::once(TokenTree::Ident(Ident::new(
        name,
        Span::call_site(),
    ))));
}

/// Appends `->` with `call_site`, as `quote!` did.
fn push_rarrow(out: &mut TokenStream) {
    out.extend(std::iter::once(TokenTree::Punct(Punct::new(
        '-',
        Spacing::Joint,
    ))));
    out.extend(std::iter::once(TokenTree::Punct(Punct::new(
        '>',
        Spacing::Alone,
    ))));
}

/// Render a path as written.
pub fn path_tokens(path: &Path) -> TokenStream {
    path_tokens_with(path, false)
}

/// Appends a path as written.
pub(crate) fn path_tokens_into(path: &Path, out: &mut TokenStream) {
    path_tokens_with_into(path, false, out)
}

/// Appends a path; in an expression or a pattern generic arguments need `::<`: `Vec<u8>::new()` does not parse.
pub(crate) fn path_tokens_with_into(path: &Path, expr: bool, out: &mut TokenStream) {
    if let Some(q) = &path.qself {
        push_punct_at(out, '<', q.span);
        type_tokens_into(&q.ty, out);
        if let Some(t) = &q.trait_ {
            push_ident(out, "as");
            path_tokens_into(t, out);
        }
        push_punct(out, '>');
    }
    if path.leading_colon || path.qself.is_some() {
        push_colon_pair(out, path.span());
    }
    for (index, segment) in path.segments.iter().enumerate() {
        if index > 0 {
            push_colon_pair(out, segment.ident.span());
        }
        out.extend(std::iter::once(TokenTree::Ident(segment.ident.clone())));
        generic_args_tokens_into(&segment.args, expr, segment.ident.span(), out);
    }
}

pub(crate) fn path_tokens_with(path: &Path, expr: bool) -> TokenStream {
    let mut out = TokenStream::new();
    path_tokens_with_into(path, expr, &mut out);
    out
}

/// Appends the `<…>` of a segment.
pub(crate) fn generic_args_tokens_into(
    args: &GenericArgs,
    expr: bool,
    span: Span,
    out: &mut TokenStream,
) {
    if !args.bracketed && args.is_empty() {
        return;
    }
    if args.turbofish || expr {
        push_colon_pair(out, span);
    }
    push_punct_at(out, '<', args.open_span.unwrap_or(span));
    for (index, arg) in args.args.iter().enumerate() {
        if index > 0 {
            push_punct(out, ',');
        }
        generic_arg_tokens_into(arg, out);
    }
    push_punct(out, '>');
}

fn generic_arg_tokens_into(arg: &GenericArg, out: &mut TokenStream) {
    match arg {
        GenericArg::Lifetime(l) => push_lifetime(out, l),
        GenericArg::Type(ty) => type_tokens_into(ty, out),
        GenericArg::Const(c) => out.extend(c.tokens()),
        GenericArg::Binding(b) => {
            out.extend(std::iter::once(TokenTree::Ident(b.ident.clone())));
            generic_args_tokens_into(&b.args, false, b.ident.span(), out);
            push_punct_at(out, '=', b.eq_span);
            type_tokens_into(&b.value, out);
        }
        GenericArg::Bound(b) => {
            out.extend(std::iter::once(TokenTree::Ident(b.ident.clone())));
            generic_args_tokens_into(&b.args, false, b.ident.span(), out);
            push_punct(out, ':');
            for (index, bound) in b.bounds.iter().enumerate() {
                if index > 0 {
                    push_punct(out, '+');
                }
                type_tokens_into(bound, out);
            }
        }
        GenericArg::Infer(span) => {
            out.extend(std::iter::once(TokenTree::Ident(Ident::new("_", *span))));
        }
    }
}

impl ToTokens for Path {
    fn to_tokens(&self, tokens: &mut TokenStream) {
        path_tokens_into(self, tokens);
    }
}

/// Render a `Type` into tokens.  `Type::Opaque` keeps its tokens; the others
/// are rebuilt from their parts.
pub fn type_tokens(ty: &Type) -> TokenStream {
    let mut out = TokenStream::new();
    type_tokens_into(ty, &mut out);
    out
}

/// Appends a `Type`'s tokens.
pub(crate) fn type_tokens_into(ty: &Type, out: &mut TokenStream) {
    match ty {
        Type::Path(path) => path_tokens_into(path, out),
        Type::Ref {
            lifetime,
            mutable,
            inner,
        } => {
            push_punct(out, '&');
            if let Some(l) = lifetime {
                push_lifetime(out, l);
            }
            if *mutable {
                push_ident(out, "mut");
            }
            type_tokens_into(inner, out);
        }
        Type::Tuple { elems: tys, .. } => {
            let mut inner = TokenStream::new();
            for ty in tys {
                type_tokens_into(ty, &mut inner);
                push_punct(&mut inner, ',');
            }
            out.extend(std::iter::once(TokenTree::Group(Group::new(
                Delimiter::Parenthesis,
                inner,
            ))));
        }
        Type::Array { elem, len } => {
            let mut inner = TokenStream::new();
            type_tokens_into(elem, &mut inner);
            push_punct(&mut inner, ';');
            inner.extend(len.clone());
            out.extend(std::iter::once(TokenTree::Group(Group::new(
                Delimiter::Bracket,
                inner,
            ))));
        }
        Type::BareFn {
            unsafety,
            abi,
            inputs,
            variadic,
            output,
        } => {
            let unsafety = unsafety.then(|| quote! { unsafe });
            let abi = abi.as_ref().map(|abi| {
                let name = &abi.name;
                quote_spanned! { abi.span=> extern #name }
            });
            let dots = variadic.then(|| quote! { ... });
            let inputs = inputs.iter().map(bare_fn_arg_tokens).chain(dots);
            let output = output.as_deref().map(return_type_tokens);
            out.extend(quote! { #unsafety #abi fn( #(#inputs),* ) #output });
        }
        Type::TraitFn {
            path,
            inputs,
            output,
        } => {
            path_tokens_into(path, out);
            let mut inner = TokenStream::new();
            for (index, input) in inputs.iter().enumerate() {
                if index > 0 {
                    push_punct(&mut inner, ',');
                }
                type_tokens_into(input, &mut inner);
            }
            out.extend(std::iter::once(TokenTree::Group(Group::new(
                Delimiter::Parenthesis,
                inner,
            ))));
            if let Some(output) = output {
                push_rarrow(out);
                type_tokens_into(output, out);
            }
        }
        Type::Lifetime(ident) => push_lifetime(out, ident),
        Type::PreciseCapture(args) => {
            push_ident(out, "use");
            push_punct(out, '<');
            for (index, arg) in args.iter().enumerate() {
                if index > 0 {
                    push_punct(out, ',');
                }
                generic_arg_tokens_into(arg, out);
            }
            push_punct(out, '>');
        }
        Type::TraitObject { dyn_, bounds } => {
            if *dyn_ {
                push_ident(out, "dyn");
            }
            for (index, bound) in bounds.iter().enumerate() {
                if index > 0 {
                    push_punct(out, '+');
                }
                type_tokens_into(bound, out);
            }
        }
        Type::ImplTrait(bounds) => {
            push_ident(out, "impl");
            for (index, bound) in bounds.iter().enumerate() {
                if index > 0 {
                    push_punct(out, '+');
                }
                type_tokens_into(bound, out);
            }
        }
        Type::Paren(inner) => {
            let mut inner_tokens = TokenStream::new();
            type_tokens_into(inner, &mut inner_tokens);
            out.extend(std::iter::once(TokenTree::Group(Group::new(
                Delimiter::Parenthesis,
                inner_tokens,
            ))));
        }
        Type::Group { span, elem } => {
            let mut inner_tokens = TokenStream::new();
            type_tokens_into(elem, &mut inner_tokens);
            let mut group = Group::new(Delimiter::None, inner_tokens);
            group.set_span(*span);
            out.extend(std::iter::once(TokenTree::Group(group)));
        }
        Type::Ptr { mutable, inner } => {
            push_punct(out, '*');
            push_ident(out, if *mutable { "mut" } else { "const" });
            type_tokens_into(inner, out);
        }
        Type::SelfType(ident) => out.extend(std::iter::once(TokenTree::Ident(ident.clone()))),
        Type::Slice(inner) => {
            let mut inner_tokens = TokenStream::new();
            type_tokens_into(inner, &mut inner_tokens);
            out.extend(std::iter::once(TokenTree::Group(Group::new(
                Delimiter::Bracket,
                inner_tokens,
            ))));
        }
        Type::Macro {
            path,
            bang,
            delimiter,
            args,
        } => {
            path_tokens_into(path, out);
            push_punct_at(out, '!', *bang);
            let mut group = Group::new(*delimiter, args.clone());
            group.set_span(*bang);
            out.extend(std::iter::once(TokenTree::Group(group)));
        }
        Type::Forall { lifetimes, inner } => {
            push_ident(out, "for");
            push_punct(out, '<');
            for (index, lifetime) in lifetimes.iter().enumerate() {
                if index > 0 {
                    push_punct(out, ',');
                }
                out.extend(for_lifetime_tokens(lifetime));
            }
            push_punct(out, '>');
            type_tokens_into(inner, out);
        }
        Type::Maybe(inner) => {
            push_punct_at(out, '?', ty.span());
            type_tokens_into(inner, out);
        }
        Type::Never(span) => push_punct_at(out, '!', *span),
        Type::Infer(span) => {
            let mut ident = Ident::new("_", *span);
            ident.set_span(*span);
            out.extend(std::iter::once(TokenTree::Ident(ident)));
        }
        Type::Opaque(tokens) => out.extend(tokens.clone()),
    }
}

fn return_type_tokens(ty: &Type) -> TokenStream {
    let ty = type_tokens(ty);
    quote! { -> #ty }
}

/// A fn pointer parameter, with its name when one is written.
fn bare_fn_arg_tokens(arg: &BareFnArg) -> TokenStream {
    let ty = type_tokens(&arg.ty);
    match &arg.name {
        Some(name) => {
            let colon = punct_tokens(':', arg.colon.unwrap_or_else(|| name.span()));
            quote! { #name #colon #ty }
        }
        None => ty,
    }
}

impl ToTokens for Type {
    fn to_tokens(&self, tokens: &mut TokenStream) {
        type_tokens_into(self, tokens);
    }
}

impl PartialEq for Type {
    fn eq(&self, other: &Self) -> bool {
        identity_tokens(self) == identity_tokens(other)
    }
}

impl Eq for Type {}

impl std::hash::Hash for Type {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        identity_hash(self, state);
    }
}

/// `bounded: bounds`.  A bare path that names a lifetime is only one with [`where_predicate_tokens_with`].
#[cfg(feature = "generics")]
pub fn where_predicate_tokens(pred: &WherePredicate) -> TokenStream {
    where_predicate_tokens_with(pred, &HashSet::new())
}

#[cfg(feature = "generics")]
impl ToTokens for WherePredicate {
    fn to_tokens(&self, tokens: &mut TokenStream) {
        where_predicate_tokens_with_into(self, &HashSet::new(), tokens);
    }
}

#[cfg(feature = "generics")]
impl ToTokens for Bound {
    fn to_tokens(&self, tokens: &mut TokenStream) {
        tokens.extend(self.tokens());
    }
}

/// The lifetime names declared by `g`, which [`bound_tokens`] also recognises
/// in bare paths.  `static` is always recognised, so it is not in the set.
#[cfg(feature = "generics")]
pub fn lifetime_names(g: Option<&Generics>) -> HashSet<&Ident> {
    let mut out = HashSet::new();
    if let Some(g) = g {
        for param in &g.params {
            if let GenericParam::Lifetime { ident, .. } = param {
                out.insert(ident);
            }
        }
    }
    out
}

/// Render a bound.  A bare path named like one of `lifetimes`, or `static`, is
/// rendered as a lifetime, for callers that build bounds without
/// [`Type::Lifetime`].
pub fn bound_tokens(ty: &Type, lifetimes: &HashSet<&Ident>) -> TokenStream {
    let mut out = TokenStream::new();
    bound_tokens_into(ty, lifetimes, &mut out);
    out
}

/// Appends a bound.
pub(crate) fn bound_tokens_into(ty: &Type, lifetimes: &HashSet<&Ident>, out: &mut TokenStream) {
    if let Type::Path(path) = ty {
        if !path.leading_colon && path.segments.len() == 1 && path.qself.is_none() {
            let ident = &path.segments[0].ident;
            if path.segments[0].args.is_empty() && (ident == "static" || lifetimes.contains(ident))
            {
                push_lifetime(out, ident);
                return;
            }
        }
    }
    type_tokens_into(ty, out);
}

/// The grammar keeps a trailing `;` of a `where` clause in the last predicate;
/// it must not be re-emitted inside an impl's generics.
#[cfg(feature = "generics")]
fn without_trailing_semi(tokens: TokenStream) -> TokenStream {
    let mut trees: Vec<TokenTree> = tokens.into_iter().collect();
    if matches!(trees.last(), Some(TokenTree::Punct(p)) if p.as_char() == ';') {
        trees.pop();
    }
    trees.into_iter().collect()
}

/// `bounded: bounds`, writing a bare path named like one of `lifetimes` as a lifetime.
#[cfg(feature = "generics")]
pub fn where_predicate_tokens_with(
    pred: &WherePredicate,
    lifetimes: &HashSet<&Ident>,
) -> TokenStream {
    let mut out = TokenStream::new();
    where_predicate_tokens_with_into(pred, lifetimes, &mut out);
    out
}

/// Appends a predicate, dropping the trailing `;` the grammar keeps in the last one.
#[cfg(feature = "generics")]
pub(crate) fn where_predicate_tokens_with_into(
    pred: &WherePredicate,
    lifetimes: &HashSet<&Ident>,
    out: &mut TokenStream,
) {
    if pred.bounds.last().is_some_and(ends_with_semi) {
        let mut tokens = TokenStream::new();
        predicate_body_into(pred, lifetimes, &mut tokens);
        out.extend(without_trailing_semi(tokens));
    } else {
        predicate_body_into(pred, lifetimes, out);
    }
}

/// Whether emitting this bound would end with the `;` the grammar keeps.
#[cfg(feature = "generics")]
fn ends_with_semi(bound: &Bound) -> bool {
    match bound {
        Bound::Trait(Type::Opaque(tokens)) => matches!(
            tokens.clone().into_iter().last(),
            Some(TokenTree::Punct(p)) if p.as_char() == ';'
        ),
        Bound::Maybe { bound, .. } => ends_with_semi(bound),
        Bound::Lifetime(_) | Bound::Trait(_) | Bound::For { .. } => false,
    }
}

#[cfg(feature = "generics")]
fn predicate_body_into(pred: &WherePredicate, lifetimes: &HashSet<&Ident>, out: &mut TokenStream) {
    bound_tokens_into(&pred.bounded, lifetimes, out);
    push_punct(out, ':');
    for (index, bound) in pred.bounds.iter().enumerate() {
        if index > 0 {
            push_punct(out, '+');
        }
        out.extend(bound.tokens());
    }
}

/// Render a `where` clause, or nothing when there are no predicates.
pub fn where_clause_tokens(preds: &[TokenStream]) -> TokenStream {
    if preds.is_empty() {
        TokenStream::new()
    } else {
        quote! { where #(#preds),* }
    }
}

/// Appends a `where` clause for predicates, or nothing when there are none.
#[cfg(feature = "generics")]
pub(crate) fn where_clause_into(
    preds: &[WherePredicate],
    lifetimes: &HashSet<&Ident>,
    out: &mut TokenStream,
) {
    if preds.is_empty() {
        return;
    }
    push_ident(out, "where");
    for (index, pred) in preds.iter().enumerate() {
        if index > 0 {
            push_punct(out, ',');
        }
        where_predicate_tokens_with_into(pred, lifetimes, out);
    }
}

#[cfg(feature = "generics")]
fn generic_param_tokens_into(param: &GenericParam, out: &mut TokenStream) {
    match param {
        GenericParam::Lifetime {
            attrs,
            ident,
            bounds,
        } => {
            for attr in attrs {
                attr.to_tokens(out);
            }
            push_lifetime(out, ident);
            bounds_into(bounds, out);
        }
        GenericParam::Type {
            attrs,
            ident,
            bounds,
            default,
        } => {
            for attr in attrs {
                attr.to_tokens(out);
            }
            out.extend(std::iter::once(TokenTree::Ident(ident.clone())));
            bounds_into(bounds, out);
            if let Some(default) = default {
                push_punct(out, '=');
                out.extend(default.clone());
            }
        }
        GenericParam::Const {
            attrs,
            ident,
            ty,
            default,
        } => {
            for attr in attrs {
                attr.to_tokens(out);
            }
            push_ident(out, "const");
            out.extend(std::iter::once(TokenTree::Ident(ident.clone())));
            push_punct(out, ':');
            type_tokens_into(ty, out);
            if let Some(default) = default {
                push_punct(out, '=');
                out.extend(default.clone());
            }
        }
    }
}

/// Appends `: bound + bound`, or nothing without bounds.
#[cfg(feature = "generics")]
fn bounds_into(bounds: &[Bound], out: &mut TokenStream) {
    if bounds.is_empty() {
        return;
    }
    push_punct(out, ':');
    for (index, bound) in bounds.iter().enumerate() {
        if index > 0 {
            push_punct(out, '+');
        }
        out.extend(bound.tokens());
    }
}

/// The parameters in declaration order: lifetimes first, then the rest.
#[cfg(feature = "generics")]
fn declaration_params(g: &Generics) -> impl Iterator<Item = &GenericParam> {
    g.params
        .iter()
        .filter(|param| matches!(param, GenericParam::Lifetime { .. }))
        .chain(
            g.params
                .iter()
                .filter(|param| !matches!(param, GenericParam::Lifetime { .. })),
        )
}

/// The generics as an item declares them: bounds and defaults in `<...>`, then
/// the `where` clause.  [`generics_for_impl`] drops the defaults instead.
#[cfg(feature = "generics")]
pub fn generics_declaration(g: &Generics) -> TokenStream {
    let mut out = TokenStream::new();
    generics_declaration_into(g, &mut out);
    out
}

#[cfg(feature = "generics")]
pub(crate) fn generics_declaration_into(g: &Generics, out: &mut TokenStream) {
    let lifetimes = lifetime_names(Some(g));
    let mut params = declaration_params(g).peekable();
    if params.peek().is_some() {
        push_punct(out, '<');
        for (index, param) in params.enumerate() {
            if index > 0 {
                push_punct(out, ',');
            }
            generic_param_tokens_into(param, out);
        }
        push_punct(out, '>');
    }
    if let Some(clause) = &g.where_clause {
        where_clause_into(&clause.predicates, &lifetimes, out);
    }
}

/// The declaration form: parameters with their bounds and defaults, then the
/// `where` clause, lifetimes first.  [`generics_for_impl`] is the impl form.
#[cfg(feature = "generics")]
impl ToTokens for Generics {
    fn to_tokens(&self, tokens: &mut TokenStream) {
        generics_declaration_into(self, tokens);
    }
}

#[cfg(feature = "generics")]
impl ToTokens for GenericParam {
    fn to_tokens(&self, tokens: &mut TokenStream) {
        generic_param_tokens_into(self, tokens);
    }
}

#[cfg(feature = "generics")]
impl ToTokens for WhereClause {
    fn to_tokens(&self, tokens: &mut TokenStream) {
        where_clause_into(&self.predicates, &HashSet::new(), tokens);
    }
}

impl ToTokens for GenericArg {
    fn to_tokens(&self, tokens: &mut TokenStream) {
        generic_arg_tokens_into(self, tokens);
    }
}

/// Render the three halves of an `impl` header from a frozen [`Generics`].
///
/// Returns `(impl_generics, ty_generics, where_clause)`, matching syn's
/// `split_for_impl` convention: the first two include their `<...>` (and are
/// empty when there are no parameters), the last includes `where` (and is
/// empty when there are no predicates).
///
/// ```
/// use quote::quote;
/// use winnow_syn::generics::parse_generics;
///
/// let g = parse_generics("<'a, T: 'static> where T: 'a".parse().unwrap()).unwrap();
/// let (impl_generics, ty_generics, where_clause) =
///     winnow_syn::emit::generics_for_impl(&g);
/// assert_eq!(
///     quote! { impl #impl_generics Trait for S #ty_generics #where_clause }.to_string(),
///     "impl < 'a , T : 'static > Trait for S < 'a , T > where T : 'a"
/// );
/// ```
#[cfg(feature = "generics")]
pub fn generics_for_impl(g: &Generics) -> (TokenStream, TokenStream, TokenStream) {
    let lifetimes = lifetime_names(Some(g));
    let mut decl_params = TokenStream::new();
    let mut ty_args = TokenStream::new();
    let mut first = true;

    // A lifetime must come first in a generic parameter list, and its bounds
    // stay on it rather than moving to the `where` clause.
    for param in declaration_params(g) {
        if first {
            push_punct(&mut decl_params, '<');
            push_punct(&mut ty_args, '<');
        } else {
            push_punct(&mut decl_params, ',');
            push_punct(&mut ty_args, ',');
        }
        first = false;
        match param {
            // As syn's `ImplGenerics`, the declaration keeps the attributes; the arguments do not.
            GenericParam::Lifetime {
                attrs,
                ident,
                bounds,
            } => {
                for attr in attrs {
                    attr.to_tokens(&mut decl_params);
                }
                push_lifetime(&mut decl_params, ident);
                bounds_into(bounds, &mut decl_params);
                push_lifetime(&mut ty_args, ident);
            }
            GenericParam::Type {
                attrs,
                ident,
                bounds,
                ..
            } => {
                for attr in attrs {
                    attr.to_tokens(&mut decl_params);
                }
                decl_params.extend(std::iter::once(TokenTree::Ident(ident.clone())));
                bounds_into(bounds, &mut decl_params);
                ty_args.extend(std::iter::once(TokenTree::Ident(ident.clone())));
            }
            GenericParam::Const {
                attrs, ident, ty, ..
            } => {
                for attr in attrs {
                    attr.to_tokens(&mut decl_params);
                }
                push_ident(&mut decl_params, "const");
                decl_params.extend(std::iter::once(TokenTree::Ident(ident.clone())));
                push_punct(&mut decl_params, ':');
                type_tokens_into(ty, &mut decl_params);
                ty_args.extend(std::iter::once(TokenTree::Ident(ident.clone())));
            }
        }
    }

    if !first {
        push_punct(&mut decl_params, '>');
        push_punct(&mut ty_args, '>');
    }
    let mut where_clause = TokenStream::new();
    if let Some(clause) = &g.where_clause {
        where_clause_into(&clause.predicates, &lifetimes, &mut where_clause);
    }

    (decl_params, ty_args, where_clause)
}

/// A name without its `r#`, as serde names raw identifiers.
pub fn unraw(name: &str) -> &str {
    name.strip_prefix("r#").unwrap_or(name)
}

/// A field's name (snake case in Rust) in a serde `rename_all` style; unknown styles leave it unchanged.
pub fn apply_field_style(style: Option<&str>, name: &str) -> String {
    match style {
        None | Some("lowercase") | Some("snake_case") => name.to_string(),
        Some("UPPERCASE") | Some("SCREAMING_SNAKE_CASE") => name.to_uppercase(),
        Some("PascalCase") | Some("camelCase") => {
            let mut out = String::new();
            let mut upper = style == Some("PascalCase");
            for ch in name.chars() {
                if ch == '_' {
                    upper = true;
                } else if upper {
                    out.extend(ch.to_uppercase());
                    upper = false;
                } else {
                    out.push(ch);
                }
            }
            out
        }
        Some("kebab-case") => name.replace('_', "-"),
        Some("SCREAMING-KEBAB-CASE") => name.replace('_', "-").to_uppercase(),
        _ => name.to_string(),
    }
}

/// Apply a rename style to a variant name (Pascal case in Rust source).
pub fn apply_variant_style(style: Option<&str>, name: &str) -> String {
    match style {
        None | Some("PascalCase") => name.to_string(),
        Some("lowercase") => name.to_lowercase(),
        Some("UPPERCASE") => name.to_uppercase(),
        Some("camelCase") => {
            let mut chars = name.chars();
            match chars.next() {
                Some(first) => {
                    let mut out: String = first.to_lowercase().collect();
                    out.push_str(chars.as_str());
                    out
                }
                None => String::new(),
            }
        }
        Some(
            style @ ("snake_case" | "SCREAMING_SNAKE_CASE" | "kebab-case" | "SCREAMING-KEBAB-CASE"),
        ) => {
            let sep = if style.to_ascii_lowercase().contains("kebab") {
                '-'
            } else {
                '_'
            };
            let upper = style.starts_with("SCREAMING");
            let mut out = String::new();
            for (index, ch) in name.chars().enumerate() {
                if ch.is_uppercase() && index > 0 {
                    out.push(sep);
                }
                if upper {
                    out.extend(ch.to_uppercase());
                } else {
                    out.extend(ch.to_lowercase());
                }
            }
            out
        }
        _ => name.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[cfg(feature = "generics")]
    use crate::generics::parse_generics;
    use crate::ty::parse_type;

    #[test]
    fn type_interpolates_directly_in_quote() {
        let ty = parse_type(
            "std::collections::HashMap<String, &'a [u8]>"
                .parse()
                .unwrap(),
        )
        .unwrap();
        assert_eq!(quote! { #ty }.to_string(), type_tokens(&ty).to_string());
        assert_eq!(
            quote! { fn f(value: #ty) }.to_string(),
            quote! { fn f(value: std::collections::HashMap<String, &'a [u8]>) }.to_string()
        );
    }

    #[test]
    fn other_nodes_interpolate_directly_in_quote() {
        let path = crate::ty::parse_type("Vec<u8>".parse().unwrap()).unwrap();
        let crate::ty::Type::Path(path) = path else {
            panic!("expected path type")
        };
        assert_eq!(quote! { #path }.to_string(), path_tokens(&path).to_string());

        #[cfg(feature = "expr")]
        {
            let expr = crate::expr::parse_expr("vec![1, 2]".parse().unwrap()).unwrap();
            assert_eq!(quote! { #expr }.to_string(), expr_tokens(&expr).to_string());
            let source = "s.parse::<Vec<u8>>()";
            let expr = crate::expr::parse_expr(source.parse().unwrap()).unwrap();
            let expected: TokenStream = source.parse().unwrap();
            let compact = |tokens: TokenStream| tokens.to_string().replace(' ', "");
            assert_eq!(compact(expr_tokens(&expr)), compact(expected));
        }

        #[cfg(feature = "generics")]
        {
            let g = parse_generics("<T> where T: 'static + Clone".parse().unwrap()).unwrap();
            let pred = &g.where_clause.unwrap().predicates[0];
            assert_eq!(
                quote! { #pred }.to_string(),
                where_predicate_tokens(pred).to_string()
            );
        }
    }

    #[test]
    fn types_compare_by_their_tokens() {
        use std::collections::hash_map::DefaultHasher;
        use std::hash::{Hash, Hasher};
        let a = parse_type("Vec<u8>".parse().unwrap()).unwrap();
        let b = parse_type("Vec < u8 >".parse().unwrap()).unwrap();
        let c = parse_type("Vec<i8>".parse().unwrap()).unwrap();
        assert_eq!(a, b);
        assert_ne!(a, c);
        let hash = |ty: &Type| {
            let mut hasher = DefaultHasher::new();
            ty.hash(&mut hasher);
            hasher.finish()
        };
        assert_eq!(hash(&a), hash(&b));
    }

    #[cfg(feature = "expr")]
    #[test]
    fn expressions_compare_by_their_tokens() {
        use std::collections::hash_map::DefaultHasher;
        use std::hash::{Hash, Hasher};
        let a = crate::expr::parse_expr("a + b".parse().unwrap()).unwrap();
        let b = crate::expr::parse_expr("a+b".parse().unwrap()).unwrap();
        let c = crate::expr::parse_expr("a - b".parse().unwrap()).unwrap();
        assert_eq!(a, b);
        assert_ne!(a, c);
        let hash = |expr: &crate::expr::Expr| {
            let mut hasher = DefaultHasher::new();
            expr.hash(&mut hasher);
            hasher.finish()
        };
        assert_eq!(hash(&a), hash(&b));
        assert_ne!(hash(&a), hash(&c));
    }

    #[cfg(feature = "pat")]
    #[test]
    fn patterns_compare_by_their_tokens() {
        let a = crate::pat::parse_pattern("Some(x)".parse().unwrap()).unwrap();
        let b = crate::pat::parse_pattern("Some ( x )".parse().unwrap()).unwrap();
        let c = crate::pat::parse_pattern("None".parse().unwrap()).unwrap();
        assert_eq!(a, b);
        assert_ne!(a, c);
    }

    #[cfg(feature = "generics")]
    #[test]
    fn generic_params_emit_bounds_and_defaults() {
        let g = parse_generics(
            "<'a: 'b, T: Clone = u8, const N: usize = 3>"
                .parse()
                .unwrap(),
        )
        .unwrap();
        let emitted: Vec<String> = g
            .params
            .iter()
            .map(|param| param.to_token_stream().to_string())
            .collect();
        assert_eq!(
            emitted,
            ["'a : 'b", "T : Clone = u8", "const N : usize = 3"]
        );
    }

    #[cfg(feature = "generics")]
    #[test]
    fn generics_emit_as_a_declaration() {
        let g = parse_generics("<T: Clone = u8> where T: Send".parse().unwrap()).unwrap();
        let emitted = quote! { #g }.to_string();
        assert_eq!(emitted, generics_declaration(&g).to_string());
        assert!(emitted.contains("= u8"), "{emitted}");
        assert!(emitted.contains("where T : Send"), "{emitted}");
    }

    #[cfg(feature = "generics")]
    #[test]
    fn where_clause_emits_every_predicate() {
        let g = parse_generics("<T> where T: Clone + 'static, U: Send".parse().unwrap()).unwrap();
        let clause = g.where_clause.unwrap();
        assert_eq!(
            clause.to_token_stream().to_string(),
            quote! { where T: Clone + 'static, U: Send }.to_string()
        );
    }

    #[cfg(feature = "generics")]
    #[test]
    fn where_clause_keeps_a_type_named_de() {
        let g = parse_generics("<T> where de: Clone".parse().unwrap()).unwrap();
        let pred = &g.where_clause.unwrap().predicates[0];
        assert_eq!(pred.to_token_stream().to_string(), "de : Clone");
        assert!(!lifetime_names(None).contains(&Ident::new("de", Span::call_site())));

        // A real lifetime still keeps its apostrophe.
        let g = parse_generics("<'de> where 'de: 'static".parse().unwrap()).unwrap();
        let pred = &g.where_clause.unwrap().predicates[0];
        assert_eq!(pred.to_token_stream().to_string(), "'de : 'static");
    }

    #[test]
    fn generic_args_emit_as_written() {
        let path = crate::path::parse_path("Vec<'a, T, 3, Item = u8, _>".parse().unwrap()).unwrap();
        let emitted: Vec<String> = path.segments[0]
            .args
            .args
            .iter()
            .map(|arg| arg.to_token_stream().to_string())
            .collect();
        assert_eq!(emitted, ["'a", "T", "3", "Item = u8", "_"]);
    }

    #[cfg(feature = "generics")]
    #[test]
    fn declaration_keeps_defaults_that_impl_generics_drop() {
        let g = parse_generics(
            "<T: Clone = u8, const N: usize = 3> where T: Send"
                .parse()
                .unwrap(),
        )
        .unwrap();
        let declaration = generics_declaration(&g).to_string();
        assert!(declaration.contains("T : Clone = u8"), "{declaration}");
        assert!(declaration.contains("const N : usize = 3"), "{declaration}");
        assert!(declaration.contains("where T : Send"), "{declaration}");
        let (impl_generics, _, _) = generics_for_impl(&g);
        assert!(!impl_generics.to_string().contains("= u8"));
    }

    #[cfg(feature = "generics")]
    #[test]
    fn generics_for_impl_puts_lifetimes_first() {
        use crate::generics::GenericParam;
        use proc_macro2::Span;
        let g = Generics {
            params: vec![
                GenericParam::Type {
                    attrs: Vec::new(),
                    ident: Ident::new("T", Span::call_site()),
                    bounds: Vec::new(),
                    default: None,
                },
                GenericParam::Lifetime {
                    attrs: Vec::new(),
                    ident: Ident::new("a", Span::call_site()),
                    bounds: vec![Bound::Lifetime(Ident::new("b", Span::call_site()))],
                },
            ],
            where_clause: None,
            open: None,
        };
        let (impl_generics, ty_generics, where_clause) = generics_for_impl(&g);
        assert_eq!(
            impl_generics.to_string(),
            quote! { <'a: 'b, T> }.to_string()
        );
        assert_eq!(ty_generics.to_string(), quote! { <'a, T> }.to_string());
        assert!(where_clause.is_empty());
    }

    #[cfg(feature = "generics")]
    #[test]
    fn generics_for_impl_keeps_lifetime_bounds() {
        let g = parse_generics(
            "<'a, T: 'static, const N: usize> where T: 'a, Vec<T>: Clone"
                .parse()
                .unwrap(),
        )
        .unwrap();

        let crate::generics::GenericParam::Type { bounds, .. } = &g.params[1] else {
            panic!("expected type parameter")
        };
        assert_eq!(bounds[0].tokens().to_string(), "'static");

        let (impl_generics, ty_generics, where_clause) = generics_for_impl(&g);
        assert_eq!(
            impl_generics.to_string(),
            quote! { <'a, T: 'static, const N: usize> }.to_string()
        );
        assert_eq!(ty_generics.to_string(), quote! { <'a, T, N> }.to_string());
        assert_eq!(
            where_clause.to_string(),
            quote! { where T: 'a, Vec<T>: Clone }.to_string()
        );

        let header = quote! {
            impl #impl_generics Trait for S #ty_generics #where_clause {}
        }
        .to_string();
        assert!(header.contains("T : 'static"), "header: {header}");
        assert!(header.contains("where T : 'a"), "header: {header}");
    }
}
