//! Rendering of expressions, for derives that rebuild them.

use super::*;
use crate::expr::{
    Block, Cond, Expr, Label, Lit, MatchArm, Member, RangeOp, Stmt, StmtKind, StructField,
};
use std::ffi::CStr;

/// Render an operator such as `+=` into puncts with rustc joint spacing.
fn op_tokens(op: &str) -> TokenStream {
    op.parse().unwrap_or_else(|_| TokenStream::new())
}

pub(super) fn member_tokens(member: &Member) -> TokenStream {
    member.to_token_stream()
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
        Cond::Chain(parts) => {
            let parts = parts.iter().map(cond_tokens);
            quote! { #(#parts)&&* }
        }
    }
}

fn stmt_tokens(stmt: &Stmt) -> TokenStream {
    let body = match &stmt.kind {
        StmtKind::Expr(expr) => expr_tokens(expr),
        StmtKind::Let {
            pat,
            ty,
            expr,
            else_,
        } => {
            let pat = pat.clone();
            let ty = ty.as_ref().map(|(colon, ty)| typed_tokens(*colon, ty));
            let else_ = else_.as_ref().map(|block| {
                let block = block_tokens(block);
                quote! { else #block }
            });
            match expr {
                Some(expr) => {
                    let expr = expr_tokens(expr);
                    quote! { let #pat #ty = #expr #else_ }
                }
                None => quote! { let #pat #ty },
            }
        }
        StmtKind::Item(tokens) => tokens.clone(),
        StmtKind::Empty => TokenStream::new(),
    };
    let attrs = &stmt.attrs;
    if stmt.semi {
        quote! { #(#attrs)* #body ; }
    } else {
        quote! { #(#attrs)* #body }
    }
}

fn block_tokens(block: &Block) -> TokenStream {
    let stmts = block.stmts.iter().map(stmt_tokens);
    quote! { { #(#stmts)* } }
}

fn struct_field_tokens(field: &StructField) -> TokenStream {
    let attrs = &field.attrs;
    let member = member_tokens(&field.member);
    let expr = expr_tokens(&field.expr);
    if field.colon.is_some() {
        quote! { #(#attrs)* #member : #expr }
    } else {
        quote! { #(#attrs)* #member }
    }
}

/// `: Type`, with the colon's span.
fn typed_tokens(colon: Span, ty: &Type) -> TokenStream {
    let colon = punct_tokens(':', colon);
    let ty = type_tokens(ty);
    quote! { #colon #ty }
}

fn match_arm_tokens(arm: &MatchArm, last: bool) -> TokenStream {
    let pat = arm.pat.clone();
    let guard = arm.guard.as_ref().map(|cond| {
        let cond = cond_tokens(cond);
        quote! { if #cond }
    });
    let body = expr_tokens(&arm.body);
    let needed = !last && !crate::expr::is_block_like(&arm.body);
    let comma = match arm.comma {
        Some(span) => Some(punct_tokens(',', span)),
        None => needed.then(|| quote! { , }),
    };
    quote! { #pat #guard => #body #comma }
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
        Expr::Attributed { attrs, expr } => {
            let expr = expr_tokens(expr);
            quote! { #(#attrs)* #expr }
        }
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
                // Interior NULs cannot appear in a valid C-string literal, and
                // dropping the literal would lose it from the generated code.
                // Report it where the literal was instead.
                Err(_) => {
                    let message = Literal::string(&format!(
                        "C string literal contains an interior NUL: {bytes:?}"
                    ));
                    quote_spanned! { *span=> compile_error! { #message } }
                }
            }
        }
        Expr::Lit(Lit::Int(s) | Lit::Float(s) | Lit::Char(s)) => {
            s.parse::<TokenStream>().unwrap_or_else(|_| quote! { #s })
        }
        Expr::Lit(Lit::Other(tokens)) => tokens.clone(),
        Expr::Lit(Lit::Bool(b)) => quote! { #b },
        Expr::Path(path) => path_tokens_with(path, true),
        Expr::Macro {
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
            let ty = type_tokens(ty);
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
            recv,
            method,
            turbofish,
            args,
            ..
        } => {
            let recv = expr_tokens(recv);
            let mut generics = TokenStream::new();
            generic_args_tokens_into(turbofish, true, method.span(), &mut generics);
            let args = args.iter().map(expr_tokens);
            quote! { #recv . #method #generics ( #(#args),* ) }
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
        Expr::RawAddr { mutable, expr, .. } => {
            let expr = expr_tokens(expr);
            if *mutable {
                quote! { & raw mut #expr }
            } else {
                quote! { & raw const #expr }
            }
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
            span,
            binder,
            async_span,
            move_span,
            params,
            output,
            body,
        } => {
            let binder = binder.as_ref().map(|lifetimes| {
                let for_ = Ident::new("for", *span);
                let lifetimes = lifetimes.iter().map(crate::emit::for_lifetime_tokens);
                quote! { #for_ < #(#lifetimes),* > }
            });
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
            let params = params.iter().map(|param| {
                let (attrs, pat) = (&param.attrs, &param.pat);
                let ty = param
                    .ty
                    .as_ref()
                    .map(|(colon, ty)| typed_tokens(*colon, ty));
                quote! { #(#attrs)* #pat #ty }
            });
            let output = output.as_deref().map(return_type_tokens);
            let body = expr_tokens(body);
            quote! { #binder #async_kw #move_kw | #(#params),* | #output #body }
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
            let arms = arms
                .iter()
                .enumerate()
                .map(|(n, arm)| match_arm_tokens(arm, n + 1 == arms.len()));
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
        Expr::Become { span, expr } => {
            let become_ = Ident::new("become", *span);
            let expr = expr_tokens(expr);
            quote! { #become_ #expr }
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
        Expr::ConstBlock { span, block } => {
            let span = *span;
            let block = block_tokens(block);
            quote_spanned! { span=> const #block }
        }
    }
}

impl ToTokens for Expr {
    fn to_tokens(&self, tokens: &mut TokenStream) {
        tokens.extend(expr_tokens(self));
    }
}

impl PartialEq for Expr {
    fn eq(&self, other: &Self) -> bool {
        super::identity_tokens(self) == super::identity_tokens(other)
    }
}

impl Eq for Expr {}

impl std::hash::Hash for Expr {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        super::identity_hash(self, state);
    }
}
