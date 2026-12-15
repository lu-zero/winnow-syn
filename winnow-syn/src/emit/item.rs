//! Rendering of items.

use super::*;
use crate::derive::{Data, DeriveInput, Fields};
use crate::item::{
    FnArg, FnBody, FnItem, ForeignItem, ForeignItemKind, Item, ItemKind, MacroItem, ModContent,
    Receiver, Safety, Signature, StaticItem, TypeItem, UseKind, UsePath, UseTree,
};
use proc_macro2::Group;

/// An item back to tokens.  Keywords that the AST does not keep a span for get the item's span.
pub fn item_tokens(item: &Item) -> TokenStream {
    let attrs = &item.attrs;
    let vis = &item.vis;
    let defaultness = item.defaultness.map(|span| Ident::new("default", span));
    let body = kind_tokens(&item.kind, item.span);
    quote! { #(#attrs)* #vis #defaultness #body }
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
        tokens.extend(item_tokens(self));
    }
}

fn kind_tokens(kind: &ItemKind, span: Span) -> TokenStream {
    let kw = |word: &str| Ident::new(word, span);
    match kind {
        ItemKind::Use(tree) => {
            let (use_kw, tree) = (kw("use"), use_tree_tokens(tree));
            quote! { #use_kw #tree ; }
        }
        ItemKind::Mod(m) => {
            let (mod_kw, ident) = (kw("mod"), &m.ident);
            match &m.content {
                ModContent::Inline(items) => {
                    let items = items.iter().map(item_tokens);
                    quote! { #mod_kw #ident { #(#items)* } }
                }
                ModContent::File => quote! { #mod_kw #ident ; },
            }
        }
        ItemKind::ExternCrate(e) => {
            let (extern_kw, crate_kw, ident) = (kw("extern"), kw("crate"), &e.ident);
            let rename = e.rename.as_ref().map(|rename| quote! { as #rename });
            quote! { #extern_kw #crate_kw #ident #rename ; }
        }
        ItemKind::ForeignMod(m) => {
            let unsafety = m.unsafety.map(|span| Ident::new("unsafe", span));
            let (extern_kw, abi) = (kw("extern"), &m.abi);
            let items = m.items.iter().map(foreign_item_tokens);
            quote! { #unsafety #extern_kw #abi { #(#items)* } }
        }
        ItemKind::Fn(f) => fn_tokens(f),
        ItemKind::Trait(t) => {
            let unsafety = t.unsafety.map(|span| Ident::new("unsafe", span));
            let auto = t.auto.map(|span| Ident::new("auto", span));
            let (trait_kw, ident) = (kw("trait"), &t.ident);
            let (params, where_clause) = generics_tokens(&t.generics);
            let supertraits = (!t.supertraits.is_empty()).then(|| {
                let bounds = t.supertraits.iter().map(type_tokens);
                quote! { : #(#bounds)+* }
            });
            let items = t.items.iter().map(item_tokens);
            quote! { #unsafety #auto #trait_kw #ident #params #supertraits #where_clause { #(#items)* } }
        }
        ItemKind::TraitAlias(t) => {
            let (trait_kw, ident) = (kw("trait"), &t.ident);
            let (params, where_clause) = generics_tokens(&t.generics);
            let bounds = t.bounds.iter().map(type_tokens);
            quote! { #trait_kw #ident #params = #(#bounds)+* #where_clause ; }
        }
        ItemKind::Impl(i) => {
            let unsafety = i.unsafety.map(|span| Ident::new("unsafe", span));
            let impl_kw = kw("impl");
            let (params, where_clause) = generics_tokens(&i.generics);
            let trait_ = i.trait_.as_ref().map(|trait_| {
                let negative = i.negative.map(|span| punct_tokens('!', span));
                let (trait_, for_kw) = (type_tokens(trait_), kw("for"));
                quote! { #negative #trait_ #for_kw }
            });
            let self_ty = type_tokens(&i.self_ty);
            let items = i.items.iter().map(item_tokens);
            quote! { #unsafety #impl_kw #params #trait_ #self_ty #where_clause { #(#items)* } }
        }
        ItemKind::Type(t) => type_item_tokens(t, span),
        ItemKind::Const(c) => {
            let (const_kw, ident, ty) = (kw("const"), &c.ident, type_tokens(&c.ty));
            let expr = c.expr.as_ref().map(|expr| quote! { = #expr });
            quote! { #const_kw #ident : #ty #expr ; }
        }
        ItemKind::Static(s) => static_tokens(s, span),
        ItemKind::Macro(m) => macro_tokens(m),
        ItemKind::Macro2(m) => {
            let (macro_kw, ident, args, body) = (kw("macro"), &m.ident, &m.args, &m.body);
            quote! { #macro_kw #ident #args #body }
        }
        ItemKind::Derive(input) => derive_tokens(input),
        ItemKind::Verbatim(tokens) => tokens.clone(),
    }
}

fn use_tree_tokens(tree: &UseTree) -> TokenStream {
    let span = tree.span;
    // `path::`, or `::` alone, before a glob, a group or `self`.
    let prefix = |path: &UsePath| {
        let colon = path.leading_colon.then(|| quote! { :: });
        let segments = &path.segments;
        quote! { #colon #(#segments ::)* }
    };
    match &tree.kind {
        UseKind::Path(path) => use_path_tokens(path),
        UseKind::Glob(path) => {
            let (prefix, star) = (prefix(path), punct_tokens('*', span));
            quote! { #prefix #star }
        }
        UseKind::Rename { path, alias } => {
            let path = use_path_tokens(path);
            quote! { #path as #alias }
        }
        UseKind::SelfAlias { path, alias } => {
            let (prefix, self_kw) = (prefix(path), Ident::new("self", span));
            let alias = alias.as_ref().map(|alias| quote! { as #alias });
            quote! { #prefix #self_kw #alias }
        }
        UseKind::Group { path, trees } => {
            let prefix = prefix(path);
            let trees = trees.iter().map(use_tree_tokens);
            quote! { #prefix { #(#trees),* } }
        }
    }
}

fn use_path_tokens(path: &UsePath) -> TokenStream {
    let colon = path.leading_colon.then(|| quote! { :: });
    let segments = &path.segments;
    quote! { #colon #(#segments)::* }
}

fn foreign_item_tokens(item: &ForeignItem) -> TokenStream {
    let attrs = &item.attrs;
    let vis = &item.vis;
    let body = match &item.kind {
        ForeignItemKind::Fn(f) => fn_tokens(f),
        ForeignItemKind::Static(s) => static_tokens(s, item.span),
        ForeignItemKind::Type(t) => type_item_tokens(t, item.span),
        ForeignItemKind::Macro(m) => macro_tokens(m),
        ForeignItemKind::Verbatim(tokens) => tokens.clone(),
    };
    quote! { #(#attrs)* #vis #body }
}

fn fn_tokens(f: &FnItem) -> TokenStream {
    let sig = signature_tokens(&f.sig, f.span);
    match &f.body {
        FnBody::Block(group) => quote! { #sig #group },
        FnBody::Semicolon => quote! { #sig ; },
    }
}

fn signature_tokens(sig: &Signature, span: Span) -> TokenStream {
    let constness = sig.constness.map(|span| Ident::new("const", span));
    let asyncness = sig.asyncness.map(|span| Ident::new("async", span));
    let safety = sig.safety.map(safety_kw);
    let abi = sig.abi.as_ref().map(|abi| {
        let (extern_kw, name) = (Ident::new("extern", abi.span), &abi.name);
        quote! { #extern_kw #name }
    });
    let (fn_kw, ident) = (Ident::new("fn", span), &sig.ident);
    let (params, where_clause) = generics_tokens(&sig.generics);
    let mut inputs: Vec<TokenStream> = sig
        .inputs
        .iter()
        .map(|arg| match arg {
            FnArg::Receiver(r) => r.to_token_stream(),
            FnArg::Typed(arg) => {
                let (attrs, pat, ty) = (&arg.attrs, &arg.pat_tokens, type_tokens(&arg.ty));
                quote! { #(#attrs)* #pat : #ty }
            }
        })
        .collect();
    if let Some(variadic) = &sig.variadic {
        let attrs = &variadic.attrs;
        let dots = (0..3).map(|_| {
            let mut p = Punct::new('.', Spacing::Joint);
            p.set_span(variadic.span);
            p
        });
        inputs.push(quote! { #(#attrs)* #(#dots)* });
    }
    let output = sig.output.as_ref().map(|ty| {
        let ty = type_tokens(ty);
        quote! { -> #ty }
    });
    quote! { #constness #asyncness #safety #abi #fn_kw #ident #params ( #(#inputs),* ) #output #where_clause }
}

fn type_item_tokens(t: &TypeItem, span: Span) -> TokenStream {
    let (type_kw, ident) = (Ident::new("type", span), &t.ident);
    let (params, where_clause) = generics_tokens(&t.generics);
    let bounds = (!t.bounds.is_empty()).then(|| {
        let bounds = t.bounds.iter().map(type_tokens);
        quote! { : #(#bounds)+* }
    });
    let ty = t.ty.as_ref().map(|ty| {
        let ty = type_tokens(ty);
        quote! { = #ty }
    });
    if t.late_where {
        quote! { #type_kw #ident #params #bounds #ty #where_clause ; }
    } else {
        quote! { #type_kw #ident #params #bounds #where_clause #ty ; }
    }
}

fn safety_kw(safety: Safety) -> Ident {
    match safety {
        Safety::Safe(span) => Ident::new("safe", span),
        Safety::Unsafe(span) => Ident::new("unsafe", span),
    }
}

fn static_tokens(s: &StaticItem, span: Span) -> TokenStream {
    let safety = s.safety.map(safety_kw);
    let static_kw = Ident::new("static", span);
    let mutability = s.mutability.map(|span| Ident::new("mut", span));
    let (ident, ty) = (&s.ident, type_tokens(&s.ty));
    let expr = s.expr.as_ref().map(|expr| quote! { = #expr });
    quote! { #safety #static_kw #mutability #ident : #ty #expr ; }
}

fn macro_tokens(m: &MacroItem) -> TokenStream {
    let path = super::path_tokens(&m.path);
    let bang = punct_tokens('!', m.bang);
    let ident = &m.ident;
    let mut group = Group::new(m.delimiter, m.args.clone());
    group.set_span(m.bang);
    let semi = m.semicolon.then(|| quote! { ; });
    quote! { #path #bang #ident #group #semi }
}

fn derive_tokens(input: &DeriveInput) -> TokenStream {
    let ident = &input.ident;
    let kw = |word: &str| Ident::new(word, input.span);
    let (params, where_clause) = generics_tokens(&input.generics);
    match &input.data {
        Data::Struct(fields) => {
            let struct_kw = kw("struct");
            match fields {
                Fields::Named(_) => {
                    let fields = fields_tokens(fields);
                    quote! { #struct_kw #ident #params #where_clause #fields }
                }
                _ => {
                    let fields = fields_tokens(fields);
                    quote! { #struct_kw #ident #params #fields #where_clause ; }
                }
            }
        }
        Data::Union(fields) => {
            let (union_kw, fields) = (kw("union"), fields_tokens(fields));
            quote! { #union_kw #ident #params #where_clause #fields }
        }
        Data::Enum(variants) => {
            let enum_kw = kw("enum");
            let variants = variants.iter().map(|v| {
                let (attrs, ident, fields) = (&v.attrs, &v.ident, fields_tokens(&v.fields));
                let discriminant = v.discriminant.as_ref().map(|d| quote! { = #d });
                quote! { #(#attrs)* #ident #fields #discriminant }
            });
            quote! { #enum_kw #ident #params #where_clause { #(#variants),* } }
        }
    }
}

fn fields_tokens(fields: &Fields) -> TokenStream {
    let field = |f: &crate::derive::Field| {
        let (attrs, vis, ty) = (&f.attrs, &f.vis, type_tokens(&f.ty));
        match &f.ident {
            Some(ident) => quote! { #(#attrs)* #vis #ident : #ty },
            None => quote! { #(#attrs)* #vis #ty },
        }
    };
    match fields {
        Fields::Named(named) => {
            let named = named.iter().map(field);
            quote! { { #(#named),* } }
        }
        Fields::Unnamed(unnamed) => {
            let unnamed = unnamed.iter().map(field);
            quote! { ( #(#unnamed),* ) }
        }
        Fields::Unit => TokenStream::new(),
    }
}

/// The parameter list with its bounds and defaults, and the `where` clause.
fn generics_tokens(g: &Generics) -> (TokenStream, TokenStream) {
    let lifetimes = lifetime_names(Some(g));
    let params = g.params.iter().map(|param| match param {
        GenericParam::Lifetime {
            attrs,
            ident,
            bounds,
        } => {
            let lifetime = lifetime_tokens(ident);
            let bounds = (!bounds.is_empty()).then(|| {
                let bounds = bounds.iter().map(|b| bound_tokens(b, &lifetimes));
                quote! { : #(#bounds)+* }
            });
            quote! { #(#attrs)* #lifetime #bounds }
        }
        GenericParam::Type {
            attrs,
            ident,
            bounds,
            default,
        } => {
            let bounds = (!bounds.is_empty()).then(|| {
                let bounds = bounds.iter().map(|b| bound_tokens(b, &lifetimes));
                quote! { : #(#bounds)+* }
            });
            let default = default.as_ref().map(|d| quote! { = #d });
            quote! { #(#attrs)* #ident #bounds #default }
        }
        GenericParam::Const {
            attrs,
            ident,
            ty,
            default,
        } => {
            let ty = type_tokens(ty);
            let default = default.as_ref().map(|d| quote! { = #d });
            quote! { #(#attrs)* const #ident : #ty #default }
        }
    });
    let params = if g.params.is_empty() {
        TokenStream::new()
    } else {
        quote! { < #(#params),* > }
    };
    let predicates: Vec<TokenStream> = g
        .where_clause
        .iter()
        .flat_map(|w| &w.predicates)
        .map(|p| where_predicate_tokens_with(p, &lifetimes))
        .collect();
    (params, where_clause_tokens(&predicates))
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
            (
                "fn f(_: impl Iterator<Item:>) {}",
                "fn f (_ : impl Iterator < Item : >) { }",
            ),
        ] {
            let item = crate::item::parse_item_stream(src.parse().unwrap()).unwrap();
            assert_eq!(item_tokens(&item).to_string(), want, "{src}");
        }
    }
}
