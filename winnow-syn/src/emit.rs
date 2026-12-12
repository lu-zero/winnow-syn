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
use crate::generics::{GenericParam, Generics, WherePredicate};
use crate::path::{GenericArg, GenericArgs, Path};
use crate::ty::Type;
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

/// Render a path as written.
pub fn path_tokens(path: &Path) -> TokenStream {
    path_tokens_with(path, false)
}

/// Render a path; in an expression or a pattern generic arguments need `::<`: `Vec<u8>::new()` does not parse.
pub(crate) fn path_tokens_with(path: &Path, expr: bool) -> TokenStream {
    let mut out = TokenStream::new();
    if let Some(q) = &path.qself {
        let ty = type_tokens(&q.ty);
        let trait_ = q.trait_.as_ref().map(|t| {
            let t = path_tokens(t);
            quote! { as #t }
        });
        let lt = punct_tokens('<', q.span);
        out.extend(quote! { #lt #ty #trait_ > });
    }
    if path.leading_colon || path.qself.is_some() {
        out.extend(colon_pair_tokens(path.span()));
    }
    for (index, segment) in path.segments.iter().enumerate() {
        if index > 0 {
            out.extend(colon_pair_tokens(segment.ident.span()));
        }
        out.extend(std::iter::once(TokenTree::Ident(segment.ident.clone())));
        out.extend(generic_args_tokens(
            &segment.args,
            expr,
            segment.ident.span(),
        ));
    }
    out
}

/// The `<…>` of a segment, nothing when none was written; `expr` asks for a turbofish.
pub(crate) fn generic_args_tokens(args: &GenericArgs, expr: bool, span: Span) -> TokenStream {
    if !args.bracketed && args.is_empty() {
        return TokenStream::new();
    }
    let mut out = TokenStream::new();
    if args.turbofish || expr {
        out.extend(colon_pair_tokens(span));
    }
    let list = args.args.iter().map(generic_arg_tokens);
    let lt = punct_tokens('<', args.open_span.unwrap_or(span));
    out.extend(quote! { #lt #(#list),* > });
    out
}

fn generic_arg_tokens(arg: &GenericArg) -> TokenStream {
    match arg {
        GenericArg::Lifetime(l) => lifetime_tokens(l),
        GenericArg::Type(ty) => type_tokens(ty),
        GenericArg::Const(c) => c.tokens(),
        GenericArg::Binding(b) => {
            let ident = &b.ident;
            let args = generic_args_tokens(&b.args, false, b.ident.span());
            let eq = punct_tokens('=', b.eq_span);
            let value = type_tokens(&b.value);
            quote! { #ident #args #eq #value }
        }
        GenericArg::Bound(b) => {
            let ident = &b.ident;
            let args = generic_args_tokens(&b.args, false, b.ident.span());
            let bounds = b.bounds.iter().map(type_tokens);
            quote! { #ident #args : #(#bounds)+* }
        }
        GenericArg::Infer(span) => Ident::new("_", *span).into_token_stream(),
    }
}

impl ToTokens for Path {
    fn to_tokens(&self, tokens: &mut TokenStream) {
        tokens.extend(path_tokens(self));
    }
}

/// Render a `Type` into tokens.  `Type::Opaque` keeps its tokens; the others
/// are rebuilt from their parts.
pub fn type_tokens(ty: &Type) -> TokenStream {
    match ty {
        Type::Path(path) => path_tokens(path),
        Type::Ref {
            lifetime,
            mutable,
            inner,
        } => {
            let inner = type_tokens(inner);
            match (lifetime, mutable) {
                (Some(l), true) => {
                    let l = lifetime_tokens(l);
                    quote! { & #l mut #inner }
                }
                (Some(l), false) => {
                    let l = lifetime_tokens(l);
                    quote! { & #l #inner }
                }
                (None, true) => quote! { & mut #inner },
                (None, false) => quote! { & #inner },
            }
        }
        Type::Tuple(tys) => {
            let tys = tys.iter().map(type_tokens);
            quote! { ( #(#tys,)* ) }
        }
        Type::Array { elem, len } => {
            let elem = type_tokens(elem);
            quote! { [ #elem ; #len ] }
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
            let inputs = inputs.iter().map(type_tokens).chain(dots);
            let output = output.as_deref().map(return_type_tokens);
            quote! { #unsafety #abi fn( #(#inputs),* ) #output }
        }
        Type::TraitFn {
            path,
            inputs,
            output,
        } => {
            let path = path_tokens(path);
            let inputs = inputs.iter().map(type_tokens);
            let output = output.as_deref().map(return_type_tokens);
            quote! { #path ( #(#inputs),* ) #output }
        }
        Type::Lifetime(ident) => lifetime_tokens(ident),
        Type::PreciseCapture(args) => {
            let args = args.iter().map(generic_arg_tokens);
            quote! { use < #(#args),* > }
        }
        Type::TraitObject { dyn_, bounds } => {
            let dyn_ = dyn_.then(|| quote! { dyn });
            let bounds = bounds.iter().map(type_tokens);
            quote! { #dyn_ #(#bounds)+* }
        }
        Type::ImplTrait(bounds) => {
            let bounds = bounds.iter().map(type_tokens);
            quote! { impl #(#bounds)+* }
        }
        Type::Paren(inner) => {
            let inner = type_tokens(inner);
            quote! { ( #inner ) }
        }
        Type::Ptr { mutable, inner } => {
            let inner = type_tokens(inner);
            if *mutable {
                quote! { * mut #inner }
            } else {
                quote! { * const #inner }
            }
        }
        Type::SelfType => {
            let mut self_ident = Ident::new("Self", ty.span());
            self_ident.set_span(ty.span());
            std::iter::once(TokenTree::Ident(self_ident)).collect()
        }
        Type::Slice(inner) => {
            let inner = type_tokens(inner);
            quote! { [ #inner ] }
        }
        Type::Macro {
            path,
            bang,
            delimiter,
            args,
        } => {
            let bang_span = *bang;
            let path = path_tokens(path);
            let bang = punct_tokens('!', bang_span);
            let mut group = Group::new(*delimiter, args.clone());
            group.set_span(bang_span);
            quote! { #path #bang #group }
        }
        Type::Forall { lifetimes, inner } => {
            let lifetimes = lifetimes.iter().map(for_lifetime_tokens);
            let inner = type_tokens(inner);
            quote! { for < #(#lifetimes),* > #inner }
        }
        Type::Maybe(inner) => {
            let inner = type_tokens(inner);
            let question = punct_tokens('?', ty.span());
            quote! { #question #inner }
        }
        Type::Never => punct_tokens('!', ty.span()),
        Type::Infer => {
            let mut ident = Ident::new("_", ty.span());
            ident.set_span(ty.span());
            std::iter::once(TokenTree::Ident(ident)).collect()
        }
        Type::Opaque(tokens) => tokens.clone(),
    }
}

fn return_type_tokens(ty: &Type) -> TokenStream {
    let ty = type_tokens(ty);
    quote! { -> #ty }
}

impl ToTokens for Type {
    fn to_tokens(&self, tokens: &mut TokenStream) {
        tokens.extend(type_tokens(self));
    }
}

/// `bounded: bounds`.  A bare path that names a lifetime is only one with [`where_predicate_tokens_with`].
#[cfg(feature = "generics")]
pub fn where_predicate_tokens(pred: &WherePredicate) -> TokenStream {
    where_predicate_tokens_with(pred, &lifetime_names(None))
}

#[cfg(feature = "generics")]
impl ToTokens for WherePredicate {
    fn to_tokens(&self, tokens: &mut TokenStream) {
        tokens.extend(where_predicate_tokens(self));
    }
}

/// The lifetime names that [`bound_tokens`] recognises in bare paths.
#[cfg(feature = "generics")]
pub fn lifetime_names(g: Option<&Generics>) -> HashSet<String> {
    let mut out = HashSet::from(["static".to_string(), "de".to_string()]);
    if let Some(g) = g {
        for param in &g.params {
            if let GenericParam::Lifetime { ident, .. } = param {
                out.insert(ident.to_string());
            }
        }
    }
    out
}

/// Render a bound.  A bare path named like one of `lifetimes` is rendered as a
/// lifetime, for callers that build bounds without [`Type::Lifetime`].
pub fn bound_tokens(ty: &Type, lifetimes: &HashSet<String>) -> TokenStream {
    if let Type::Path(path) = ty {
        if !path.leading_colon
            && path.segments.len() == 1
            && path.qself.is_none()
            && path.segments[0].args.is_empty()
            && lifetimes.contains(&path.segments[0].ident.to_string())
        {
            return lifetime_tokens(&path.segments[0].ident);
        }
    }
    type_tokens(ty)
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
    lifetimes: &HashSet<String>,
) -> TokenStream {
    let bounded = bound_tokens(&pred.bounded, lifetimes);
    let bounds = pred.bounds.iter().map(|b| bound_tokens(b, lifetimes));
    without_trailing_semi(quote! { #bounded : #(#bounds)+* })
}

/// Render a `where` clause, or nothing when there are no predicates.
pub fn where_clause_tokens(preds: &[TokenStream]) -> TokenStream {
    if preds.is_empty() {
        TokenStream::new()
    } else {
        quote! { where #(#preds),* }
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
    let mut decl_params: Vec<TokenStream> = Vec::new();
    let mut ty_args: Vec<TokenStream> = Vec::new();

    for param in &g.params {
        match param {
            // As syn's `ImplGenerics`, the declaration keeps the attributes; the arguments do not.
            GenericParam::Lifetime { attrs, ident } => {
                let lifetime = lifetime_tokens(ident);
                decl_params.push(quote! { #(#attrs)* #lifetime });
                ty_args.push(lifetime);
            }
            GenericParam::Type {
                attrs,
                ident,
                bounds,
                ..
            } => {
                let bounds: Vec<TokenStream> =
                    bounds.iter().map(|b| bound_tokens(b, &lifetimes)).collect();
                if bounds.is_empty() {
                    decl_params.push(quote! { #(#attrs)* #ident });
                } else {
                    decl_params.push(quote! { #(#attrs)* #ident : #(#bounds)+* });
                }
                ty_args.push(quote! { #ident });
            }
            GenericParam::Const {
                attrs, ident, ty, ..
            } => {
                let ty = type_tokens(ty);
                decl_params.push(quote! { #(#attrs)* const #ident : #ty });
                ty_args.push(quote! { #ident });
            }
        }
    }

    let impl_generics = if decl_params.is_empty() {
        TokenStream::new()
    } else {
        quote! { < #(#decl_params),* > }
    };
    let ty_generics = if ty_args.is_empty() {
        TokenStream::new()
    } else {
        quote! { < #(#ty_args),* > }
    };
    let preds: Vec<TokenStream> = g
        .where_clause
        .as_ref()
        .map(|wc| {
            wc.predicates
                .iter()
                .map(|p| where_predicate_tokens_with(p, &lifetimes))
                .collect()
        })
        .unwrap_or_default();
    let where_clause = where_clause_tokens(&preds);

    (impl_generics, ty_generics, where_clause)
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
        assert_eq!(type_tokens(&bounds[0]).to_string(), "'static");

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
