//! WP9 — `quote!`-based emission.
//!
//! This module owns the pieces shared by `ser.rs`, `de.rs` and `enums.rs`:
//! reading `#[deser(...)]` attributes off the frozen AST, rendering the
//! subset's types/expressions/generics back into tokens, computing names and
//! adapters, and wrapping the generated impls in the hidden const block that
//! imports the crate as `__deser`.
//!
//! Nothing here depends on syn: the emitted code refers to the runtime
//! helpers in `__deser::__derive`, exactly like deser-derive does.

use crate::attrs::Attribute;
use crate::derive::{Data, DeriveInput, Field, Fields, Variant};
use crate::deser_attrs::{DeserAttrs, Level, Name, TypeDefault, VariantName};
use crate::expr::{
    Block, Cond, Expr, Label, Lit, MatchArm, Member, RangeOp, Stmt, StmtKind, StructField,
};
use crate::generics::{GenericParam, Generics, WherePredicate};
use crate::ty::{PathType, Type};
use crate::*;
use proc_macro2::{Punct, Spacing};
use quote::{quote, quote_spanned};
use std::collections::HashSet;

/// Result type for code generation.  Errors carry the span of the offending
/// input token so a proc macro can turn them into a compile error.
pub type CodegenResult<T> = Result<T, SpanError>;

/// Which trait is being derived.  Attributes are direction-sensitive.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Direction {
    Serialize,
    Deserialize,
}

impl Direction {
    pub fn name(self) -> &'static str {
        match self {
            Direction::Serialize => "serialized",
            Direction::Deserialize => "deserialized",
        }
    }
}

fn fail<T>(span: Span, expected: &'static str) -> CodegenResult<T> {
    Err(SpanError::new(span, expected))
}

/// Expand `Serialize` for a parsed derive input.
pub fn expand_serialize(input: &DeriveInput) -> CodegenResult<TokenStream> {
    let mut attrs = container_attrs(&input.attrs, input.span)?;
    finalize_container(input, &mut attrs)?;
    reject_rejected(&attrs, input.span)?;
    let output = crate::ser::derive_serialize(input, &mut attrs)?;
    Ok(wrap(&attrs, output))
}

/// Expand `Deserialize` for a parsed derive input.
pub fn expand_deserialize(input: &DeriveInput) -> CodegenResult<TokenStream> {
    let mut attrs = container_attrs(&input.attrs, input.span)?;
    finalize_container(input, &mut attrs)?;
    reject_rejected(&attrs, input.span)?;
    let output = crate::de::derive_deserialize(input, &mut attrs)?;
    Ok(wrap(&attrs, output))
}

