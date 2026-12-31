//! Rendering of items.

use super::*;
use crate::derive::{Data, DeriveInput, Fields};
use crate::item::{
    FnArg, FnBody, FnItem, ForeignItem, ForeignItemKind, Item, ItemKind, MacroItem, ModContent,
    Receiver, Safety, Signature, StaticItem, TypeItem, UseKind, UsePath, UseTree,
};
use proc_macro2::{Delimiter, Group};

/// An item back to tokens.  Keywords that the AST does not keep a span for get the item's span.
pub fn item_tokens(item: &Item) -> TokenStream {
    let mut out = TokenStream::new();
    item_tokens_into(item, &mut out);
    out
}

impl ToTokens for Receiver {
    fn to_tokens(&self, tokens: &mut TokenStream) {
        let attrs = &self.attrs;
        tokens.extend(quote! { #(#attrs)* });
        if let Some((ampersand, lifetime)) = &self.reference {
            tokens.extend(punct_tokens('&', *ampersand));
            if let Some(lifetime) = lifetime {
                tokens.extend(lifetime_tokens(lifetime));
            }
        }
        if let Some(mutability) = self.mutability {
            tokens.extend(std::iter::once(TokenTree::Ident(Ident::new(
                "mut", mutability,
            ))));
        }
        tokens.extend(std::iter::once(TokenTree::Ident(Ident::new(
            "self",
            self.self_span,
        ))));
        if let Some(ty) = &self.ty {
            tokens.extend(punct_tokens(':', self.self_span));
            tokens.extend(type_tokens(ty));
        }
    }
}

impl ToTokens for Item {
    fn to_tokens(&self, tokens: &mut TokenStream) {
        item_tokens_into(self, tokens);
    }
}

fn push_ident_at(out: &mut TokenStream, name: &str, span: Span) {
    out.extend(std::iter::once(TokenTree::Ident(Ident::new(name, span))));
}

fn push_ident_copy(out: &mut TokenStream, ident: &Ident) {
    out.extend(std::iter::once(TokenTree::Ident(ident.clone())));
}

fn push_group(out: &mut TokenStream, delimiter: Delimiter, inner: TokenStream) {
    out.extend(std::iter::once(TokenTree::Group(Group::new(
        delimiter, inner,
    ))));
}

fn item_tokens_into(item: &Item, out: &mut TokenStream) {
    for attr in &item.attrs {
        attr.to_tokens(out);
    }
    item.vis.to_tokens(out);
    if let Some(span) = item.defaultness {
        push_ident_at(out, "default", span);
    }
    kind_tokens_into(&item.kind, item.span, out);
}

fn kind_tokens_into(kind: &ItemKind, span: Span, out: &mut TokenStream) {
    match kind {
        ItemKind::Use(tree) => {
            push_ident_at(out, "use", span);
            use_tree_tokens_into(tree, out);
            push_punct(out, ';');
        }
        ItemKind::Mod(m) => {
            push_ident_at(out, "mod", span);
            push_ident_copy(out, &m.ident);
            match &m.content {
                ModContent::Inline(items) => {
                    let mut inner = TokenStream::new();
                    for item in items {
                        item_tokens_into(item, &mut inner);
                    }
                    push_group(out, Delimiter::Brace, inner);
                }
                ModContent::File => push_punct(out, ';'),
            }
        }
        ItemKind::ExternCrate(e) => {
            push_ident_at(out, "extern", span);
            push_ident_at(out, "crate", span);
            push_ident_copy(out, &e.ident);
            if let Some(rename) = &e.rename {
                push_ident(out, "as");
                push_ident_copy(out, rename);
            }
            push_punct(out, ';');
        }
        ItemKind::ForeignMod(m) => {
            if let Some(span) = m.unsafety {
                push_ident_at(out, "unsafe", span);
            }
            push_ident_at(out, "extern", span);
            if let Some(abi) = &m.abi {
                out.extend(std::iter::once(TokenTree::Literal(abi.clone())));
            }
            let mut inner = TokenStream::new();
            for item in &m.items {
                foreign_item_tokens_into(item, &mut inner);
            }
            push_group(out, Delimiter::Brace, inner);
        }
        ItemKind::Fn(f) => fn_tokens_into(f, out),
        ItemKind::Trait(t) => {
            if let Some(span) = t.unsafety {
                push_ident_at(out, "unsafe", span);
            }
            if let Some(span) = t.auto {
                push_ident_at(out, "auto", span);
            }
            push_ident_at(out, "trait", span);
            push_ident_copy(out, &t.ident);
            let mut where_clause = TokenStream::new();
            generics_into(&t.generics, out, &mut where_clause);
            if !t.supertraits.is_empty() {
                push_punct(out, ':');
                for (index, bound) in t.supertraits.iter().enumerate() {
                    if index > 0 {
                        push_punct(out, '+');
                    }
                    type_tokens_into(bound, out);
                }
            }
            out.extend(where_clause);
            let mut inner = TokenStream::new();
            for item in &t.items {
                item_tokens_into(item, &mut inner);
            }
            push_group(out, Delimiter::Brace, inner);
        }
        ItemKind::TraitAlias(t) => {
            push_ident_at(out, "trait", span);
            push_ident_copy(out, &t.ident);
            let mut where_clause = TokenStream::new();
            generics_into(&t.generics, out, &mut where_clause);
            push_punct(out, '=');
            for (index, bound) in t.bounds.iter().enumerate() {
                if index > 0 {
                    push_punct(out, '+');
                }
                type_tokens_into(bound, out);
            }
            out.extend(where_clause);
            push_punct(out, ';');
        }
        ItemKind::Impl(i) => {
            if let Some(span) = i.unsafety {
                push_ident_at(out, "unsafe", span);
            }
            push_ident_at(out, "impl", span);
            let mut where_clause = TokenStream::new();
            generics_into(&i.generics, out, &mut where_clause);
            if let Some(trait_) = &i.trait_ {
                if let Some(span) = i.negative {
                    push_punct_at(out, '!', span);
                }
                type_tokens_into(trait_, out);
                push_ident_at(out, "for", span);
            }
            type_tokens_into(&i.self_ty, out);
            out.extend(where_clause);
            let mut inner = TokenStream::new();
            for item in &i.items {
                item_tokens_into(item, &mut inner);
            }
            push_group(out, Delimiter::Brace, inner);
        }
        ItemKind::Type(t) => type_item_tokens_into(t, span, out),
        ItemKind::Const(c) => {
            push_ident_at(out, "const", span);
            push_ident_copy(out, &c.ident);
            push_punct(out, ':');
            type_tokens_into(&c.ty, out);
            if let Some(expr) = &c.expr {
                push_punct(out, '=');
                expr.to_tokens(out);
            }
            push_punct(out, ';');
        }
        ItemKind::Static(s) => static_tokens_into(s, span, out),
        ItemKind::Macro(m) => macro_tokens_into(m, out),
        ItemKind::Macro2(m) => {
            push_ident_at(out, "macro", span);
            push_ident_copy(out, &m.ident);
            out.extend(m.args.clone());
            out.extend(std::iter::once(TokenTree::Group(m.body.clone())));
        }
        ItemKind::Derive(input) => derive_tokens_into(input, out),
        ItemKind::Verbatim(tokens) => out.extend(tokens.clone()),
    }
}

fn use_tree_tokens_into(tree: &UseTree, out: &mut TokenStream) {
    let span = tree.span;
    // `path::`, or `::` alone, before a glob, a group or `self`.
    fn prefix(path: &UsePath, out: &mut TokenStream) {
        if path.leading_colon {
            push_colon_pair(out, Span::call_site());
        }
        for segment in &path.segments {
            push_ident_copy(out, segment);
            push_colon_pair(out, Span::call_site());
        }
    }
    match &tree.kind {
        UseKind::Path(path) => use_path_tokens_into(path, out),
        UseKind::Glob(path) => {
            prefix(path, out);
            push_punct_at(out, '*', span);
        }
        UseKind::Rename { path, alias } => {
            use_path_tokens_into(path, out);
            push_ident(out, "as");
            push_ident_copy(out, alias);
        }
        UseKind::SelfAlias { path, alias } => {
            prefix(path, out);
            push_ident_at(out, "self", span);
            if let Some(alias) = alias {
                push_ident(out, "as");
                push_ident_copy(out, alias);
            }
        }
        UseKind::Group { path, trees } => {
            prefix(path, out);
            let mut inner = TokenStream::new();
            for (index, tree) in trees.iter().enumerate() {
                if index > 0 {
                    push_punct(&mut inner, ',');
                }
                use_tree_tokens_into(tree, &mut inner);
            }
            push_group(out, Delimiter::Brace, inner);
        }
    }
}

fn use_path_tokens_into(path: &UsePath, out: &mut TokenStream) {
    if path.leading_colon {
        push_colon_pair(out, Span::call_site());
    }
    for (index, segment) in path.segments.iter().enumerate() {
        if index > 0 {
            push_colon_pair(out, Span::call_site());
        }
        push_ident_copy(out, segment);
    }
}

fn foreign_item_tokens_into(item: &ForeignItem, out: &mut TokenStream) {
    for attr in &item.attrs {
        attr.to_tokens(out);
    }
    out.extend(item.vis.clone());
    match &item.kind {
        ForeignItemKind::Fn(f) => fn_tokens_into(f, out),
        ForeignItemKind::Static(s) => static_tokens_into(s, item.span, out),
        ForeignItemKind::Type(t) => type_item_tokens_into(t, item.span, out),
        ForeignItemKind::Macro(m) => macro_tokens_into(m, out),
        ForeignItemKind::Verbatim(tokens) => out.extend(tokens.clone()),
    }
}

fn fn_tokens_into(f: &FnItem, out: &mut TokenStream) {
    signature_tokens_into(&f.sig, f.span, out);
    match &f.body {
        FnBody::Block(group) => out.extend(std::iter::once(TokenTree::Group(group.clone()))),
        FnBody::Semicolon => push_punct(out, ';'),
    }
}

fn signature_tokens_into(sig: &Signature, span: Span, out: &mut TokenStream) {
    if let Some(span) = sig.constness {
        push_ident_at(out, "const", span);
    }
    if let Some(span) = sig.asyncness {
        push_ident_at(out, "async", span);
    }
    if let Some(safety) = sig.safety {
        out.extend(std::iter::once(TokenTree::Ident(safety_kw(safety))));
    }
    if let Some(abi) = &sig.abi {
        push_ident_at(out, "extern", abi.span);
        if let Some(name) = &abi.name {
            out.extend(std::iter::once(TokenTree::Literal(name.clone())));
        }
    }
    push_ident_at(out, "fn", span);
    push_ident_copy(out, &sig.ident);
    let mut where_clause = TokenStream::new();
    generics_into(&sig.generics, out, &mut where_clause);
    let mut inputs = TokenStream::new();
    for (index, arg) in sig.inputs.iter().enumerate() {
        if index > 0 {
            push_punct(&mut inputs, ',');
        }
        match arg {
            FnArg::Receiver(r) => r.to_tokens(&mut inputs),
            FnArg::Typed(arg) => {
                for attr in &arg.attrs {
                    attr.to_tokens(&mut inputs);
                }
                inputs.extend(arg.pat_tokens.clone());
                push_punct(&mut inputs, ':');
                inputs.extend(arg.ty_tokens.clone());
            }
        }
    }
    if let Some(variadic) = &sig.variadic {
        if !sig.inputs.is_empty() {
            push_punct(&mut inputs, ',');
        }
        for attr in &variadic.attrs {
            attr.to_tokens(&mut inputs);
        }
        for _ in 0..3 {
            let mut p = Punct::new('.', Spacing::Joint);
            p.set_span(variadic.span);
            inputs.extend(std::iter::once(TokenTree::Punct(p)));
        }
    }
    push_group(out, Delimiter::Parenthesis, inputs);
    if let Some(ty) = &sig.output {
        push_rarrow(out);
        type_tokens_into(ty, out);
    }
    out.extend(where_clause);
}

fn type_item_tokens_into(t: &TypeItem, span: Span, out: &mut TokenStream) {
    push_ident_at(out, "type", span);
    push_ident_copy(out, &t.ident);
    let mut where_clause = TokenStream::new();
    generics_into(&t.generics, out, &mut where_clause);
    if !t.bounds.is_empty() {
        push_punct(out, ':');
        for (index, bound) in t.bounds.iter().enumerate() {
            if index > 0 {
                push_punct(out, '+');
            }
            type_tokens_into(bound, out);
        }
    }
    if t.late_where {
        if let Some(ty) = &t.ty {
            push_punct(out, '=');
            type_tokens_into(ty, out);
        }
        out.extend(where_clause);
    } else {
        out.extend(where_clause);
        if let Some(ty) = &t.ty {
            push_punct(out, '=');
            type_tokens_into(ty, out);
        }
    }
    push_punct(out, ';');
}

fn safety_kw(safety: Safety) -> Ident {
    match safety {
        Safety::Safe(span) => Ident::new("safe", span),
        Safety::Unsafe(span) => Ident::new("unsafe", span),
    }
}

fn static_tokens_into(s: &StaticItem, span: Span, out: &mut TokenStream) {
    if let Some(safety) = s.safety {
        out.extend(std::iter::once(TokenTree::Ident(safety_kw(safety))));
    }
    push_ident_at(out, "static", span);
    if let Some(span) = s.mutability {
        push_ident_at(out, "mut", span);
    }
    push_ident_copy(out, &s.ident);
    push_punct(out, ':');
    type_tokens_into(&s.ty, out);
    if let Some(expr) = &s.expr {
        push_punct(out, '=');
        expr.to_tokens(out);
    }
    push_punct(out, ';');
}

fn macro_tokens_into(m: &MacroItem, out: &mut TokenStream) {
    path_tokens_into(&m.path, out);
    push_punct_at(out, '!', m.bang);
    if let Some(ident) = &m.ident {
        push_ident_copy(out, ident);
    }
    let mut group = Group::new(m.delimiter, m.args.clone());
    group.set_span(m.bang);
    out.extend(std::iter::once(TokenTree::Group(group)));
    if m.semicolon {
        push_punct(out, ';');
    }
}

fn derive_tokens_into(input: &DeriveInput, out: &mut TokenStream) {
    let kw = |word: &str| Ident::new(word, input.span);
    match &input.data {
        Data::Struct(fields) => {
            out.extend(std::iter::once(TokenTree::Ident(kw("struct"))));
            push_ident_copy(out, &input.ident);
            let mut where_clause = TokenStream::new();
            generics_into(&input.generics, out, &mut where_clause);
            match fields {
                Fields::Named(_) => {
                    out.extend(where_clause);
                    fields_tokens_into(fields, out);
                }
                _ => {
                    fields_tokens_into(fields, out);
                    out.extend(where_clause);
                    push_punct(out, ';');
                }
            }
        }
        Data::Union(fields) => {
            out.extend(std::iter::once(TokenTree::Ident(kw("union"))));
            push_ident_copy(out, &input.ident);
            let mut where_clause = TokenStream::new();
            generics_into(&input.generics, out, &mut where_clause);
            out.extend(where_clause);
            fields_tokens_into(fields, out);
        }
        Data::Enum(variants) => {
            out.extend(std::iter::once(TokenTree::Ident(kw("enum"))));
            push_ident_copy(out, &input.ident);
            let mut where_clause = TokenStream::new();
            generics_into(&input.generics, out, &mut where_clause);
            out.extend(where_clause);
            let mut inner = TokenStream::new();
            for (index, v) in variants.iter().enumerate() {
                if index > 0 {
                    push_punct(&mut inner, ',');
                }
                for attr in &v.attrs {
                    attr.to_tokens(&mut inner);
                }
                push_ident_copy(&mut inner, &v.ident);
                fields_tokens_into(&v.fields, &mut inner);
                if let Some(discriminant) = &v.discriminant {
                    push_punct(&mut inner, '=');
                    discriminant.to_tokens(&mut inner);
                }
            }
            push_group(out, Delimiter::Brace, inner);
        }
    }
}

fn fields_tokens_into(fields: &Fields, out: &mut TokenStream) {
    fn field(f: &crate::derive::Field, out: &mut TokenStream) {
        for attr in &f.attrs {
            attr.to_tokens(out);
        }
        f.vis.to_tokens(out);
        if let Some(ident) = &f.ident {
            push_ident_copy(out, ident);
            push_punct(out, ':');
        }
        type_tokens_into(&f.ty, out);
    }
    match fields {
        Fields::Named(named) => {
            let mut inner = TokenStream::new();
            for (index, f) in named.iter().enumerate() {
                if index > 0 {
                    push_punct(&mut inner, ',');
                }
                field(f, &mut inner);
            }
            push_group(out, Delimiter::Brace, inner);
        }
        Fields::Unnamed(unnamed) => {
            let mut inner = TokenStream::new();
            for (index, f) in unnamed.iter().enumerate() {
                if index > 0 {
                    push_punct(&mut inner, ',');
                }
                field(f, &mut inner);
            }
            push_group(out, Delimiter::Parenthesis, inner);
        }
        Fields::Unit => {}
    }
}

fn param_bounds_into(bounds: &[Bound], out: &mut TokenStream) {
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

/// The parameter list with its bounds and defaults into `params`, and the
/// `where` clause into `where_clause`.
fn generics_into(g: &Generics, params: &mut TokenStream, where_clause: &mut TokenStream) {
    if !g.params.is_empty() {
        push_punct(params, '<');
        for (index, param) in g.params.iter().enumerate() {
            if index > 0 {
                push_punct(params, ',');
            }
            match param {
                GenericParam::Lifetime {
                    attrs,
                    ident,
                    bounds,
                } => {
                    for attr in attrs {
                        attr.to_tokens(params);
                    }
                    push_lifetime(params, ident);
                    param_bounds_into(bounds, params);
                }
                GenericParam::Type {
                    attrs,
                    ident,
                    bounds,
                    default,
                } => {
                    for attr in attrs {
                        attr.to_tokens(params);
                    }
                    push_ident_copy(params, ident);
                    param_bounds_into(bounds, params);
                    if let Some(default) = default {
                        push_punct(params, '=');
                        default.to_tokens(params);
                    }
                }
                GenericParam::Const {
                    attrs,
                    ident,
                    ty,
                    default,
                } => {
                    for attr in attrs {
                        attr.to_tokens(params);
                    }
                    push_ident(params, "const");
                    push_ident_copy(params, ident);
                    push_punct(params, ':');
                    type_tokens_into(ty, params);
                    if let Some(default) = default {
                        push_punct(params, '=');
                        default.to_tokens(params);
                    }
                }
            }
        }
        push_punct(params, '>');
    }
    if let Some(clause) = &g.where_clause {
        where_clause_into(&clause.predicates, where_clause);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn receivers_emit_their_parts() {
        let item = crate::item::parse_item_stream(
            "fn f(&'a mut self, self: Box<Self>) {}".parse().unwrap(),
        )
        .unwrap();
        let ItemKind::Fn(function) = item.kind else {
            panic!("expected a function")
        };
        let emitted: Vec<String> = function
            .sig
            .inputs
            .iter()
            .map(|arg| match arg {
                FnArg::Receiver(receiver) => receiver.to_token_stream().to_string(),
                _ => panic!("expected a receiver"),
            })
            .collect();
        assert_eq!(emitted, ["& 'a mut self", "self : Box < Self >"]);
    }

    #[test]
    fn items_are_emitted_as_written() {
        for src in [
            "pub (crate) unsafe extern \"C\" fn f < 'a , T : ? Sized + 'a = u8 > (# [cfg (x)] & 'a mut self , a : T , ...) -> u8 where T : Clone ;",
            "const fn g () { }",
            "unsafe extern \"C\" { safe_or_not ! { } static mut X : u8 ; }",
            "extern \"C\" { fn f (x : u8 , # [cfg (y)] ...) ; }",
            "macro_rules ! m { () => { } }",
            "m ! [a] ;",
            "type A < T > : Clone = T where T : Copy ;",
            "type A < T > where T : Copy = T ;",
            "struct S < T = u8 > (T) where T : Copy ;",
            "struct S < T > where T : Copy { a : T }",
            "enum E { A = 1 , B (u8) , C { x : u8 } }",
            "impl < T > ! Send for S < T > { }",
            "unsafe impl < # [may_dangle] 'a , # [may_dangle] T , # [cfg (x)] const N : usize > Drop for S < 'a , T , N > { }",
            "impl < F > S < F > where F : for < 'a > Fn (& 'a u8) { }",
            "unsafe auto trait T : A + B { }",
            "const X : u32 = A << B ;",
            "use :: a :: { self as b , c :: * , d } ;",
            "extern crate a as b ;",
            "mod m { fn f () { } }",
            "# [case (1 , \"x\")] fn f () { }",
            "enum E { # [error (\"{0}\")] A (u8) }",
            "pub trait A < T > = Iterator < Item = T > + Send where T : Clone ;",
            "trait A = ;",
            "pub macro m ($ x : expr) { $ x }",
            "macro m { ($ x : expr) => { $ x } , () => { } }",
            "unsafe extern \"C\" { pub safe fn f () ; unsafe fn g () ; safe static mut X : u8 ; unsafe static Y : u8 ; }",
            "default unsafe impl < X > T for X { pub default fn f () { } default const C : u8 = 1 ; default type A = u8 ; }",
        ] {
            let item = crate::item::parse_item_stream(src.parse().unwrap()).unwrap();
            assert!(!format!("{item:?}").contains("Verbatim(TokenStream ["), "{src}: {item:?}");
            let want = src.parse::<TokenStream>().unwrap().to_string();
            assert_eq!(item_tokens(&item).to_string(), want, "{src}");
        }
        for bad in [
            "unsafe trait A = Clone;",
            "macro m[$x:expr] {}",
            "default struct S;",
            "default static S: u8 = 1;",
            "default unsafe trait T {}",
        ] {
            assert!(
                crate::item::parse_item_stream(bad.parse().unwrap()).is_err(),
                "{bad}"
            );
        }
    }

    /// rustc accepts an empty bound list after any `:`; like syn, the `:` is left out where it means nothing.
    #[test]
    fn empty_bound_lists() {
        for (src, want) in [
            (
                "impl<C> D<C> where C:, {}",
                "impl < C > D < C > where C : { }",
            ),
            (
                "fn g<'a:, T:>() where 'a:, for<'b> T:, T: {}",
                "fn g < 'a , T > () where 'a : , for < 'b > T : , T : { }",
            ),
            ("trait A: { type X: ; }", "trait A { type X ; }"),
            // Fn-arg types emit their retained tokens verbatim, joint spacing included.
            (
                "fn f(_: impl Iterator<Item:>) {}",
                "fn f (_ : impl Iterator < Item :>) { }",
            ),
        ] {
            let item = crate::item::parse_item_stream(src.parse().unwrap()).unwrap();
            assert_eq!(item_tokens(&item).to_string(), want, "{src}");
        }
    }
}
