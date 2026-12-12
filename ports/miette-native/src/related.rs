use crate::diagnostic::{DiagnosticConcreteArgs, DiagnosticDef};
use crate::forward::WhichFn;
use crate::tokens::Member;
use crate::utils::{display_pat_members, find_field, gen_all_variants_with};
use proc_macro2::TokenStream;
use quote::quote;
use winnow_syn::derive::Fields;

pub struct Related(Member);

impl Related {
    pub(crate) fn from_fields(fields: &Fields) -> Option<Self> {
        find_field(fields, "related").map(|(member, _)| Related(member))
    }

    pub(crate) fn gen_enum(variants: &[DiagnosticDef]) -> Option<TokenStream> {
        gen_all_variants_with(
            variants,
            WhichFn::Related,
            |ident, fields, DiagnosticConcreteArgs { related, .. }| {
                let (display_pat, _display_members) = display_pat_members(fields);
                related.as_ref().map(|related| {
                    let rel = related.0.binding();
                    quote! {
                        Self::#ident #display_pat => {
                            std::option::Option::Some(std::boxed::Box::new(
                                #rel.iter().map(|x| -> &(dyn miette::Diagnostic) { &*x })
                            ))
                        }
                    }
                })
            },
        )
    }

    pub(crate) fn gen_struct(&self) -> Option<TokenStream> {
        let rel = &self.0;
        Some(quote! {
            fn related<'a>(&'a self) -> std::option::Option<std::boxed::Box<dyn std::iter::Iterator<Item = &'a dyn miette::Diagnostic> + 'a>> {
                use ::core::borrow::Borrow;
                std::option::Option::Some(std::boxed::Box::new(
                        self.#rel.iter().map(|x| -> &(dyn miette::Diagnostic) { &*x.borrow() })
                ))
            }
        })
    }
}