/// Expand both traits, for a proc macro that derives them together.
pub fn expand_both(input: &DeriveInput) -> CodegenResult<TokenStream> {
    let ser = expand_serialize(input)?;
    let de = expand_deserialize(input)?;
    Ok(quote! { #ser #de })
}

/// `#[deser(...)]` attributes are collected into one meta list so that the
/// frozen parser's duplicate checks work across several attributes.
pub(crate) fn attrs_at(attrs: &[Attribute], level: Level, span: Span) -> CodegenResult<DeserAttrs> {
    let mut inner = TokenStream::new();
    for (index, attr) in attrs.iter().filter(|a| is_deser_path(&a.path)).enumerate() {
        if index > 0 {
            let mut comma = Punct::new(',', Spacing::Alone);
            comma.set_span(attr.span);
            inner.extend(std::iter::once(TokenTree::Punct(comma)));
        }
        inner.extend(meta_tokens(&attr.meta));
    }
    let parsed = DeserAttrs::parse(inner, level).map_err(|mode| match mode.into_inner() {
        Ok(err) => err,
        Err(_) => SpanError::new(span, "incomplete deser attribute"),
    })?;
    let _ = span;
    Ok(parsed)
}

/// Container attributes, parsed at container level.
pub(crate) fn container_attrs(attrs: &[Attribute], span: Span) -> CodegenResult<DeserAttrs> {
    attrs_at(attrs, Level::Container, span)
}

/// Resolve container adapters now that the type name is known (so `_` can
/// become `__deser::adapters::Derived` and cycles can be rejected).
pub(crate) fn finalize_container(input: &DeriveInput, attrs: &mut DeserAttrs) -> CodegenResult<()> {
    let mut diagnostics = crate::deser_attrs::Diagnostics::new();
    attrs.finalize_container(&input.ident, &mut diagnostics);
    if let Some(diagnostic) = diagnostics.items.first() {
        return fail(diagnostic.span, "invalid container adapter");
    }
    Ok(())
}

/// Field attributes: named fields and tuple fields have different levels.
pub(crate) fn field_attrs(field: &Field) -> CodegenResult<DeserAttrs> {
    let level = if field.ident.is_some() {
        Level::NamedField
    } else {
        Level::UnnamedField
    };
    attrs_at(&field.attrs, level, field.span)
}

pub(crate) fn variant_attrs(variant: &Variant) -> CodegenResult<DeserAttrs> {
    attrs_at(&variant.attrs, Level::Variant, variant.span)
}

fn is_deser_path(path: &str) -> bool {
    path == "deser" || path.ends_with("::deser")
}

/// Rebuild the inner tokens of `#[deser(...)]` from the attribute AST.  A
/// nested `key(...)` group is kept as a group (the grammar stores it in
/// `MetaItem::value`); a `key = value` item gets its `=` back.
fn meta_tokens(items: &[crate::attrs::MetaItem]) -> TokenStream {
    let mut out = TokenStream::new();
    for (index, item) in items.iter().enumerate() {
        if index > 0 {
            let mut comma = TokenTree::Punct(Punct::new(',', Spacing::Alone));
            comma.set_span(item.name.span());
            out.extend(std::iter::once(comma));
        }
        let name = &item.name;
        match item.value.as_ref() {
            None => out.extend(quote! { #name }),
            Some(value)
                if value
                    .clone()
                    .into_iter()
                    .next()
                    .is_some_and(|tt| matches!(tt, TokenTree::Group(g) if g.delimiter() == Delimiter::Parenthesis)) =>
            {
                out.extend(quote! { #name #value })
            }
            Some(value) => out.extend(quote! { #name = #value }),
        }
    }
    out
}

/// Attributes deser rejects with a hint are rejected by the derive too.
fn reject_rejected(attrs: &DeserAttrs, span: Span) -> CodegenResult<()> {
    if let Some((name, _)) = attrs.rejected.first() {
        let _ = name;
        return fail(span, "unsupported deser attribute");
    }
    Ok(())
}

/// Wrap the impls in a hidden const block and make the crate available as
/// `__deser`.  A `#[deser(crate = path)]` alias is spanned at the path.
fn wrap(attrs: &DeserAttrs, output: TokenStream) -> TokenStream {
    let import = match attrs.crate_path_tokens() {
        Some(tokens) => {
            quote_spanned! { tokens.span()=> use #tokens as __deser; }
        }
        None => quote! {
            #[allow(unused_extern_crates, clippy::useless_attribute)]
            extern crate deser as __deser;
        },
    };
    quote! {
        #[doc(hidden)]
        const _: () = {
            #import
            #output
        };
    }
}

// ---------------------------------------------------------------------------
// Tokens for the frozen AST
// ---------------------------------------------------------------------------

/// Render a lifetime identifier (which the grammar stores without the `'`).
///
/// The apostrophe must be `Joint`: rustc only recognizes a lifetime when the
/// `'` is joint with the following identifier.  An `Alone` apostrophe is a
/// separate token and makes generated generics unparsable (this is what
/// produces "expected `,`, `>`, or lifetime, found `'`" for borrowed types).
pub(crate) fn lifetime_tokens(l: &Ident) -> TokenStream {
    let mut apostrophe = Punct::new('\'', Spacing::Joint);
    apostrophe.set_span(l.span());
    let mut ident = l.clone();
    ident.set_span(l.span());
    [TokenTree::Punct(apostrophe), TokenTree::Ident(ident)]
        .into_iter()
        .collect()
}

/// A punctuation token with an explicit span.
pub(crate) fn punct_tokens(c: char, span: Span) -> TokenStream {
    let mut p = Punct::new(c, Spacing::Alone);
    p.set_span(span);
    std::iter::once(TokenTree::Punct(p)).collect()
}

/// A `::` token pair with joint spacing (so it stringifies as `::`).
pub(crate) fn colon_pair_tokens(span: Span) -> TokenStream {
    let mut first = Punct::new(':', Spacing::Joint);
    first.set_span(span);
    let mut second = Punct::new(':', Spacing::Alone);
    second.set_span(span);
    [TokenTree::Punct(first), TokenTree::Punct(second)]
        .into_iter()
        .collect()
}

/// Render a path in type or expression position.
pub(crate) fn path_tokens(path: &PathType) -> TokenStream {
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
            let args = segment.args.iter().map(type_tokens);
            out.extend(quote! { < #(#args),* > });
        }
    }
    out
}

/// Span of a path (its first identifier).
pub(crate) trait TokenSpan {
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

/// Render a frozen `Type` back into tokens (preserving its tokens verbatim).
#[allow(unreachable_patterns)]
pub(crate) fn type_tokens(ty: &Type) -> TokenStream {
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
        Type::BareFn { inputs, output } => {
            let inputs = inputs.iter().map(type_tokens);
            match output {
                Some(out) => {
                    let out = type_tokens(out);
                    quote! { fn( #(#inputs),* ) -> #out }
                }
                None => quote! { fn( #(#inputs),* ) },
            }
        }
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
        // Stay compatible with variants added by other work packages.
        _ => TokenStream::new(),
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
    let name = &label.name;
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

/// Render a frozen `Expr` back into tokens.  This must cover every variant
/// the parser can produce: a dropped expression leaves holes in generated
/// code (e.g. `#[deser(default = other_default())]` becomes `unwrap_or_else(|| )`).
#[allow(unreachable_patterns)]
pub(crate) fn expr_tokens(expr: &Expr) -> TokenStream {
    match expr {
        Expr::Lit(Lit::Str(s)) => {
            let mut lit = Literal::string(s);
            lit.set_span(Span::call_site());
            std::iter::once(TokenTree::Literal(lit)).collect()
        }
        Expr::Lit(Lit::Int(s) | Lit::Float(s) | Lit::Char(s)) => {
            s.parse::<TokenStream>().unwrap_or_else(|_| quote! { #s })
        }
        Expr::Lit(Lit::Other(tokens)) => tokens.clone(),
        Expr::Lit(Lit::Bool(b)) => quote! { #b },
        Expr::Path(path) => path_tokens(path),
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
            let path = path_tokens(path);
            quote! { < #qself as #path > }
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
            path, fields, rest, ..
        } => {
            let path = path_tokens(path);
            let fields = fields.iter().map(struct_field_tokens);
            let rest = rest.as_ref().map(|expr| {
                let expr = expr_tokens(expr);
                quote! { .. #expr }
            });
            quote! { #path { #(#fields,)* #rest } }
        }
        Expr::Block(block) => block_tokens(block),
        Expr::Closure {
            async_span,
            move_span,
            params,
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
            let body = expr_tokens(body);
            quote! { #async_kw #move_kw | #(#params),* | #body }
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
            let label = label.clone();
            let expr = expr.as_ref().map(|e| expr_tokens(e));
            quote! { break #label #expr }
        }
        Expr::Continue { label, .. } => {
            let label = label.clone();
            quote! { continue #label }
        }
        Expr::Labeled { label, expr } => {
            let label = label_tokens(label);
            let expr = expr_tokens(expr);
            quote! { #label #expr }
        }
        Expr::Async { expr, .. } => {
            let expr = expr_tokens(expr);
            quote! { async #expr }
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
        // Stay compatible with grammar extensions added by other work packages.
        _ => TokenStream::new(),
    }
}

/// Render a `Name` as a `&'static str` expression.
pub(crate) fn name_tokens(name: &Name) -> TokenStream {
    match name {
        Name::Lit(s) => {
            let mut lit = Literal::string(s);
            lit.set_span(Span::call_site());
            std::iter::once(TokenTree::Literal(lit)).collect()
        }
        Name::Expr(expr) => expr_tokens(expr),
    }
}

/// The name of a value for diagnostics (a literal or the original expression).
#[allow(dead_code)]
pub(crate) fn name_display(name: &Name) -> SharedStr {
    match name {
        Name::Lit(s) => s.clone(),
        Name::Expr(expr) => SharedStr::Owned(expr_tokens(expr).to_string()),
    }
}

#[allow(dead_code)] // kept for callers that render a predicate without generics context
pub(crate) fn where_predicate_tokens(pred: &WherePredicate) -> TokenStream {
    where_predicate_tokens_with(pred, &lifetime_names(None))
}

/// The names that the frozen AST stores as bare single-segment paths but that
/// are really lifetimes (`'a`, `'static`, `'de`).
pub(crate) fn lifetime_names(g: Option<&Generics>) -> HashSet<String> {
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

/// Render a bound, restoring the apostrophe of a lifetime encoded as a bare
/// path by the frozen grammar.
pub(crate) fn bound_tokens(ty: &Type, lifetimes: &HashSet<String>) -> TokenStream {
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

pub(crate) fn where_predicate_tokens_with(
    pred: &WherePredicate,
    lifetimes: &HashSet<String>,
) -> TokenStream {
    let bounded = bound_tokens(&pred.bounded, lifetimes);
    let bounds = pred.bounds.iter().map(|b| bound_tokens(b, lifetimes));
    without_trailing_semi(quote! { #bounded : #(#bounds)+* })
}

/// Generic tokens for an impl: declaration, type arguments and where clause.
#[derive(Debug, Clone)]
pub(crate) struct GenericTokens {
    /// `<'a, T: Clone>` (or the empty stream).
    pub decl: TokenStream,
    /// `<'a, T, N>` for use after the type name.
    pub ty_args: TokenStream,
    /// The predicates of the where clause, without the `where` keyword.
    pub where_preds: Vec<TokenStream>,
    /// Original param declarations (for helper generics).
    pub decl_original: Vec<TokenStream>,
    /// Original generic params.
    pub params: Vec<GenericParam>,
    /// Type arguments of a helper with `'__a` (and `'de`) prepended.
    pub helper_ty_args: TokenStream,
}

impl GenericTokens {
    /// `where ...` or nothing.
    pub fn where_clause(&self) -> TokenStream {
        if self.where_preds.is_empty() {
            TokenStream::new()
        } else {
            let preds = &self.where_preds;
            quote! { where #(#preds),* }
        }
    }

    /// The impl generics including a trailing `where` clause.
    #[allow(dead_code)]
    pub fn where_tokens(&self) -> TokenStream {
        self.where_clause()
    }

    /// Generics of a helper struct: adds `'__a` and bounds every parameter by
    /// it, like deser-derive's `with_lifetime_bound`.
    pub fn helper(&self) -> GenericTokens {
        let mut decl_params = vec![quote! { '__a }];
        for param in self.decl_original.iter() {
            decl_params.push(param.clone());
        }
        let mut predicates = self.where_preds.clone();
        for param in &self.params {
            match param {
                GenericParam::Lifetime(l) => {
                    let l = lifetime_tokens(l);
                    predicates.push(quote! { #l : '__a })
                }
                GenericParam::Type { ident, .. } => predicates.push(quote! { #ident : '__a }),
                GenericParam::Const { .. } => {}
            }
        }
        GenericTokens {
            decl: if decl_params.is_empty() {
                TokenStream::new()
            } else {
                quote! { < #(#decl_params),* > }
            },
            ty_args: self.helper_ty_args.clone(),
            where_preds: predicates,
            decl_original: decl_params,
            params: self.params.clone(),
            helper_ty_args: self.helper_ty_args.clone(),
        }
    }

    #[allow(dead_code)]
    pub fn helper_ty_args(&self) -> &TokenStream {
        &self.ty_args
    }
}

/// Build the generics of an impl for the given direction.
///
/// For `Deserialize` the `'de` lifetime is prepended and all lifetimes of the
/// type are bounded by it.  The inferred `Serialize` / `Deserialize<'de>`
/// bounds for type parameters are replaced by explicit `bound(...)`,
/// `serialize_bound(...)` or `deserialize_bound(...)` predicates when given.
/// Render a `where` clause, or nothing when there are no predicates.
pub(crate) fn where_clause_tokens(preds: &[TokenStream]) -> TokenStream {
    if preds.is_empty() {
        TokenStream::new()
    } else {
        quote! { where #(#preds),* }
    }
}

/// Whether an explicit bound attribute was written, even `bound()` with no
/// predicates (which means "use only the bounds already on the type").
fn has_bound_attr(attrs: &DeserAttrs, name: &str) -> bool {
    attrs.seen.iter().any(|(seen, _)| seen == name)
}

pub(crate) fn generics_tokens(
    g: &Generics,
    direction: Direction,
    attrs: &DeserAttrs,
) -> GenericTokens {
    let mut decl_params: Vec<TokenStream> = Vec::new();
    let mut ty_params: Vec<TokenStream> = Vec::new();
    let mut params = Vec::new();
    let lifetimes = lifetime_names(Some(g));

    if direction == Direction::Deserialize {
        // `'de` outlives all lifetimes of the type so borrowed data can be
        // deserialized into them.
        let mut bounds: Vec<TokenStream> = Vec::new();
        for param in &g.params {
            if let GenericParam::Lifetime(l) = param {
                if l != "de" {
                    bounds.push(lifetime_tokens(l));
                }
            }
        }
        if bounds.is_empty() {
            decl_params.push(quote! { 'de });
        } else {
            decl_params.push(quote! { 'de : #(#bounds)+* });
        }
    }

    for param in &g.params {
        params.push(param.clone());
        match param {
            GenericParam::Lifetime(l) => {
                let lifetime = lifetime_tokens(l);
                decl_params.push(lifetime.clone());
                ty_params.push(lifetime);
            }
            GenericParam::Type { ident, bounds } => {
                let bounds = bounds.iter().map(|b| bound_tokens(b, &lifetimes));
                if bounds.len() == 0 {
                    decl_params.push(quote! { #ident });
                } else {
                    decl_params.push(quote! { #ident : #(#bounds)+* });
                }
                ty_params.push(quote! { #ident });
            }
            GenericParam::Const { ident, ty } => {
                let ty = type_tokens(ty);
                decl_params.push(quote! { const #ident : #ty });
                ty_params.push(quote! { #ident });
            }
        }
    }

    let mut where_preds: Vec<TokenStream> = g
        .where_clause
        .as_ref()
        .map(|wc| {
            wc.predicates
                .iter()
                .map(|p| where_predicate_tokens_with(p, &lifetimes))
                .collect()
        })
        .unwrap_or_default();

    let custom = match direction {
        Direction::Serialize if has_bound_attr(attrs, "serialize_bound") => {
            Some(&attrs.serialize_bound)
        }
        Direction::Deserialize if has_bound_attr(attrs, "deserialize_bound") => {
            Some(&attrs.deserialize_bound)
        }
        _ if has_bound_attr(attrs, "bound") => Some(&attrs.bound),
        _ => None,
    };
    match custom {
        Some(custom) => where_preds.extend(
            custom
                .iter()
                .map(|p| where_predicate_tokens_with(p, &lifetimes)),
        ),
        // A forwarding container adapter uses the adapter's bounds; adding
        // `T: Serialize` here would force fields' type parameters to implement
        // the trait even though they are never serialized directly.
        None if attrs
            .adapter_for(crate::deser_attrs::Direction::from(direction))
            .is_some()
            && !attrs.uses_derived(crate::deser_attrs::Direction::from(direction)) => {}
        None => {
            for param in &g.params {
                if let GenericParam::Type { ident, .. } = param {
                    match direction {
                        Direction::Serialize => {
                            where_preds.push(quote! { #ident : __deser::Serialize });
                        }
                        Direction::Deserialize => {
                            where_preds.push(quote! { #ident : __deser::Deserialize<'de> });
                        }
                    }
                }
            }
        }
    }

    // The helper declaration is `<'__a, ['de,] original params>`; mirror that
    // order in its type arguments so references such as
    // `__Fields<'__a, 'de, 'a, T>` are well formed.
    let helper_ty_args = {
        let mut helper_args = vec![quote! { '__a }];
        if direction == Direction::Deserialize {
            helper_args.push(quote! { 'de });
        }
        helper_args.extend(ty_params.iter().cloned());
        quote! { < #(#helper_args),* > }
    };

    GenericTokens {
        decl: if decl_params.is_empty() {
            TokenStream::new()
        } else {
            quote! { < #(#decl_params),* > }
        },
        ty_args: if ty_params.is_empty() {
            TokenStream::new()
        } else {
            quote! { < #(#ty_params),* > }
        },
        where_preds,
        decl_original: decl_params,
        params,
        helper_ty_args,
    }
}

/// Collect the identifiers mentioned by a token stream.
fn idents_in_tokens(tokens: &TokenStream, out: &mut HashSet<String>) {
    for tree in tokens.clone() {
        match tree {
            TokenTree::Ident(ident) => {
                out.insert(ident.to_string());
            }
            TokenTree::Group(group) => idents_in_tokens(&group.stream(), out),
            _ => {}
        }
    }
}

/// All fields of an input, paired with their variant's attributes (empty for
/// struct fields).  Variant-level `bound`/`as` attributes affect the bounds of
/// the fields they contain, just like field-level ones.
fn input_fields(input: &DeriveInput) -> Vec<(&Field, DeserAttrs)> {
    match &input.data {
        Data::Struct(fields) | Data::Union(fields) => fields
            .iter()
            .map(|field| (field, DeserAttrs::default()))
            .collect(),
        Data::Enum(variants) => variants
            .iter()
            .flat_map(|variant| {
                let variant_attrs = variant_attrs(variant).unwrap_or_default();
                variant
                    .fields
                    .iter()
                    .map(move |field| (field, variant_attrs.clone()))
            })
            .collect(),
    }
}

/// Generics with bounds inferred from the fields, as deser-derive's
/// `where_clause_for_fields` does.  Type parameters that occur only in fields
/// with adapters, custom bounds or `skip` get `Sync` (or `Send` for
/// `Deserialize`) instead of the serialization trait; plain fields keep the
/// trait bound.  Field-level `bound(...)` predicates and adapter predicates
/// are added as well.
/// Why a field participates in bound inference.  Plain fields keep the trait
/// bound; all other roles need a marker (`Sync`/`Send`) or an explicit bound.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum FieldRole {
    Plain,
    Adapted,
    Skipped,
    Custom,
}

fn field_role(
    field_attrs: &DeserAttrs,
    variant_attrs: &DeserAttrs,
    direction: Direction,
) -> FieldRole {
    let attr_direction = crate::deser_attrs::Direction::from(direction);
    if is_skipped(field_attrs, direction) || is_skipped(variant_attrs, direction) {
        FieldRole::Skipped
    } else if field_attrs
        .bounds_for(attr_direction)
        .is_some_and(|b| !b.is_empty())
        || variant_attrs
            .bounds_for(attr_direction)
            .is_some_and(|b| !b.is_empty())
    {
        FieldRole::Custom
    } else if field_adapter(field_attrs, direction).is_some()
        || field_adapter(variant_attrs, direction).is_some()
    {
        FieldRole::Adapted
    } else {
        FieldRole::Plain
    }
}

pub(crate) fn generics_tokens_for(
    input: &DeriveInput,
    direction: Direction,
    attrs: &DeserAttrs,
) -> GenericTokens {
    let mut tokens = generics_tokens(&input.generics, direction, attrs);
    if attrs
        .adapter_for(crate::deser_attrs::Direction::from(direction))
        .is_some()
        && !attrs.uses_derived(crate::deser_attrs::Direction::from(direction))
    {
        return tokens;
    }
    let container_custom = match direction {
        Direction::Serialize if has_bound_attr(attrs, "serialize_bound") => {
            Some(&attrs.serialize_bound)
        }
        Direction::Deserialize if has_bound_attr(attrs, "deserialize_bound") => {
            Some(&attrs.deserialize_bound)
        }
        _ if has_bound_attr(attrs, "bound") => Some(&attrs.bound),
        _ => None,
    };
    let lifetimes = lifetime_names(Some(&input.generics));
    let mut plain = HashSet::new();
    let mut adapted = HashSet::new();
    let mut field_preds = Vec::new();
    let mut has_special = false;

    // A variant-level adapter applies to all of the variant's fields together:
    // its parameter is the tuple of their types, not each field's type alone.
    let mut variant_adapter_preds: Vec<TokenStream> = Vec::new();
    if let Data::Enum(variants) = &input.data {
        for variant in variants {
            let vattrs = variant_attrs(variant).unwrap_or_default();
            let Some(adapter) = field_adapter(&vattrs, direction) else {
                continue;
            };
            let tys: Vec<TokenStream> = variant
                .fields
                .iter()
                .filter(|field| {
                    let attrs = field_attrs(field).unwrap_or_default();
                    !is_skipped(&attrs, direction) && !attrs.tag_flag
                })
                .map(|field| type_tokens(&field.ty))
                .collect();
            if tys.is_empty() {
                continue;
            }
            let ty = if tys.len() == 1 {
                tys[0].clone()
            } else {
                quote! { (#(#tys,)*) }
            };
            let a = type_tokens(&adapter);
            if mentions_type_param(&input.generics, &quote! { #a #ty }) {
                variant_adapter_preds.push(match direction {
                    // Serialization passes references to the fields, so the
                    // adapter's parameter is a tuple of references and the
                    // predicate is higher-ranked over that borrow.
                    Direction::Serialize if tys.len() > 1 => {
                        let ref_tys: Vec<TokenStream> =
                            tys.iter().map(|ty| quote! { &'__x #ty }).collect();
                        quote! { for<'__x> #a : __deser::Serialize<(#(#ref_tys,)*)> }
                    }
                    Direction::Serialize => quote! { #a : __deser::Serialize<#ty> },
                    Direction::Deserialize => quote! { #a : __deser::Deserialize<'de, #ty> },
                });
            }
        }
    }

    for (field, variant_attrs) in input_fields(input) {
        let field_attrs = field_attrs(field).unwrap_or_default();
        let adapter = field_adapter(&field_attrs, direction)
            .or_else(|| field_adapter(&variant_attrs, direction));
        let custom = match direction {
            Direction::Serialize if !field_attrs.serialize_bound.is_empty() => {
                Some(&field_attrs.serialize_bound)
            }
            Direction::Deserialize if !field_attrs.deserialize_bound.is_empty() => {
                Some(&field_attrs.deserialize_bound)
            }
            _ if !field_attrs.bound.is_empty() => Some(&field_attrs.bound),
            Direction::Serialize if !variant_attrs.serialize_bound.is_empty() => {
                Some(&variant_attrs.serialize_bound)
            }
            Direction::Deserialize if !variant_attrs.deserialize_bound.is_empty() => {
                Some(&variant_attrs.deserialize_bound)
            }
            _ if !variant_attrs.bound.is_empty() => Some(&variant_attrs.bound),
            _ => None,
        };
        let role = field_role(&field_attrs, &variant_attrs, direction);
        let mut mentioned = HashSet::new();
        idents_in_tokens(&type_tokens(&field.ty), &mut mentioned);
        if let Some(adapter) = &adapter {
            idents_in_tokens(&type_tokens(adapter), &mut mentioned);
        }
        if role == FieldRole::Plain {
            plain.extend(mentioned);
        } else {
            has_special = true;
            adapted.extend(mentioned);
        }
        if let Some(custom) = custom {
            field_preds.extend(
                custom
                    .iter()
                    .map(|p| where_predicate_tokens_with(p, &lifetimes)),
            );
        }
        let from_variant = field_adapter(&field_attrs, direction).is_none()
            && field_adapter(&variant_attrs, direction).is_some();
        if role == FieldRole::Adapted && !from_variant {
            let Some(adapter) = adapter else {
                continue;
            };
            let a = type_tokens(&adapter);
            let ty = type_tokens(&field.ty);
            if mentions_type_param(&input.generics, &quote! { #a #ty }) {
                field_preds.push(match direction {
                    Direction::Serialize => quote! { #a : __deser::Serialize<#ty> },
                    Direction::Deserialize => quote! { #a : __deser::Deserialize<'de, #ty> },
                });
            }
        }
    }

    field_preds.extend(variant_adapter_preds);

    // With an explicit container bound or no special fields, the simple
    // per-parameter bounds already computed by `generics_tokens` are right.
    if container_custom.is_some() || !has_special {
        tokens.where_preds.extend(field_preds);
        return tokens;
    }

    let marker = match direction {
        Direction::Serialize => quote! { __deser::__derive::Sync },
        Direction::Deserialize => quote! { __deser::__derive::Send },
    };
    let trait_bound = match direction {
        Direction::Serialize => quote! { __deser::Serialize },
        Direction::Deserialize => quote! { __deser::Deserialize<'de> },
    };
    let mut preds = Vec::new();
    for param in &input.generics.params {
        if let GenericParam::Type { ident, .. } = param {
            let name = ident.to_string();
            let bound = if adapted.contains(&name) {
                marker.clone()
            } else {
                trait_bound.clone()
            };
            preds.push(quote! { #ident : #bound });
        }
    }
    // Replace the bounds inferred without field information: `generics_tokens`
    // appends one predicate per type parameter at the end of the list.
    let inferred = input
        .generics
        .params
        .iter()
        .filter(|p| matches!(p, GenericParam::Type { .. }))
        .count();
    let keep = tokens.where_preds.len().saturating_sub(inferred);
    tokens.where_preds.truncate(keep);
    tokens.where_preds.extend(preds);
    tokens.where_preds.extend(field_preds);
    tokens
}

/// Does a token stream mention one of the input's type parameters?
fn mentions_type_param(g: &Generics, tokens: &TokenStream) -> bool {
    let mut names = HashSet::new();
    idents_in_tokens(tokens, &mut names);
    g.params.iter().any(|param| match param {
        GenericParam::Type { ident, .. } => names.contains(&ident.to_string()),
        _ => false,
    })
}

// ---------------------------------------------------------------------------
// Names
// ---------------------------------------------------------------------------

/// Apply a rename style to a field name (snake case in Rust source).
/// Raw identifiers (`r#type`) are named without their prefix, like serde.
pub(crate) fn unraw(name: &str) -> &str {
    name.strip_prefix("r#").unwrap_or(name)
}

pub(crate) fn apply_field_style(style: Option<&str>, name: &str) -> String {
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
pub(crate) fn apply_variant_style(style: Option<&str>, name: &str) -> String {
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

/// Render a variant name.  Unlike fields, variants may be named by integers,
/// booleans or constant expressions (and by `repr` discriminants).
pub(crate) fn variant_name_tokens(name: &VariantName, span: Span) -> TokenStream {
    let token = match name {
        VariantName::Str(s) => {
            let mut lit = Literal::string(s);
            lit.set_span(span);
            TokenTree::Literal(lit)
        }
        VariantName::U64(value) => {
            let mut lit = Literal::u64_unsuffixed(*value);
            lit.set_span(span);
            TokenTree::Literal(lit)
        }
        VariantName::I64(value) => {
            let mut lit = Literal::i64_unsuffixed(*value);
            lit.set_span(span);
            TokenTree::Literal(lit)
        }
        VariantName::Bool(value) => {
            let mut ident = Ident::new(if *value { "true" } else { "false" }, span);
            ident.set_span(span);
            TokenTree::Ident(ident)
        }
        VariantName::Expr(tokens) => return tokens.clone(),
    };
    std::iter::once(token).collect()
}

/// The name of a named field in a direction, as a string expression.
pub(crate) fn field_name_for(
    ident: &Ident,
    field: &DeserAttrs,
    container: &DeserAttrs,
    variant: Option<&DeserAttrs>,
    direction: Direction,
) -> TokenStream {
    if let Some(rename) = field.rename_for(direction.into()) {
        return name_tokens(rename);
    }
    let style = variant
        .and_then(|v| v.rename_all_for(direction.into()))
        .or_else(|| container.rename_all_fields_for(direction.into()))
        .or_else(|| container.rename_all_for(direction.into()));
    let styled = style
        .map(|style| style.apply_to_field(unraw(&ident.to_string())))
        .unwrap_or_else(|| unraw(&ident.to_string()).to_string());
    let mut lit = Literal::string(&styled);
    lit.set_span(ident.span());
    std::iter::once(TokenTree::Literal(lit)).collect()
}

/// The name of a named field for deserialization.
pub(crate) fn field_name(
    ident: &Ident,
    field: &DeserAttrs,
    container: &DeserAttrs,
    variant: Option<&DeserAttrs>,
) -> TokenStream {
    field_name_for(ident, field, container, variant, Direction::Deserialize)
}

/// All names a field accepts in a direction: its name and aliases.
pub(crate) fn field_names_for(
    ident: &Ident,
    field: &DeserAttrs,
    container: &DeserAttrs,
    variant: Option<&DeserAttrs>,
    direction: Direction,
) -> Vec<TokenStream> {
    let mut names = vec![field_name_for(ident, field, container, variant, direction)];
    names.extend(field.aliases.iter().map(name_tokens));
    for alias_all in &container.alias_all {
        let styled = apply_field_style(Some(alias_all), unraw(&ident.to_string()));
        names.push(name_tokens(&Name::Lit(SharedStr::Owned(styled))));
    }
    names
}

/// All names a field accepts when deserializing.
pub(crate) fn field_names(
    ident: &Ident,
    field: &DeserAttrs,
    container: &DeserAttrs,
    variant: Option<&DeserAttrs>,
) -> Vec<TokenStream> {
    field_names_for(ident, field, container, variant, Direction::Deserialize)
}

/// The name of a variant in a direction.
pub(crate) fn variant_name_for(
    ident: &Ident,
    variant: &DeserAttrs,
    container: &DeserAttrs,
    direction: Direction,
) -> TokenStream {
    if let Some(name) = variant.variant_name_for(direction.into()) {
        return variant_name_tokens(name, ident.span());
    }
    if let Some(rename) = variant.rename_for(direction.into()) {
        return name_tokens(rename);
    }
    let styled = container
        .rename_all_for(direction.into())
        .map(|style| style.apply_to_variant(unraw(&ident.to_string())))
        .unwrap_or_else(|| unraw(&ident.to_string()).to_string());
    let mut lit = Literal::string(&styled);
    lit.set_span(ident.span());
    std::iter::once(TokenTree::Literal(lit)).collect()
}

/// The name of a variant for serialization.
pub(crate) fn variant_name(
    ident: &Ident,
    variant: &DeserAttrs,
    container: &DeserAttrs,
) -> TokenStream {
    variant_name_for(ident, variant, container, Direction::Serialize)
}

/// All tag names a variant accepts in a direction.
pub(crate) fn variant_names_for(
    ident: &Ident,
    variant: &DeserAttrs,
    container: &DeserAttrs,
    direction: Direction,
) -> Vec<TokenStream> {
    let mut names = vec![variant_name_for(ident, variant, container, direction)];
    names.extend(variant.aliases.iter().map(name_tokens));
    for style in &container.alias_all {
        names.push(name_tokens(&Name::Lit(SharedStr::Owned(
            apply_variant_style(Some(style), unraw(&ident.to_string())),
        ))));
    }
    names
}

/// All tag names a variant accepts when deserializing.
pub(crate) fn variant_names(
    ident: &Ident,
    variant: &DeserAttrs,
    container: &DeserAttrs,
) -> Vec<TokenStream> {
    variant_names_for(ident, variant, container, Direction::Serialize)
}

/// The name used to describe the container in a direction.
pub(crate) fn container_name_for(
    input: &DeriveInput,
    attrs: &DeserAttrs,
    direction: Direction,
) -> TokenStream {
    match attrs.rename_for(direction.into()) {
        Some(name) => name_tokens(name),
        None => {
            let mut lit = Literal::string(unraw(&input.ident.to_string()));
            lit.set_span(input.ident.span());
            std::iter::once(TokenTree::Literal(lit)).collect()
        }
    }
}

/// The name used to describe the container when serializing.  The fallback to
/// `expecting` is kept for callers that have not moved to
/// [`container_name_for`] yet (notably enum error messages).
pub(crate) fn container_name(input: &DeriveInput, attrs: &DeserAttrs) -> TokenStream {
    match attrs
        .expecting
        .as_ref()
        .or_else(|| attrs.rename_for(Direction::Serialize.into()))
    {
        Some(name) => name_tokens(name),
        None => container_name_for(input, attrs, Direction::Serialize),
    }
}

/// The name used in error messages in a direction.
pub(crate) fn expecting_name_for(
    input: &DeriveInput,
    attrs: &DeserAttrs,
    direction: Direction,
) -> TokenStream {
    match attrs.expecting.as_ref() {
        Some(name) => name_tokens(name),
        None => container_name_for(input, attrs, direction),
    }
}

/// The name used in error messages when deserializing.
pub(crate) fn expecting_name(input: &DeriveInput, attrs: &DeserAttrs) -> TokenStream {
    expecting_name_for(input, attrs, Direction::Deserialize)
}

/// The predicate of `skip_serializing_if`.  Prefer the original attribute
/// tokens: a typed `PathType` cannot represent qualified paths such as
/// `<[u8]>::is_empty` and would emit a bare, unresolved `is_empty`.
pub(crate) fn skip_serializing_if(attrs: &DeserAttrs) -> Option<TokenStream> {
    attrs
        .skip_serializing_if_tokens()
        .cloned()
        .or_else(|| attrs.skip_serializing_if.as_ref().map(path_tokens))
}

// ---------------------------------------------------------------------------
// Adapters and traits
// ---------------------------------------------------------------------------

/// The field adapter for a direction.  WP7 has already rewritten `_` to
/// `__deser::adapters::Same` in `adapter_tokens_for`.
pub(crate) fn field_adapter(attrs: &DeserAttrs, direction: Direction) -> Option<Type> {
    attrs
        .adapter_tokens_for(direction)
        .and_then(|tokens| crate::ty::parse_type(tokens.clone()).ok())
}

/// The container adapter for a direction, rewritten by WP7's
/// `finalize_container` (`_` becomes `__deser::adapters::Derived`).
pub(crate) fn container_adapter(attrs: &DeserAttrs, direction: Direction) -> Option<Type> {
    attrs
        .adapter_tokens_for(direction)
        .and_then(|tokens| crate::ty::parse_type(tokens.clone()).ok())
}

/// Whether the container adapter wraps the derived impl.
pub(crate) fn uses_derived(adapter: &Type) -> bool {
    contains_ident(&type_tokens(adapter), "Derived")
}

/// The three ways a container adapter affects code generation.  Computed once
/// so the Serialize and Deserialize emitters cannot drift apart.
pub(crate) enum AdapterMode {
    /// No adapter: emit only the derived impl.
    DerivedOnly,
    /// An adapter that replaces the public impl: emit only the forwarding impl.
    ForwardOnly(Type),
    /// An adapter wrapping `_`: emit both the forwarding impl and the
    /// `Derived*` impl it delegates to.
    WrapDerived(Type),
}

pub(crate) fn adapter_mode(attrs: &DeserAttrs, direction: Direction) -> AdapterMode {
    match container_adapter(attrs, direction) {
        None => AdapterMode::DerivedOnly,
        Some(adapter) if uses_derived(&adapter) => AdapterMode::WrapDerived(adapter),
        Some(adapter) => AdapterMode::ForwardOnly(adapter),
    }
}

/// Does a token stream contain an identifier with this name?
pub(crate) fn contains_ident(tokens: &TokenStream, name: &str) -> bool {
    tokens.clone().into_iter().any(|tt| match tt {
        TokenTree::Ident(i) => i == name,
        TokenTree::Group(g) => contains_ident(&g.stream(), name),
        _ => false,
    })
}

/// The trait implemented by the derived impl: `Derived*` when an adapter wraps
/// it, otherwise the public trait.
pub(crate) fn ser_trait(attrs: &DeserAttrs) -> TokenStream {
    match container_adapter(attrs, Direction::Serialize) {
        Some(adapter) if uses_derived(&adapter) => quote! { __deser::__derive::DerivedSerialize },
        _ => quote! { __deser::Serialize },
    }
}

pub(crate) fn de_trait(attrs: &DeserAttrs) -> TokenStream {
    match container_adapter(attrs, Direction::Deserialize) {
        Some(adapter) if uses_derived(&adapter) => {
            quote! { __deser::__derive::DerivedDeserialize<'de> }
        }
        _ => quote! { __deser::Deserialize<'de> },
    }
}

/// An expression creating a reference to a value (`SerializeRef`).
pub(crate) fn serialize_ref(ty: &Type, adapter: Option<&Type>, value: TokenStream) -> TokenStream {
    let ty = type_tokens(ty);
    match adapter {
        Some(adapter) => {
            let a = type_tokens(adapter);
            let span = a.span();
            quote_spanned! { span=>
                __deser::ser::SerializeRef::serialize_as::<#a, #ty>(#value)
            }
        }
        None => quote! { __deser::ser::SerializeRef::new(#value) },
    }
}

/// An expression creating a serialize handle for a value.
pub(crate) fn serialize_handle(
    ty: &Type,
    adapter: Option<&Type>,
    value: TokenStream,
) -> TokenStream {
    match adapter {
        Some(_) => {
            let reference = serialize_ref(ty, adapter, value);
            quote! { __deser::ser::SerializeHandle::from(#reference) }
        }
        None => quote! { __deser::ser::SerializeHandle::to(#value) },
    }
}

/// The `Serialize` impl path of a value, via its adapter if it has one.
pub(crate) fn serialize_impl(ty: &Type, adapter: Option<&Type>) -> TokenStream {
    let ty = type_tokens(ty);
    match adapter {
        Some(adapter) => {
            let a = type_tokens(adapter);
            let span = a.span();
            quote_spanned! { span=> < #a as __deser::Serialize<#ty> > }
        }
        None => quote! { < #ty as __deser::Serialize > },
    }
}

/// An expression that deserializes into a slot.
pub(crate) fn field_sink(ty: &Type, adapter: Option<&Type>, slot: TokenStream) -> TokenStream {
    let ty = type_tokens(ty);
    match adapter {
        Some(adapter) => {
            let a = type_tokens(adapter);
            let span = a.span();
            quote_spanned! { span=>
                < #a as __deser::Deserialize<'de, #ty> >::deserialize_into(#slot, __state)
            }
        }
        None => quote! { < #ty as __deser::Deserialize<'de> >::deserialize_into(#slot, __state) },
    }
}

/// An expression that checks whether a value is optional.
pub(crate) fn is_optional(ty: &Type, adapter: Option<&Type>, value: TokenStream) -> TokenStream {
    let ser = serialize_impl(ty, adapter);
    quote! { #ser::is_optional(#value) }
}

/// An expression deserializing an atom into a slot.
pub(crate) fn atom_into(ty: &Type, adapter: Option<&Type>, slot: TokenStream) -> TokenStream {
    let t = type_tokens(ty);
    match adapter {
        Some(adapter) => {
            let a = type_tokens(adapter);
            let span = a.span();
            quote_spanned! { span=>
                < #a as __deser::Deserialize<'de, #t> >::__private_atom_into(#slot, __atom, __state)
            }
        }
        None => quote! { __deser::__derive::atom_into(#slot, __atom, __state) },
    }
}

/// An expression deserializing a borrowed atom into a slot.
pub(crate) fn borrowed_atom_into(
    ty: &Type,
    adapter: Option<&Type>,
    slot: TokenStream,
) -> TokenStream {
    let t = type_tokens(ty);
    match adapter {
        Some(adapter) => {
            let a = type_tokens(adapter);
            let span = a.span();
            quote_spanned! { span=>
                < #a as __deser::Deserialize<'de, #t> >::__private_borrowed_atom_into(#slot, __atom, __state)
            }
        }
        None => quote! { __deser::__derive::borrowed_atom_into(#slot, __atom, __state) },
    }
}

/// Match arms for a list of names.
pub(crate) fn name_arms(names: &[TokenStream], result: TokenStream) -> TokenStream {
    let mut lits = Vec::new();
    let mut exprs = Vec::new();
    // Literal names become patterns; names from paths/macros use a guard.
    for name in names {
        let is_lit = name
            .clone()
            .into_iter()
            .all(|tt| matches!(tt, TokenTree::Literal(_)));
        if is_lit {
            lits.push(name.clone());
        } else {
            exprs.push(name.clone());
        }
    }
    let mut rv = if lits.is_empty() {
        TokenStream::new()
    } else {
        quote! { #(#lits)|* => #result, }
    };
    for expr in exprs {
        rv.extend(quote! {
            __name if __name == (#expr) => #result,
        });
    }
    rv
}

/// Whether a named field is skipped in the given direction.
pub(crate) fn is_skipped(attrs: &DeserAttrs, direction: Direction) -> bool {
    attrs.skip
        || match direction {
            Direction::Serialize => attrs.skip_serializing,
            Direction::Deserialize => attrs.skip_deserializing,
        }
}

/// Collect the fields of a struct that take part in the given direction.
pub(crate) fn active_fields<'a>(
    fields: &'a [Field],
    direction: Direction,
) -> CodegenResult<Vec<(&'a Field, DeserAttrs)>> {
    let mut out = Vec::new();
    for field in fields {
        let attrs = field_attrs(field)?;
        if !is_skipped(&attrs, direction) {
            out.push((field, attrs));
        }
    }
    Ok(out)
}

/// The default expression for a skipped field when building a struct.
pub(crate) fn skipped_value(
    ty: &Type,
    default: Option<&TypeDefault>,
    container: Option<&DeserAttrs>,
    ident: &Ident,
) -> TokenStream {
    let ty_tokens = type_tokens(ty);
    match (default, container.and_then(|c| c.default.as_ref())) {
        (Some(TypeDefault::Explicit(expr)), _) => expr_tokens(expr),
        (Some(TypeDefault::Verbatim(tokens)), _) => tokens.clone(),
        (None, Some(TypeDefault::Explicit(expr))) => {
            let expr = expr_tokens(expr);
            let field = ident;
            quote! { (#expr).#field }
        }
        (None, Some(TypeDefault::Verbatim(tokens))) => {
            let field = ident;
            quote! { (#tokens).#field }
        }
        (None, Some(TypeDefault::Implicit)) => quote! {
            < #ty_tokens as __deser::__derive::Default>::default()
        },
        (Some(TypeDefault::Implicit), _) | (None, None) => quote! {
            < #ty_tokens as __deser::__derive::Default>::default()
        },
    }
}

/// Build the `__private_begin` implementation that does not have a `finish`
/// step (unit structs).
pub(crate) fn begin_without_finish(
    trait_tokens: &TokenStream,
    type_name: &TokenStream,
) -> TokenStream {
    quote! {
        #[inline]
        fn __private_begin<'__a>(
            __value: &'__a Self,
            __state: &mut __deser::State,
        ) -> __deser::__derive::Result<__deser::__derive::Begin<'__a>> {
            let __shape = <Self as #trait_tokens>::container_shape(__value);
            __deser::__derive::Ok(__deser::__derive::Begin::emit(
                <Self as #trait_tokens>::serialize(__value, __state)?,
                __shape,
                false,
            ))
        }

        fn describe(__value: &Self, __d: &mut dyn __deser::ser::Describe) {
            let _ = __value;
            __d.unit_struct(#type_name);
        }
    }
}

/// Helper for name-only attributes that are invalid at some levels.
pub(crate) fn reject_field_tag(fields: &Fields, span: Span) -> CodegenResult<()> {
    match fields {
        Fields::Named(fields) | Fields::Unnamed(fields) => {
            for field in fields {
                let attrs = field_attrs(field)?;
                if attrs.tag_flag {
                    return fail(
                        field.span,
                        "tag fields are only supported in other variants of enums",
                    );
                }
            }
        }
        Fields::Unit => {}
    }
    let _ = span;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::derive::derive_input;

    fn parse(input: &str) -> DeriveInput {
        derive_input(input.parse().unwrap()).unwrap()
    }

    #[test]
    fn named_struct_serialize_shape() {
        let input = parse(
            r#"
            #[deser(rename_all = "camelCase")]
            struct Account<'a, T: Clone> {
                user_id: u64,
                #[deser(rename = "holder", skip_serializing_if = is_empty)]
                holder: &'a T,
                #[deser(skip)]
                secret: String,
            }
        "#,
        );
        let tokens = expand_serialize(&input).unwrap().to_string();
        assert!(tokens.contains("extern crate deser as __deser"));
        assert!(tokens.contains("const _ : () = {"));
        assert!(tokens.contains("T : Clone > __deser :: Serialize for Account <"));
        assert!(tokens.contains("T : __deser :: Serialize"));
        assert!(tokens.contains("\"userId\""));
        assert!(tokens.contains("\"holder\""));
        assert!(!tokens.contains("\"secret\""));
        assert!(tokens.contains("is_empty"));
        assert!(tokens.contains("__deser :: __derive :: IndexedStruct"));
    }

    #[test]
    fn named_struct_deserialize_shape() {
        let input = parse(
            r#"
            struct Account<'a, T> {
                user_id: u64,
                #[deser(default, alias = "owner")]
                holder: &'a T,
                #[deser(skip)]
                secret: String,
            }
        "#,
        );
        let tokens = expand_deserialize(&input).unwrap().to_string();
        assert!(
            tokens.contains("__deser :: Deserialize < 'de > for Account <")
                && tokens.contains("T : __deser :: Deserialize < 'de >")
        );
        assert!(tokens.contains("T : __deser :: Deserialize < 'de >"));
        assert!(tokens.contains("__deser :: __derive :: StructInfo"));
        assert!(tokens.contains("__deser :: __derive :: StructSink :: handle"));
        assert!(tokens.contains("\"owner\""));
        assert!(tokens.contains("__deser :: __derive :: Default :: default"));
        assert!(!tokens.contains("\"secret\""));
    }

    #[test]
    fn crate_alias_is_spanned() {
        let input = parse("#[deser(crate = my_deser)] struct S { a: u8 }");
        let tokens = expand_serialize(&input).unwrap().to_string();
        assert!(tokens.contains("use my_deser as __deser"));
        assert!(!tokens.contains("extern crate deser"));
    }

    #[test]
    fn error_carries_field_span() {
        let input = parse("struct S { #[deser(tag)] a: u8, b: u8 }");
        let err = expand_serialize(&input).unwrap_err();
        let span = match &input.data {
            crate::derive::Data::Struct(Fields::Named(fields)) => fields[0].span,
            _ => unreachable!(),
        };
        // `Span` has no `PartialEq`; compare its debug representation so the
        // test still pins the error to the field's span.
        assert_eq!(format!("{:?}", err.span), format!("{:?}", span));
        assert_eq!(
            err.expected,
            "tag fields are only supported in other variants of enums"
        );
    }

    #[test]
    fn rename_styles() {
        assert_eq!(apply_field_style(Some("camelCase"), "user_id"), "userId");
        assert_eq!(
            apply_field_style(Some("SCREAMING-KEBAB-CASE"), "user_id"),
            "USER-ID"
        );
        assert_eq!(
            apply_variant_style(Some("snake_case"), "NewType"),
            "new_type"
        );
        assert_eq!(apply_variant_style(Some("camelCase"), "NewType"), "newType");
    }

    #[test]
    fn adapter_infer_rewrite() {
        // WP7 rewrites `_` in adapters while parsing, preserving spans.
        let input = parse("struct S { #[deser(as = adapters::Wrap<_, T>)] a: u8 }");
        let crate::derive::Data::Struct(Fields::Named(fields)) = &input.data else {
            panic!()
        };
        let attrs = field_attrs(&fields[0]).unwrap();
        let adapter = field_adapter(&attrs, Direction::Serialize).unwrap();
        let tokens = type_tokens(&adapter).to_string();
        assert!(
            tokens.contains("adapters :: Wrap < __deser :: adapters :: Same , T >"),
            "{tokens}"
        );
    }

    #[test]
    fn where_clause_semicolon_is_not_reemitted() {
        let input = parse(
            r#"
            struct Generic<T>(T, u16)
            where
                T: std::fmt::Display + std::str::FromStr,
                T::Err: std::fmt::Display;
            "#,
        );
        let tokens = expand_serialize(&input).unwrap().to_string();
        assert!(tokens.contains("T :: Err : std :: fmt :: Display , T : __deser :: Serialize"));
        assert!(!tokens.contains("Display ;"));
    }

    #[test]
    fn multiple_deser_attributes_are_joined() {
        let input = parse(
            r#"
            #[deser(rename(serialize = "Out", deserialize = "In"))]
            #[deser(rename_all(serialize = "camelCase", deserialize = "kebab-case"))]
            struct Renamed { max_items: u32 }
            "#,
        );
        let tokens = expand_serialize(&input).unwrap().to_string();
        assert!(tokens.contains("\"Out\""));
        assert!(tokens.contains("\"maxItems\""));
    }
}
