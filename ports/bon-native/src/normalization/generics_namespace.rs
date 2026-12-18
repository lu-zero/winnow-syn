use crate::util::prelude::*;
use proc_macro2::{Ident, TokenTree};
use std::collections::BTreeSet;
use winnow_syn::attrs::MetaKind;
use winnow_syn::visit::Visit;

#[derive(Debug, Default, Clone)]
pub(crate) struct GenericsNamespace {
    /// Set of identifiers referenced in the syntax node.
    pub(crate) idents: BTreeSet<String>,

    /// Set of lifetimes referenced in the syntax node.
    pub(crate) lifetimes: BTreeSet<String>,
}

impl<'ast> Visit<'ast> for GenericsNamespace {
    fn visit_ident(&mut self, ident: &'ast Ident) {
        self.idents.insert(ident.to_string());
    }

    fn visit_meta_list(&mut self, meta_list: &'ast winnow_syn::attrs::MetaItem) {
        winnow_syn::visit::visit_meta_list(self, meta_list);
        if let MetaKind::List(group) = &meta_list.kind {
            self.visit_token_stream(group.stream());
        }
    }

    fn visit_meta_name_value(&mut self, meta: &'ast winnow_syn::attrs::MetaItem) {
        winnow_syn::visit::visit_meta_name_value(self, meta);
        if let MetaKind::Value(value) = &meta.kind {
            self.visit_token_stream(value.tokens.clone());
        }
    }

    fn visit_lifetime(&mut self, lifetime: &'ast Ident) {
        self.lifetimes.insert(lifetime.to_string());
    }

    fn visit_item(&mut self, _item: &'ast winnow_syn::item::Item) {
        // Don't recurse into child items. They don't inherit the parent item's generics.
    }
}

impl GenericsNamespace {
    pub(crate) fn visit_winnow_item(&mut self, item: &winnow_syn::item::Item) {
        for attr in &item.attrs {
            self.visit_attribute(attr);
        }
        self.visit_item_kind(&item.kind);
    }

    pub(crate) fn visit_winnow_impl(&mut self, item: &winnow_syn::item::ImplItem) {
        Visit::visit_item_impl(self, item);
    }

    pub(crate) fn visit_derive_input(&mut self, item: &winnow_syn::derive::DeriveInput) {
        Visit::visit_derive_input(self, item);
    }

    pub(crate) fn unique_ident(&self, name: String) -> proc_macro2::Ident {
        let name = unique_name(&self.idents, name);
        proc_macro2::Ident::new(&name, Span::call_site())
    }

    pub(crate) fn unique_lifetime(&self, name: String) -> String {
        unique_name(&self.lifetimes, name)
    }

    pub(crate) fn visit_token_stream(&mut self, token_stream: TokenStream) {
        let mut tokens = token_stream.into_iter().peekable();
        while let Some(tt) = tokens.next() {
            match tt {
                TokenTree::Group(group) => {
                    self.visit_token_stream(group.stream());
                }
                TokenTree::Ident(ident) => {
                    self.visit_ident(&ident);
                }
                TokenTree::Punct(punct) => {
                    if punct.as_char() != '\'' {
                        continue;
                    }
                    if let Some(TokenTree::Ident(ident)) = tokens.peek() {
                        self.lifetimes.insert(ident.to_string());
                        tokens.next();
                    }
                }
                TokenTree::Literal(_) => {}
            }
        }
    }
}

/// Adds `_` suffix to the name to avoid conflicts with existing identifiers.
pub(crate) fn unique_name(taken: &BTreeSet<String>, mut ident: String) -> String {
    while taken.contains(&ident) {
        ident.push('_');
    }
    ident
}
