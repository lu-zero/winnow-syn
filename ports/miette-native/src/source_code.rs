use crate::diagnostic::{DiagnosticConcreteArgs, DiagnosticDef};
use crate::forward::WhichFn;
use crate::tokens::Member;
use crate::utils::{display_pat_members, find_field, gen_all_variants_with};
use proc_macro2::TokenStream;
use quote::quote;
use winnow_syn::derive::Fields;
use winnow_syn::ty::Type;

pub struct SourceCode {
    source_code: Member,
    is_option: bool,
}

impl SourceCode {
    pub fn from_fields(fields: &Fields) -> Option<Self> {
        find_field(fields, "source_code").map(|(source_code, field)| SourceCode {
            source_code,
            // As syn sees it: a path whose last segment is `Option`.
            is_option: matches!(&field.ty, Type::Path(path)
                if path.segments.last().is_some_and(|seg| seg.ident == "Option")),
        })
    }

    pub(crate) fn gen_struct(&self, fields: &Fields) -> Option<TokenStream> {
        let (display_pat, _display_members) = display_pat_members(fields);
        let src = &self.source_code;
        let ret = if self.is_option {
            quote! {
                self.#src.as_ref().map(|s| s as _)
            }
        } else {
            quote! {
                Some(&self.#src)
            }
        };

        Some(quote! {
            #[allow(unused_variables)]
            fn source_code(&self) -> std::option::Option<&dyn miette::SourceCode> {
                let Self #display_pat = self;
                #ret
            }
        })
    }

    pub(crate) fn gen_enum(variants: &[DiagnosticDef]) -> Option<TokenStream> {
        gen_all_variants_with(
            variants,
            WhichFn::SourceCode,
            |ident, fields, DiagnosticConcreteArgs { source_code, .. }| {
                let (display_pat, _display_members) = display_pat_members(fields);
                source_code.as_ref().and_then(|source_code| {
                    let field = source_code.source_code.binding();
                    let ret = if source_code.is_option {
                        quote! {
                            #field.as_ref().map(|s| s as _)
                        }
                    } else {
                        quote! {
                            std::option::Option::Some(#field)
                        }
                    };
                    match fields {
                        Fields::Unit => None,
                        _ => Some(quote! {
                            Self::#ident #display_pat => #ret,
                        }),
                    }
                })
            },
        )
    }
}
