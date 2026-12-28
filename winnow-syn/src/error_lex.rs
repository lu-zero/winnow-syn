//! Span helpers that need to look *inside* token trees and source locations.
//!
//! This module is private to [`crate::error`]; its public items are re-exported
//! there so callers keep a single diagnostics entry point.
//!
//! `proc-macro2` only exposes byte positions (`start`, `end`, `byte_range`,
//! `file`) when its own `span-locations` feature is on. A dependency's Cargo
//! feature does **not** set `cfg(feature = "span-locations")` in this crate, so
//! the mode is detected from `Span`'s debug rendering instead: with locations
//! it contains `bytes(lo..hi)`, without them it is just `Span`. That keeps the
//! same code compiling in both configurations.

use crate::{Group, Ident, Literal, Span, TokenStream, TokenTree};

/// Whether `proc-macro2` was built with source locations available.
///
/// This is a runtime probe of `Span`'s `Debug` output; it is equivalent to
/// `cfg!(feature = "span-locations")` on the `proc-macro2` side and needs no
/// build script in this crate.
pub fn locations_available() -> bool {
    let key = debug_span_key(Span::call_site());
    let bytes = key.as_bytes();
    let mut i = 0;
    while i + 6 <= bytes.len() {
        if &bytes[i..i + 6] == b"bytes(" {
            return true;
        }
        i += 1;
    }
    false
}

/// The plain debug key used by the historical [`crate::error::span_key`].
pub(crate) fn debug_span_key(span: Span) -> String {
    format!("{:?}", span)
}

/// The original source text behind `span`, when `proc-macro2` can recover it.
///
/// With `span-locations` this is the exact token text for parsed tokens;
/// without it `proc-macro2` always returns `None`.
pub fn span_source_text(span: Span) -> Option<String> {
    span.source_text()
}

/// A token-exact fingerprint: the byte range from `Debug` plus the token's
/// source text. Without `span-locations` both pieces collapse (`Span`, `None`)
/// and the fingerprint degenerates to the old opaque key.
pub(crate) fn token_span_key(span: Span) -> String {
    match span.source_text() {
        Some(text) => format!("{}|{}", debug_span_key(span), text),
        None => debug_span_key(span),
    }
}

/// Compare spans with an explicitly chosen mode, so both paths can be pinned
/// by tests independently of which features Cargo enabled.
pub(crate) fn same_span_with(a: Span, b: Span, token_exact: bool) -> bool {
    if token_exact {
        token_span_key(a) == token_span_key(b)
    } else {
        debug_span_key(a) == debug_span_key(b)
    }
}

/// A node whose individual tokens can be enumerated with their original spans.
///
/// The parser's AST nodes keep the spans of the tokens they consume (operators,
/// delimiters, identifiers, raw token streams), but do not implement
/// `quote::ToTokens`. This trait exposes those stored spans without changing
/// the AST modules; [`token_spans`] is the public entry point.
pub trait TokenSpans {
    /// Append every token span in source order to `out`.
    fn collect_token_spans(&self, out: &mut Vec<Span>);
}

/// Every stored token span of a node, in source order.
///
/// Unlike `Spanned::span`, this reaches *inside* a `Type`, `Expr` or other AST
/// node, so a diagnostic can point at the offending operator, generic argument
/// or nested token rather than only at the node's first token.
pub fn token_spans<T: TokenSpans + ?Sized>(node: &T) -> Vec<Span> {
    let mut out = Vec::new();
    node.collect_token_spans(&mut out);
    out
}

/// Flatten the `ToTokens` output of any node into token spans.
///
/// For nodes that already implement `quote::ToTokens` (including every
/// `proc_macro2` token type and `TokenStream`), this is the ToTokens-based
/// counterpart of [`token_spans`].
pub fn spans_from_tokens(node: &impl quote::ToTokens) -> Vec<Span> {
    token_spans(&node.to_token_stream())
}

impl<T: TokenSpans + ?Sized> TokenSpans for &T {
    fn collect_token_spans(&self, out: &mut Vec<Span>) {
        (**self).collect_token_spans(out)
    }
}

