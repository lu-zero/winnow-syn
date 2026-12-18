use crate::diagnostic::{DiagnosticConcreteArgs, DiagnosticDef};
use crate::fmt::{self, Display};
use crate::forward::WhichFn;
use crate::tokens::{is_parens, Member, Parsed};
use crate::utils::{display_pat_members, gen_all_variants_with};
use proc_macro2::TokenStream;
use quote::quote;
use winnow::prelude::*;
use winnow_syn::attrs::parens;
use winnow_syn::derive::Fields;
use winnow_syn::ty::Type;
use winnow_syn::Tokens;

pub enum Help {
    Display(Display),
    Field(Member, Type),
}

/// `("format", args...)` or `= "format"`, after `help`.
pub fn parse(input: &mut Tokens<'_>) -> Parsed<Help> {
    match is_parens(input.first()) {
        true => parens(fmt::parse).map(Help::Display).parse_next(input),
        false => fmt::parse_eq.map(Help::Display).parse_next(input),
    }
}

impl Help {
    pub(crate) fn from_fields(fields: &Fields) -> Option<Self> {
        fields.iter().enumerate().find_map(|(i, field)| {
            field
                .attrs
                .iter()
                .any(|attr| attr.path() == "help")
                .then(|| Help::Field(Member::of(i, field), field.ty.clone()))
        })
    }

    pub(crate) fn gen_enum(variants: &[DiagnosticDef]) -> Option<TokenStream> {
        gen_all_variants_with(
            variants,
            WhichFn::Help,
            |ident, fields, DiagnosticConcreteArgs { help, .. }| {
                let (display_pat, display_members) = display_pat_members(fields);
                match &help.as_ref()? {
                    Help::Display(display) => {
                        let (fmt, args) = display.expand_shorthand(&display_members);
                        Some(quote! {
                            Self::#ident #display_pat => std::option::Option::Some(std::boxed::Box::new(format!(#fmt #args))),
                        })
                    }
                    Help::Field(member, ty) => {
                        let help = member.binding();
                        let var = quote! { __miette_internal_var };
                        Some(quote! {
                            Self::#ident #display_pat => {
                                use miette::macro_helpers::ToOption;
                                miette::macro_helpers::OptionalWrapper::<#ty>::new().to_option(&#help).as_ref().map(|#var| -> std::boxed::Box<dyn std::fmt::Display + '_> { std::boxed::Box::new(format!("{}", #var)) })
                            },
                        })
                    }
                }
            },
        )
    }

    pub(crate) fn gen_struct(&self, fields: &Fields) -> Option<TokenStream> {
        let (display_pat, display_members) = display_pat_members(fields);
        match self {
            Help::Display(display) => {
                let (fmt, args) = display.expand_shorthand(&display_members);
                Some(quote! {
                    fn help(&self) -> std::option::Option<std::boxed::Box<dyn std::fmt::Display + '_>> {
                        #[allow(unused_variables, deprecated)]
                        let Self #display_pat = self;
                        std::option::Option::Some(std::boxed::Box::new(format!(#fmt #args)))
                    }
                })
            }
            Help::Field(member, ty) => {
                let var = quote! { __miette_internal_var };
                Some(quote! {
                    fn help(&self) -> std::option::Option<std::boxed::Box<dyn std::fmt::Display + '_>> {
                        #[allow(unused_variables, deprecated)]
                        let Self #display_pat = self;
                        use miette::macro_helpers::ToOption;
                        miette::macro_helpers::OptionalWrapper::<#ty>::new().to_option(&self.#member).as_ref().map(|#var| -> std::boxed::Box<dyn std::fmt::Display + '_> { std::boxed::Box::new(format!("{}", #var)) })
                    }
                })
            }
        }
    }
}
