use proc_macro2::{Ident, TokenStream};
use quote::{quote, ToTokens};
use std::collections::btree_map::Entry;
use std::collections::{BTreeMap as Map, BTreeSet as Set};
use winnow_syn::generics::{GenericParam, Generics};
use winnow_syn::ty::Type;

pub struct ParamsInScope<'a> {
    names: Set<&'a Ident>,
}

impl<'a> ParamsInScope<'a> {
    pub fn new(generics: &'a Generics) -> Self {
        ParamsInScope {
            names: generics
                .params
                .iter()
                .filter_map(|param| match param {
                    GenericParam::Type { ident, .. } => Some(ident),
                    _ => None,
                })
                .collect(),
        }
    }

    pub fn intersects(&self, ty: &Type) -> bool {
        let mut found = false;
        crawl(self, ty, &mut found);
        found
    }
}

/// Only paths are crawled, as in thiserror: a parameter behind a reference or
/// in a tuple is not seen.
fn crawl(in_scope: &ParamsInScope, ty: &Type, found: &mut bool) {
    let segments = match ty {
        Type::Path(path) => {
            let front = &path.segments[0];
            if front.args.is_empty() && in_scope.names.contains(&front.ident) {
                *found = true;
            }
            &path.segments
        }
        Type::Qualified {
            qself,
            trait_path,
            assoc,
            ..
        } => {
            crawl(in_scope, qself, found);
            for segment in trait_path.iter().flat_map(|path| &path.segments) {
                crawl_args(in_scope, &segment.args, found);
            }
            &assoc.segments
        }
        _ => return,
    };
    for segment in segments {
        crawl_args(in_scope, &segment.args, found);
    }
}

fn crawl_args(in_scope: &ParamsInScope, args: &[Type], found: &mut bool) {
    for arg in args {
        if !matches!(arg, Type::Lifetime(_) | Type::AssocBinding { .. }) {
            crawl(in_scope, arg, found);
        }
    }
}

pub struct InferredBounds {
    bounds: Map<String, (Set<String>, Vec<TokenStream>)>,
    order: Vec<TokenStream>,
}

impl InferredBounds {
    pub fn new() -> Self {
        InferredBounds {
            bounds: Map::new(),
            order: Vec::new(),
        }
    }

    pub fn insert(&mut self, ty: impl ToTokens, bound: impl ToTokens) {
        let ty = ty.to_token_stream();
        let bound = bound.to_token_stream();
        let entry = self.bounds.entry(ty.to_string());
        if let Entry::Vacant(_) = entry {
            self.order.push(ty);
        }
        let (set, tokens) = entry.or_default();
        if set.insert(bound.to_string()) {
            tokens.push(bound);
        }
    }

    /// `where_clause` is the type's own, from `generics_for_impl`.
    pub fn augment_where_clause(&self, where_clause: &TokenStream) -> TokenStream {
        let predicates = self.order.iter().map(|ty| {
            let (_set, bounds) = &self.bounds[&ty.to_string()];
            quote!(#ty: #(#bounds)+*)
        });
        if self.order.is_empty() {
            where_clause.clone()
        } else if where_clause.is_empty() {
            quote!(where #(#predicates,)*)
        } else {
            quote!(#where_clause, #(#predicates,)*)
        }
    }
}