impl<T: TokenSpans> TokenSpans for Box<T> {
    fn collect_token_spans(&self, out: &mut Vec<Span>) {
        (**self).collect_token_spans(out)
    }
}

impl<T: TokenSpans> TokenSpans for Option<T> {
    fn collect_token_spans(&self, out: &mut Vec<Span>) {
        if let Some(node) = self {
            node.collect_token_spans(out)
        }
    }
}

impl<T: TokenSpans> TokenSpans for Vec<T> {
    fn collect_token_spans(&self, out: &mut Vec<Span>) {
        for node in self {
            node.collect_token_spans(out)
        }
    }
}

impl TokenSpans for Span {
    fn collect_token_spans(&self, out: &mut Vec<Span>) {
        out.push(*self);
    }
}

impl TokenSpans for TokenStream {
    fn collect_token_spans(&self, out: &mut Vec<Span>) {
        for tt in self.clone() {
            tt.collect_token_spans(out);
        }
    }
}

impl TokenSpans for TokenTree {
    fn collect_token_spans(&self, out: &mut Vec<Span>) {
        match self {
            TokenTree::Group(group) => group.collect_token_spans(out),
            TokenTree::Ident(id) => id.collect_token_spans(out),
            TokenTree::Punct(p) => p.collect_token_spans(out),
            TokenTree::Literal(lit) => lit.collect_token_spans(out),
        }
    }
}

impl TokenSpans for Group {
    fn collect_token_spans(&self, out: &mut Vec<Span>) {
        out.push(self.span());
        self.stream().collect_token_spans(out);
    }
}

impl TokenSpans for Ident {
    fn collect_token_spans(&self, out: &mut Vec<Span>) {
        out.push(self.span());
    }
}

impl TokenSpans for Literal {
    fn collect_token_spans(&self, out: &mut Vec<Span>) {
        out.push(self.span());
    }
}

impl TokenSpans for proc_macro2::Punct {
    fn collect_token_spans(&self, out: &mut Vec<Span>) {
        out.push(self.span());
    }
}

// ---- types ----

#[cfg(feature = "types")]
impl TokenSpans for crate::path::Path {
    fn collect_token_spans(&self, out: &mut Vec<Span>) {
        // `::` and `>` are recorded as bools, not as tokens with spans.
        if let Some(q) = &self.qself {
            out.push(q.span);
            q.ty.collect_token_spans(out);
            q.trait_.collect_token_spans(out);
        }
        for segment in &self.segments {
            segment.ident.collect_token_spans(out);
            segment.args.collect_token_spans(out);
        }
    }
}

#[cfg(feature = "types")]
impl TokenSpans for crate::path::GenericArgs {
    fn collect_token_spans(&self, out: &mut Vec<Span>) {
        out.extend(self.open_span);
        self.args.collect_token_spans(out);
    }
}

#[cfg(feature = "types")]
impl TokenSpans for crate::path::GenericArg {
    fn collect_token_spans(&self, out: &mut Vec<Span>) {
        use crate::path::GenericArg;
        match self {
            GenericArg::Lifetime(i) => i.collect_token_spans(out),
            GenericArg::Type(ty) => ty.collect_token_spans(out),
            GenericArg::Const(c) => c.tokens().collect_token_spans(out),
            GenericArg::Binding(b) => {
                b.ident.collect_token_spans(out);
                b.args.collect_token_spans(out);
                out.push(b.eq_span);
                b.value.collect_token_spans(out);
            }
            GenericArg::Bound(b) => {
                b.ident.collect_token_spans(out);
                b.args.collect_token_spans(out);
                b.bounds.collect_token_spans(out);
            }
            GenericArg::Infer(span) => out.push(*span),
        }
    }
}

