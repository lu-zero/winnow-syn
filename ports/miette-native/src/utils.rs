use crate::diagnostic::{DiagnosticConcreteArgs, DiagnosticDef};
use crate::forward::WhichFn;
use crate::tokens::Member;
use proc_macro2::{Ident, TokenStream};
use quote::{format_ident, quote};
use std::collections::HashSet;
use winnow_syn::derive::{Field, Fields};

/// The first field with a `#[name]` attribute, in any form.
pub(crate) fn find_field<'a>(fields: &'a Fields, name: &str) -> Option<(Member, &'a Field)> {
    fields
        .iter()
        .enumerate()
        .find(|(_, field)| field.attrs.iter().any(|attr| attr.path() == name))
        .map(|(i, field)| (Member::of(i, field), field))
}

pub(crate) fn gen_all_variants_with(
    variants: &[DiagnosticDef],
    which_fn: WhichFn,
    mut f: impl FnMut(&Ident, &Fields, &DiagnosticConcreteArgs) -> Option<TokenStream>,
) -> Option<TokenStream> {
    let pairs = variants
        .iter()
        .filter_map(|def| {
            def.args
                .forward_or_override_enum(&def.ident, which_fn, |concrete| {
                    f(&def.ident, &def.fields, concrete)
                })
        })
        .collect::<Vec<_>>();
    if pairs.is_empty() {
        return None;
    }
    let signature = which_fn.signature();
    let catchall = which_fn.catchall_arm();
    Some(quote! {
        #signature {
            #[allow(unused_variables, deprecated)]
            match self {
                #(#pairs)*
                #catchall
            }
        }
    })
}

pub(crate) fn gen_unused_pat(fields: &Fields) -> TokenStream {
    match fields {
        Fields::Named(_) => quote! { { .. } },
        Fields::Unnamed(_) => quote! { ( .. ) },
        Fields::Unit => quote! {},
    }
}

/// Goes in the slot `let Self #pat = self;` or `match self { Self #pat => ... }`.
fn gen_fields_pat(fields: &Fields) -> TokenStream {
    let member_idents = fields.iter().enumerate().map(|(i, field)| {
        field
            .ident
            .clone()
            .unwrap_or_else(|| format_ident!("_{}", i))
    });
    match fields {
        Fields::Named(_) => quote! {
            { #(#member_idents),* }
        },
        Fields::Unnamed(_) => quote! {
            ( #(#member_idents),* )
        },
        Fields::Unit => quote! {},
    }
}

/// The pattern that binds every field, and the fields a format string can name.
pub(crate) fn display_pat_members(fields: &Fields) -> (TokenStream, HashSet<Member>) {
    let members = fields
        .iter()
        .enumerate()
        .map(|(i, field)| Member::of(i, field));
    (gen_fields_pat(fields), members.collect())
}
