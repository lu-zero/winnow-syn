//! Token rendering shared by derive implementations built on winnow-syn.
//!
//! These helpers take the generic AST nodes from this crate and emit Rust
//! tokens. Deser-specific naming and codegen lives in `deser-derive-winnow`.

use crate::expr::{
    Block, Cond, Expr, Label, Lit, MatchArm, Member, RangeOp, Stmt, StmtKind, StructField,
};
#[cfg(feature = "generics")]
use crate::generics::{GenericParam, Generics, WherePredicate};
use crate::ty::{PathType, Type};
use crate::*;
use proc_macro2::{Punct, Spacing, TokenStream};
use quote::{quote, quote_spanned, ToTokens};
use std::collections::HashSet;
use std::ffi::CStr;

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
    fn span(&self) -> Span;
}

impl TokenSpan for PathType {
    fn span(&self) -> Span {
        self.segments
            .first()
            .map(|s| s.ident.span())
            .unwrap_or_else(Span::call_site)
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

/// Render a path in type position.
pub fn path_tokens(path: &PathType) -> TokenStream {
    path_tokens_with(path, false)
}

/// Render a path, with a turbofish before generic arguments in expression
/// position: `Vec<u8>::new()` does not parse there.
fn path_tokens_with(path: &PathType, turbofish: bool) -> TokenStream {
    let mut out = TokenStream::new();
    if path.leading_colon {
        out.extend(colon_pair_tokens(path.span()));
    }
    for (index, segment) in path.segments.iter().enumerate() {
        if index > 0 {
            out.extend(colon_pair_tokens(segment.ident.span()));
        }
        let ident = &segment.ident;
        out.extend(std::iter::once(TokenTree::Ident(ident.clone())));
        if !segment.args.is_empty() {
            if turbofish {
                out.extend(colon_pair_tokens(segment.ident.span()));
            }
            let args = segment.args.iter().map(type_tokens);
            out.extend(quote! { < #(#args),* > });
        }
    }
    out
}

impl ToTokens for PathType {
    fn to_tokens(&self, tokens: &mut TokenStream) {
        tokens.extend(path_tokens(self));
    }
}

/// Render a frozen `Type` back into tokens (preserving its tokens verbatim).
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
            output,
        } => {
            let unsafety = unsafety.then(|| quote! { unsafe });
            let abi = abi.as_ref().map(|abi| {
                let name = &abi.name;
                quote_spanned! { abi.span=> extern #name }
            });
            let inputs = inputs.iter().map(type_tokens);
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
        Type::TraitObject(bounds) | Type::ImplTrait(bounds) => {
            let is_dyn = matches!(ty, Type::TraitObject(_));
            let bounds = bounds.iter().map(type_tokens);
            if is_dyn {
                quote! { dyn #(#bounds)+* }
            } else {
                quote! { impl #(#bounds)+* }
            }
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
        Type::Macro { path, bang, args } => {
            let bang_span = *bang;
            let path = path_tokens(path);
            let bang = punct_tokens('!', bang_span);
            let mut group = Group::new(Delimiter::Parenthesis, args.clone());
            group.set_span(bang_span);
            quote! { #path #bang #group }
        }
        Type::AssocBinding { ident, value } => {
            let value = type_tokens(value);
            quote! { #ident = #value }
        }
        Type::Forall { lifetimes, inner } => {
            let lifetimes = lifetimes.iter().map(lifetime_tokens);
            let inner = type_tokens(inner);
            quote! { for < #(#lifetimes),* > #inner }
        }
        Type::Maybe(inner) => {
            let inner = type_tokens(inner);
            let question = punct_tokens('?', ty.span());
            quote! { #question #inner }
        }
        Type::Qualified {
            leading_colon,
            qself,
            trait_path,
            assoc,
        } => {
            let qself = type_tokens(qself);
            let assoc = path_tokens(assoc);
            let mut out = if *leading_colon {
                colon_pair_tokens(ty.span())
            } else {
                TokenStream::new()
            };
            match trait_path {
                Some(path) => {
                    let path = path_tokens(path);
                    out.extend(quote! { < #qself as #path > :: #assoc });
                }
                None => out.extend(quote! { < #qself > :: #assoc }),
            }
            out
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

/// Render an operator such as `+=` into puncts with rustc joint spacing.
fn op_tokens(op: &str) -> TokenStream {
    op.parse().unwrap_or_else(|_| TokenStream::new())
}

fn member_tokens(member: &Member) -> TokenStream {
    match member {
        Member::Named(ident) => std::iter::once(TokenTree::Ident(ident.clone())).collect(),
        Member::Unnamed { index, .. } => {
            std::iter::once(TokenTree::Literal(index.clone())).collect()
        }
    }
}

fn label_tokens(label: &Label) -> TokenStream {
    let name = lifetime_tokens(&label.name);
    let colon = punct_tokens(':', label.colon);
    quote! { #name #colon }
}

fn cond_tokens(cond: &Cond) -> TokenStream {
    match cond {
        Cond::Expr(expr) => expr_tokens(expr),
        Cond::Let { pat, expr, .. } => {
            let pat = pat.clone();
            let expr = expr_tokens(expr);
            quote! { let #pat = #expr }
        }
    }
}

fn stmt_tokens(stmt: &Stmt) -> TokenStream {
    let body = match &stmt.kind {
        StmtKind::Expr(expr) => expr_tokens(expr),
        StmtKind::Let { pat, expr } => {
            let pat = pat.clone();
            match expr {
                Some(expr) => {
                    let expr = expr_tokens(expr);
                    quote! { let #pat = #expr }
                }
                None => quote! { let #pat },
            }
        }
        StmtKind::Item(tokens) => tokens.clone(),
    };
    if stmt.semi {
        quote! { #body ; }
    } else {
        body
    }
}

fn block_tokens(block: &Block) -> TokenStream {
    let stmts = block.stmts.iter().map(stmt_tokens);
    quote! { { #(#stmts)* } }
}

fn struct_field_tokens(field: &StructField) -> TokenStream {
    let member = member_tokens(&field.member);
    let expr = expr_tokens(&field.expr);
    if field.colon.is_some() {
        quote! { #member : #expr }
    } else {
        quote! { #member }
    }
}

fn match_arm_tokens(arm: &MatchArm) -> TokenStream {
    let pat = arm.pat.clone();
    let guard = arm.guard.as_ref().map(|expr| {
        let expr = expr_tokens(expr);
        quote! { if #expr }
    });
    let body = expr_tokens(&arm.body);
    quote! { #pat #guard => #body , }
}

fn literal_tokens(mut lit: Literal, span: Span) -> TokenStream {
    lit.set_span(span);
    std::iter::once(TokenTree::Literal(lit)).collect()
}

/// Render a frozen `Expr` back into tokens.  This must cover every variant
/// the parser can produce: a dropped expression leaves holes in generated
/// code (e.g. `#[deser(default = other_default())]` becomes `unwrap_or_else(|| )`).
pub fn expr_tokens(expr: &Expr) -> TokenStream {
    match expr {
        Expr::Lit(Lit::Str(s)) => literal_tokens(Literal::string(s), Span::call_site()),
        Expr::Lit(Lit::ByteStr { bytes, span }) => {
            literal_tokens(Literal::byte_string(bytes), *span)
        }
        Expr::Lit(Lit::Byte { value, span }) => {
            literal_tokens(Literal::byte_character(*value), *span)
        }
        Expr::Lit(Lit::CStr { bytes, span }) => {
            let mut with_nul = bytes.clone();
            with_nul.push(0);
            match CStr::from_bytes_with_nul(&with_nul) {
                Ok(cstr) => literal_tokens(Literal::c_string(cstr), *span),
                // Interior NULs cannot appear in a valid C-string literal.
                Err(_) => TokenStream::new(),
            }
        }
        Expr::Lit(Lit::Int(s) | Lit::Float(s) | Lit::Char(s)) => {
            s.parse::<TokenStream>().unwrap_or_else(|_| quote! { #s })
        }
        Expr::Lit(Lit::Other(tokens)) => tokens.clone(),
        Expr::Lit(Lit::Bool(b)) => quote! { #b },
        Expr::Path(path) => path_tokens_with(path, true),
        Expr::Macro { path, bang, args } => {
            let bang_span = *bang;
            let path = path_tokens(path);
            let bang = punct_tokens('!', bang_span);
            let mut group = Group::new(Delimiter::Parenthesis, args.clone());
            group.set_span(bang_span);
            quote! { #path #bang #group }
        }
        Expr::Unary { op, span, expr } => {
            let op = punct_tokens(*op, *span);
            let inner = expr_tokens(expr);
            quote! { #op #inner }
        }
        Expr::Binary {
            op, left, right, ..
        }
        | Expr::Assign {
            op, left, right, ..
        } => {
            let op = op_tokens(op.as_str());
            let left = expr_tokens(left);
            let right = expr_tokens(right);
            quote! { #left #op #right }
        }
        Expr::Cast { expr, ty, .. } => {
            let expr = expr_tokens(expr);
            let ty = ty.clone();
            quote! { #expr as #ty }
        }
        Expr::Range { start, op, end, .. } => {
            let start = start.as_ref().map(|e| expr_tokens(e));
            let op = op_tokens(match op {
                RangeOp::HalfOpen => "..",
                RangeOp::Inclusive => "..=",
            });
            let end = end.as_ref().map(|e| expr_tokens(e));
            quote! { #start #op #end }
        }
        Expr::Call { func, args, .. } => {
            let func = expr_tokens(func);
            let args = args.iter().map(expr_tokens);
            quote! { #func ( #(#args),* ) }
        }
        Expr::MethodCall {
            recv, method, args, ..
        } => {
            let recv = expr_tokens(recv);
            let args = args.iter().map(expr_tokens);
            quote! { #recv . #method ( #(#args),* ) }
        }
        Expr::Field { base, member, .. } => {
            let base = expr_tokens(base);
            let member = member_tokens(member);
            quote! { #base . #member }
        }
        Expr::Index { base, index, .. } => {
            let base = expr_tokens(base);
            let index = expr_tokens(index);
            quote! { #base [ #index ] }
        }
        Expr::Try { expr, .. } => {
            let expr = expr_tokens(expr);
            quote! { #expr ? }
        }
        Expr::Await { expr, .. } => {
            let expr = expr_tokens(expr);
            quote! { #expr . await }
        }
        Expr::Borrow { mutable, expr, .. } => {
            let expr = expr_tokens(expr);
            if *mutable {
                quote! { & mut #expr }
            } else {
                quote! { & #expr }
            }
        }
        Expr::QPath { qself, path, .. } => {
            let qself = qself.clone();
            let path = path_tokens_with(path, true);
            quote! { < #qself > :: #path }
        }
        Expr::Infer { .. } => quote! { _ },
        Expr::Paren { expr, .. } => {
            let expr = expr_tokens(expr);
            quote! { ( #expr ) }
        }
        Expr::Tuple { elems, .. } => {
            let elems = elems.iter().map(expr_tokens);
            quote! { ( #(#elems,)* ) }
        }
        Expr::Array { elems, .. } => {
            let elems = elems.iter().map(expr_tokens);
            quote! { [ #(#elems),* ] }
        }
        Expr::Repeat { elem, len, .. } => {
            let elem = expr_tokens(elem);
            let len = expr_tokens(len);
            quote! { [ #elem ; #len ] }
        }
        Expr::Struct {
            path,
            fields,
            dot2,
            rest,
            ..
        } => {
            let path = path_tokens_with(path, true);
            let fields = fields.iter().map(struct_field_tokens);
            let dot2 = dot2.map(|span| quote_spanned! { span=> .. });
            let rest = rest.as_deref().map(expr_tokens);
            quote! { #path { #(#fields,)* #dot2 #rest } }
        }
        Expr::Block(block) => block_tokens(block),
        Expr::Closure {
            async_span,
            move_span,
            params,
            output,
            body,
            ..
        } => {
            let async_kw = async_span.map(|span| {
                let mut kw = Ident::new("async", span);
                kw.set_span(span);
                TokenTree::Ident(kw)
            });
            let move_kw = move_span.map(|span| {
                let mut kw = Ident::new("move", span);
                kw.set_span(span);
                TokenTree::Ident(kw)
            });
            let params = params.iter().cloned();
            let output = output.as_deref().map(return_type_tokens);
            let body = expr_tokens(body);
            quote! { #async_kw #move_kw | #(#params),* | #output #body }
        }
        Expr::If {
            cond, then, else_, ..
        } => {
            let cond = cond_tokens(cond);
            let then = block_tokens(then);
            let else_ = else_.as_ref().map(|expr| {
                let expr = expr_tokens(expr);
                quote! { else #expr }
            });
            quote! { if #cond #then #else_ }
        }
        Expr::Match { expr, arms, .. } => {
            let expr = expr_tokens(expr);
            let arms = arms.iter().map(match_arm_tokens);
            quote! { match #expr { #(#arms)* } }
        }
        Expr::Loop { label, body, .. } => {
            let label = label.as_ref().map(label_tokens);
            let body = block_tokens(body);
            quote! { #label loop #body }
        }
        Expr::While {
            label, cond, body, ..
        } => {
            let label = label.as_ref().map(label_tokens);
            let cond = cond_tokens(cond);
            let body = block_tokens(body);
            quote! { #label while #cond #body }
        }
        Expr::For {
            label,
            pat,
            expr,
            body,
            ..
        } => {
            let label = label.as_ref().map(label_tokens);
            let pat = pat.clone();
            let expr = expr_tokens(expr);
            let body = block_tokens(body);
            quote! { #label for #pat in #expr #body }
        }
        Expr::Return { expr, .. } => {
            let expr = expr.as_ref().map(|e| expr_tokens(e));
            quote! { return #expr }
        }
        Expr::Break { label, expr, .. } => {
            let label = label.as_ref().map(lifetime_tokens);
            let expr = expr.as_ref().map(|e| expr_tokens(e));
            quote! { break #label #expr }
        }
        Expr::Continue { label, .. } => {
            let label = label.as_ref().map(lifetime_tokens);
            quote! { continue #label }
        }
        Expr::Labeled { label, expr } => {
            let label = label_tokens(label);
            let expr = expr_tokens(expr);
            quote! { #label #expr }
        }
        Expr::Async {
            move_span, expr, ..
        } => {
            let move_kw = move_span.map(|span| quote_spanned! { span=> move });
            let expr = expr_tokens(expr);
            quote! { async #move_kw #expr }
        }
        Expr::TryBlock { expr, .. } => {
            let expr = expr_tokens(expr);
            quote! { try #expr }
        }
        Expr::Unsafe { expr, .. } => {
            let expr = expr_tokens(expr);
            quote! { unsafe #expr }
        }
        Expr::Yield { span, expr } => {
            let span = *span;
            match expr {
                Some(expr) => {
                    let expr = expr_tokens(expr);
                    quote_spanned! { span=> yield #expr }
                }
                None => quote_spanned! { span=> yield },
            }
        }
        Expr::Box { span, expr } => {
            let span = *span;
            let expr = expr_tokens(expr);
            quote_spanned! { span=> box #expr }
        }
        Expr::ConstBlock { span, block } => {
            let span = *span;
            let block = block_tokens(block);
            quote_spanned! { span=> const #block }
        }
        Expr::Opaque(tokens) => tokens.clone(),
    }
}

impl ToTokens for Expr {
    fn to_tokens(&self, tokens: &mut TokenStream) {
        tokens.extend(expr_tokens(self));
    }
}

#[allow(dead_code)] // kept for callers that render a predicate without generics context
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
            if let GenericParam::Lifetime(l) = param {
                out.insert(l.to_string());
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
fn without_trailing_semi(tokens: TokenStream) -> TokenStream {
    let mut trees: Vec<TokenTree> = tokens.into_iter().collect();
    if matches!(trees.last(), Some(TokenTree::Punct(p)) if p.as_char() == ';') {
        trees.pop();
    }
    trees.into_iter().collect()
}

#[cfg(feature = "generics")]
pub fn where_predicate_tokens_with(
    pred: &WherePredicate,
    lifetimes: &HashSet<String>,
) -> TokenStream {
    let bounded = bound_tokens(&pred.bounded, lifetimes);
    let bounds = pred.bounds.iter().map(|b| bound_tokens(b, lifetimes));
    without_trailing_semi(quote! { #bounded : #(#bounds)+* })
}

/// Build the generics of an impl for the given direction.
///
/// For `Deserialize` the `'de` lifetime is prepended and all lifetimes of the
/// type are bounded by it.  The inferred `Serialize` / `Deserialize<'de>`
/// bounds for type parameters are replaced by explicit `bound(...)`,
/// `serialize_bound(...)` or `deserialize_bound(...)` predicates when given.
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
            GenericParam::Lifetime(l) => {
                let lifetime = lifetime_tokens(l);
                decl_params.push(lifetime.clone());
                ty_args.push(lifetime);
            }
            GenericParam::Type { ident, bounds } => {
                let bounds: Vec<TokenStream> =
                    bounds.iter().map(|b| bound_tokens(b, &lifetimes)).collect();
                if bounds.is_empty() {
                    decl_params.push(quote! { #ident });
                } else {
                    decl_params.push(quote! { #ident : #(#bounds)+* });
                }
                ty_args.push(quote! { #ident });
            }
            GenericParam::Const { ident, ty } => {
                let ty = type_tokens(ty);
                decl_params.push(quote! { const #ident : #ty });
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

/// Apply a rename style to a field name (snake case in Rust source).
/// Raw identifiers (`r#type`) are named without their prefix, like serde.
pub fn unraw(name: &str) -> &str {
    name.strip_prefix("r#").unwrap_or(name)
}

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

        let expr = crate::expr::parse_expr("vec![1, 2]".parse().unwrap()).unwrap();
        assert_eq!(quote! { #expr }.to_string(), expr_tokens(&expr).to_string());

        let g = parse_generics("<T> where T: 'static + Clone".parse().unwrap()).unwrap();
        let pred = &g.where_clause.unwrap().predicates[0];
        assert_eq!(
            quote! { #pred }.to_string(),
            where_predicate_tokens(pred).to_string()
        );
    }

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