#[cfg(feature = "types")]
impl TokenSpans for crate::ty::ArrayLen {
    fn collect_token_spans(&self, out: &mut Vec<Span>) {
        use crate::ty::ArrayLen;
        match self {
            ArrayLen::Lit(lit) => lit.collect_token_spans(out),
            ArrayLen::Path(path) => path.collect_token_spans(out),
            ArrayLen::ConstBlock(tokens) | ArrayLen::Opaque(tokens) => {
                tokens.collect_token_spans(out)
            }
            ArrayLen::Binary { lhs, rhs, .. } => {
                lhs.collect_token_spans(out);
                rhs.collect_token_spans(out);
            }
            ArrayLen::Macro { path, bang, args } => {
                path.collect_token_spans(out);
                bang.collect_token_spans(out);
                args.collect_token_spans(out);
            }
        }
    }
}

#[cfg(feature = "generics")]
impl TokenSpans for crate::generics::Bound {
    fn collect_token_spans(&self, out: &mut Vec<Span>) {
        use crate::generics::Bound;
        match self {
            Bound::Lifetime(ident) => ident.collect_token_spans(out),
            Bound::Trait(ty) => ty.collect_token_spans(out),
            Bound::Maybe { question, bound } => {
                out.push(*question);
                bound.collect_token_spans(out);
            }
            Bound::For {
                for_span,
                lifetimes,
                bounds,
            } => {
                out.push(*for_span);
                lifetimes.collect_token_spans(out);
                for bound in bounds {
                    bound.collect_token_spans(out);
                }
            }
        }
    }
}

#[cfg(feature = "types")]
impl TokenSpans for crate::ty::ForLifetime {
    fn collect_token_spans(&self, out: &mut Vec<Span>) {
        for attr in &self.attrs {
            quote::ToTokens::to_token_stream(attr).collect_token_spans(out);
        }
        self.ident.collect_token_spans(out);
        self.bounds.collect_token_spans(out);
    }
}

#[cfg(feature = "types")]
impl TokenSpans for crate::ty::BareFnArg {
    fn collect_token_spans(&self, out: &mut Vec<Span>) {
        self.name.collect_token_spans(out);
        out.extend(self.colon);
        self.ty.collect_token_spans(out);
    }
}

#[cfg(feature = "types")]
impl TokenSpans for crate::ty::Type {
    fn collect_token_spans(&self, out: &mut Vec<Span>) {
        use crate::ty::Type;
        match self {
            Type::Path(path) => path.collect_token_spans(out),
            Type::Ref {
                lifetime, inner, ..
            } => {
                lifetime.collect_token_spans(out);
                inner.collect_token_spans(out);
            }
            Type::Ptr { inner, .. } | Type::Slice(inner) | Type::Paren(inner) => {
                inner.collect_token_spans(out)
            }
            Type::Group { elem, .. } => elem.collect_token_spans(out),
            Type::SelfType(ident) => ident.collect_token_spans(out),
            // These variants carry no token of their own beyond their span.
            Type::Never(_) | Type::Infer(_) => {}
            Type::Tuple { elems: tys, .. }
            | Type::TraitObject { bounds: tys, .. }
            | Type::ImplTrait(tys) => tys.collect_token_spans(out),
            Type::Array { elem, len } => {
                elem.collect_token_spans(out);
                len.collect_token_spans(out);
            }
            Type::Macro {
                path, bang, args, ..
            } => {
                path.collect_token_spans(out);
                bang.collect_token_spans(out);
                args.collect_token_spans(out);
            }
            Type::BareFn { inputs, output, .. } => {
                inputs.collect_token_spans(out);
                output.collect_token_spans(out);
            }
            Type::TraitFn { inputs, output, .. } => {
                inputs.collect_token_spans(out);
                output.collect_token_spans(out);
            }
            Type::Forall { lifetimes, inner } => {
                lifetimes.collect_token_spans(out);
                inner.collect_token_spans(out);
            }
            Type::Lifetime(ident) => ident.collect_token_spans(out),
            Type::PreciseCapture(args) => args.collect_token_spans(out),
            Type::Maybe(inner) => inner.collect_token_spans(out),
            Type::Opaque(tokens) => tokens.collect_token_spans(out),
        }
    }
}

// ---- expressions ----

