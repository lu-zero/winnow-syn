use crate::diagnostic::{DiagnosticConcreteArgs, DiagnosticDef};
use crate::forward::WhichFn;
use crate::tokens::Member;
use crate::utils::{display_pat_members, find_field, gen_all_variants_with};
use proc_macro2::TokenStream;
use quote::quote;
use winnow_syn::derive::Fields;

pub struct DiagnosticSource(Member);

impl DiagnosticSource {
    pub(crate) fn from_fields(fields: &Fields) -> Option<Self> {
        find_field(fields, "diagnostic_source").map(|(member, _)| DiagnosticSource(member))
    }

    pub(crate) fn gen_enum(variants: &[DiagnosticDef]) -> Option<TokenStream> {
        gen_all_variants_with(
            variants,
            WhichFn::DiagnosticSource,
            |ident,
             fields,
             DiagnosticConcreteArgs {
                 diagnostic_source, ..
             }| {
                let (display_pat, _display_members) = display_pat_members(fields);
                diagnostic_source.as_ref().map(|diagnostic_source| {
                    let rel = diagnostic_source.0.binding();
                    quote! {
                        Self::#ident #display_pat => {
                            std::option::Option::Some(std::borrow::Borrow::borrow(#rel))
                        }
                    }
                })
            },
        )
    }

    pub(crate) fn gen_struct(&self) -> Option<TokenStream> {
        let rel = &self.0;
        Some(quote! {
            fn diagnostic_source<'a>(&'a self) -> std::option::Option<&'a dyn miette::Diagnostic> {
                std::option::Option::Some(std::borrow::Borrow::borrow(&self.#rel))
            }
        })
    }
}