#[cfg(feature = "types")]
impl TokenSpans for crate::member::Index {
    fn collect_token_spans(&self, out: &mut Vec<Span>) {
        out.push(self.span);
    }
}

#[cfg(feature = "expr")]
impl TokenSpans for crate::expr::Member {
    fn collect_token_spans(&self, out: &mut Vec<Span>) {
        match self {
            crate::expr::Member::Named(id) => id.collect_token_spans(out),
            crate::expr::Member::Unnamed(index) => index.collect_token_spans(out),
        }
    }
}

#[cfg(feature = "expr")]
impl TokenSpans for crate::expr::Label {
    fn collect_token_spans(&self, out: &mut Vec<Span>) {
        self.name.collect_token_spans(out);
        self.colon.collect_token_spans(out);
    }
}

#[cfg(feature = "expr")]
impl TokenSpans for crate::expr::Lit {
    fn collect_token_spans(&self, out: &mut Vec<Span>) {
        use crate::expr::Lit;
        match self {
            Lit::Other(tokens) => tokens.collect_token_spans(out),
            Lit::ByteStr { token, .. } | Lit::Byte { token, .. } | Lit::CStr { token, .. } => {
                out.push(token.span());
            }
            // These literals only keep their decoded value, not tokens.
            Lit::Str(_) | Lit::Int(_) | Lit::Float(_) | Lit::Char(_) | Lit::Bool(_) => {}
        }
    }
}

#[cfg(feature = "expr")]
impl TokenSpans for crate::expr::Cond {
    fn collect_token_spans(&self, out: &mut Vec<Span>) {
        use crate::expr::Cond;
        match self {
            Cond::Expr(expr) => expr.collect_token_spans(out),
            Cond::Let {
                pat,
                expr,
                let_span,
            } => {
                pat.collect_token_spans(out);
                let_span.collect_token_spans(out);
                expr.collect_token_spans(out);
            }
            Cond::Chain(parts) => parts.collect_token_spans(out),
        }
    }
}

#[cfg(feature = "expr")]
impl TokenSpans for crate::expr::StmtKind {
    fn collect_token_spans(&self, out: &mut Vec<Span>) {
        use crate::expr::StmtKind;
        match self {
            StmtKind::Expr(expr) => expr.collect_token_spans(out),
            StmtKind::Let {
                pat,
                ty,
                expr,
                else_,
            } => {
                pat.collect_token_spans(out);
                if let Some((colon, ty)) = ty {
                    colon.collect_token_spans(out);
                    ty.collect_token_spans(out);
                }
                expr.collect_token_spans(out);
                else_.collect_token_spans(out);
            }
            StmtKind::Item(tokens) => tokens.collect_token_spans(out),
            StmtKind::Empty => {}
        }
    }
}

#[cfg(feature = "expr")]
impl TokenSpans for crate::expr::Stmt {
    fn collect_token_spans(&self, out: &mut Vec<Span>) {
        for attr in &self.attrs {
            quote::ToTokens::to_token_stream(attr).collect_token_spans(out);
        }
        self.kind.collect_token_spans(out);
        if self.semi {
            self.span.collect_token_spans(out);
        }
    }
}

#[cfg(feature = "expr")]
impl TokenSpans for crate::expr::Block {
    fn collect_token_spans(&self, out: &mut Vec<Span>) {
        self.span.collect_token_spans(out);
        self.stmts.collect_token_spans(out);
    }
}

#[cfg(feature = "expr")]
impl TokenSpans for crate::expr::StructField {
    fn collect_token_spans(&self, out: &mut Vec<Span>) {
        self.span.collect_token_spans(out);
        for attr in &self.attrs {
            quote::ToTokens::to_token_stream(attr).collect_token_spans(out);
        }
        self.member.collect_token_spans(out);
        self.colon.collect_token_spans(out);
        self.expr.collect_token_spans(out);
    }
}

#[cfg(feature = "expr")]
impl TokenSpans for crate::expr::MatchArm {
    fn collect_token_spans(&self, out: &mut Vec<Span>) {
        self.span.collect_token_spans(out);
        self.pat.collect_token_spans(out);
        self.guard_span.collect_token_spans(out);
        self.guard.collect_token_spans(out);
        self.body.collect_token_spans(out);
        self.comma.collect_token_spans(out);
    }
}

#[cfg(feature = "expr")]
impl TokenSpans for crate::expr::Expr {
    fn collect_token_spans(&self, out: &mut Vec<Span>) {
        use crate::expr::Expr;
        match self {
            Expr::Attributed { attrs, expr } => {
                for attr in attrs {
                    quote::ToTokens::to_token_stream(attr).collect_token_spans(out);
                }
                expr.collect_token_spans(out);
            }
            Expr::Opaque(tokens) => tokens.collect_token_spans(out),
            Expr::Lit(lit) => lit.collect_token_spans(out),
            Expr::Path(path) => path.collect_token_spans(out),
            Expr::Macro {
                path, bang, args, ..
            } => {
                path.collect_token_spans(out);
                bang.collect_token_spans(out);
                args.collect_token_spans(out);
            }
            Expr::Unary { span, expr, .. } => {
                span.collect_token_spans(out);
                expr.collect_token_spans(out);
            }
            Expr::Yield { span, expr } => {
                span.collect_token_spans(out);
                if let Some(expr) = expr {
                    expr.collect_token_spans(out);
                }
            }
            Expr::ConstBlock { span, block } => {
                span.collect_token_spans(out);
                block.collect_token_spans(out);
            }
            Expr::Binary {
                span, left, right, ..
            }
            | Expr::Assign {
                span, left, right, ..
            } => {
                span.collect_token_spans(out);
                left.collect_token_spans(out);
                right.collect_token_spans(out);
            }
            Expr::Cast { span, expr, ty } => {
                span.collect_token_spans(out);
                expr.collect_token_spans(out);
                ty.collect_token_spans(out);
            }
            Expr::Range {
                start, span, end, ..
            } => {
                start.collect_token_spans(out);
                span.collect_token_spans(out);
                end.collect_token_spans(out);
            }
            Expr::Call { func, paren, args } => {
                func.collect_token_spans(out);
                paren.collect_token_spans(out);
                args.collect_token_spans(out);
            }
            Expr::MethodCall {
                recv,
                dot,
                method,
                turbofish,
                args,
            } => {
                recv.collect_token_spans(out);
                dot.collect_token_spans(out);
                method.collect_token_spans(out);
                turbofish.collect_token_spans(out);
                args.collect_token_spans(out);
            }
            Expr::Field { base, dot, member } => {
                base.collect_token_spans(out);
                dot.collect_token_spans(out);
                member.collect_token_spans(out);
            }
            Expr::Index {
                base,
                bracket,
                index,
            } => {
                base.collect_token_spans(out);
                bracket.collect_token_spans(out);
                index.collect_token_spans(out);
            }
            Expr::Try { expr, span } | Expr::Await { expr, span } => {
                expr.collect_token_spans(out);
                span.collect_token_spans(out);
            }
            Expr::Borrow { span, expr, .. } | Expr::RawAddr { span, expr, .. } => {
                span.collect_token_spans(out);
                expr.collect_token_spans(out);
            }
            Expr::Infer { span } | Expr::Paren { span, .. } => span.collect_token_spans(out),
            Expr::Group { span, expr } => {
                span.collect_token_spans(out);
                expr.collect_token_spans(out);
            }
            Expr::Tuple { span, elems } | Expr::Array { span, elems } => {
                span.collect_token_spans(out);
                elems.collect_token_spans(out);
            }
            Expr::Repeat { span, elem, len } => {
                span.collect_token_spans(out);
                elem.collect_token_spans(out);
                len.collect_token_spans(out);
            }
            Expr::Struct {
                path,
                brace,
                fields,
                dot2,
                rest,
            } => {
                path.collect_token_spans(out);
                brace.collect_token_spans(out);
                fields.collect_token_spans(out);
                dot2.collect_token_spans(out);
                rest.collect_token_spans(out);
            }
            Expr::Block(block) => block.collect_token_spans(out),
            Expr::Closure {
                span,
                binder,
                async_span,
                move_span,
                params,
                output,
                body,
            } => {
                span.collect_token_spans(out);
                binder.collect_token_spans(out);
                async_span.collect_token_spans(out);
                move_span.collect_token_spans(out);
                for param in params {
                    for attr in &param.attrs {
                        quote::ToTokens::to_token_stream(attr).collect_token_spans(out);
                    }
                    param.pat.collect_token_spans(out);
                    if let Some((colon, ty)) = &param.ty {
                        colon.collect_token_spans(out);
                        ty.collect_token_spans(out);
                    }
                }
                output.collect_token_spans(out);
                body.collect_token_spans(out);
            }
            Expr::If {
                span,
                cond,
                then,
                else_,
            } => {
                span.collect_token_spans(out);
                cond.collect_token_spans(out);
                then.collect_token_spans(out);
                else_.collect_token_spans(out);
            }
            Expr::Match { span, expr, arms } => {
                span.collect_token_spans(out);
                expr.collect_token_spans(out);
                arms.collect_token_spans(out);
            }
            Expr::Loop { span, label, body }
            | Expr::While {
                span, label, body, ..
            } => {
                span.collect_token_spans(out);
                label.collect_token_spans(out);
                body.collect_token_spans(out);
            }
            Expr::For {
                span,
                label,
                pat,
                expr,
                body,
            } => {
                span.collect_token_spans(out);
                label.collect_token_spans(out);
                pat.collect_token_spans(out);
                expr.collect_token_spans(out);
                body.collect_token_spans(out);
            }
            Expr::Return { span, expr } | Expr::Break { span, expr, .. } => {
                span.collect_token_spans(out);
                expr.collect_token_spans(out);
            }
            Expr::Become { span, expr } => {
                span.collect_token_spans(out);
                expr.collect_token_spans(out);
            }
            Expr::Continue { span, label } => {
                span.collect_token_spans(out);
                label.collect_token_spans(out);
            }
            Expr::Labeled { label, expr } => {
                label.collect_token_spans(out);
                expr.collect_token_spans(out);
            }
            Expr::Async {
                span,
                move_span,
                expr,
            } => {
                span.collect_token_spans(out);
                move_span.collect_token_spans(out);
                expr.collect_token_spans(out);
            }
            Expr::TryBlock { span, expr } | Expr::Unsafe { span, expr } => {
                span.collect_token_spans(out);
                expr.collect_token_spans(out);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{SpanError, TokenStream, TokenTree};

    fn spans(text: &str) -> Vec<Span> {
        text.parse::<TokenStream>()
            .unwrap()
            .into_iter()
            .map(|tt| tt.span())
            .collect()
    }

    #[test]
    fn feature_probe_matches_debug_key() {
        let key = debug_span_key(Span::call_site());
        assert_eq!(locations_available(), key.contains("bytes("));
        assert_eq!(key, format!("{:?}", Span::call_site()));
    }

    #[test]
    fn source_text_is_only_available_with_locations() {
        let id = spans("needle")[0];
        assert_eq!(span_source_text(id).is_some(), locations_available());
        if locations_available() {
            assert_eq!(span_source_text(id).as_deref(), Some("needle"));
            assert_eq!(token_span_key(id), format!("{:?}|needle", id));
        } else {
            assert_eq!(token_span_key(id), debug_span_key(id));
        }
    }

    #[test]
    fn exact_mode_distinguishes_distinct_tokens_when_locations_exist() {
        let two = spans("dup dup");
        assert_eq!(two.len(), 2);
        assert!(same_span_with(two[0], two[0], true));
        assert_eq!(
            same_span_with(two[0], two[1], true),
            !locations_available(),
            "identical text at different offsets must not compare equal when locations are on"
        );
        // The historical path only compares the debug key.
        assert_eq!(
            same_span_with(two[0], two[1], false),
            debug_span_key(two[0]) == debug_span_key(two[1])
        );

        let error = SpanError::new(two[1], "second token");
        assert!(same_span_with(error.span, two[1], true));
        assert!(!same_span_with(error.span, two[0], true) || !locations_available());

        // Group delimiters and their contents keep their own exact spans.
        let group: TokenTree = "(a)"
            .parse::<TokenStream>()
            .unwrap()
            .into_iter()
            .next()
            .unwrap();
        let TokenTree::Group(g) = group else {
            panic!("expected a group");
        };
        let inner = g.stream().into_iter().next().unwrap().span();
        if locations_available() {
            assert!(!same_span_with(g.span(), inner, true));
        }
    }

    #[cfg(feature = "types")]
    fn spans_with_text(tokens: &TokenStream, text: &str) -> Vec<Span> {
        let mut out = Vec::new();
        for tt in tokens.clone() {
            match tt {
                TokenTree::Group(g) => out.extend(spans_with_text(&g.stream(), text)),
                other if other.to_string() == text => out.push(other.span()),
                _ => {}
            }
        }
        out
    }

    #[cfg(feature = "types")]
    fn has_span(haystack: &[Span], needle: Span) -> bool {
        haystack
            .iter()
            .any(|span| crate::error::same_span(*span, needle))
    }

    #[cfg(feature = "types")]
    #[test]
    fn token_spans_reach_nested_type_arguments() {
        let src: TokenStream = "Option<Vec<u8>>".parse().unwrap();
        let ty = crate::ty::parse_type(src.clone()).unwrap();
        let spans = token_spans(&ty);
        assert!(spans.len() >= 3, "{spans:?}");
        for name in ["Option", "Vec", "u8"] {
            let expected = spans_with_text(&src, name).into_iter().next().unwrap();
            assert!(has_span(&spans, expected), "missing {name} span");
        }
        assert!(has_span(&spans, ty.span()));
        if locations_available() {
            // The three identifiers are three different tokens, not one
            // node-level span repeated.
            let a = spans_with_text(&src, "Option")[0];
            let b = spans_with_text(&src, "Vec")[0];
            assert!(!crate::error::same_span(a, b));
        }

        let array_src: TokenStream = "[u8; N]".parse().unwrap();
        let array = crate::ty::parse_type(array_src.clone()).unwrap();
        let array_spans = token_spans(&array);
        for name in ["u8", "N"] {
            let expected = spans_with_text(&array_src, name)
                .into_iter()
                .next()
                .unwrap();
            assert!(has_span(&array_spans, expected), "missing {name} span");
        }
    }

    #[cfg(feature = "expr")]
    #[test]
    fn token_spans_reach_expression_operators_and_nested_fields() {
        let src: TokenStream = "a + b.c".parse().unwrap();
        let expr = crate::expr::parse_expr(src.clone()).unwrap();
        let spans = token_spans(&expr);
        for name in ["a", "+", "b", ".", "c"] {
            let expected = spans_with_text(&src, name).into_iter().next().unwrap();
            assert!(has_span(&spans, expected), "missing {name} span");
        }
        assert!(has_span(&spans, expr.span()));
    }

    #[cfg(feature = "expr")]
    #[test]
    fn token_spans_reach_macro_bangs_and_group_contents() {
        let src: TokenStream = "concat!(\"a\", \"b\")".parse().unwrap();
        let expr = crate::expr::parse_expr(src.clone()).unwrap();
        let spans = token_spans(&expr);
        for name in ["concat", "!", "\"a\"", "\"b\""] {
            let expected = spans_with_text(&src, name).into_iter().next().unwrap();
            assert!(has_span(&spans, expected), "missing {name} span");
        }

        let quoted = quote::quote! { alpha + 1 };
        let from_tokens = spans_from_tokens(&quoted);
        let direct = token_spans(&quoted);
        assert!(!from_tokens.is_empty());
        assert_eq!(from_tokens.len(), direct.len());
        assert!(from_tokens
            .iter()
            .zip(&direct)
            .all(|(a, b)| crate::error::same_span(*a, *b)));
    }
}
