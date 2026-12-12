use crate::diagnostic::{DiagnosticConcreteArgs, DiagnosticDef};
use crate::fmt::{self, Display};
use crate::forward::WhichFn;
use crate::tokens::{end, fail, ident, is_lit_str, is_parens, Parsed};
use crate::utils::{display_pat_members, gen_all_variants_with, gen_unused_pat};
use proc_macro2::{Ident, TokenStream};
use quote::quote;
use winnow::prelude::*;
use winnow_syn::attrs::parens;
use winnow_syn::derive::Fields;
use winnow_syn::Tokens;

pub enum Url {
    Display(Display),
    DocsRs,
}

/// `("format", args...)`, `(docsrs)` or `= "format"`, after `url`.
pub fn parse(input: &mut Tokens<'_>) -> Parsed<Url> {
    if !is_parens(input.first()) {
        return fmt::parse_eq.map(Url::Display).parse_next(input);
    }
    parens(|input: &mut Tokens<'_>| {
        if is_lit_str(input.first()) {
            return fmt::parse(input).map(Url::Display);
        }
        let option = ident(input)?;
        if option != "docsrs" {
            return fail(option.span(), "Invalid argument to url() sub-attribute. It must be either a string or a plain `docsrs` identifier");
        }
        end(input)?;
        Ok(Url::DocsRs)
    })
    .parse_next(input)
}

/// The pattern, format string and arguments of `url()`.
fn parts(url: &Url, fields: &Fields, item_path: String) -> (TokenStream, TokenStream) {
    match url {
        Url::Display(display) => {
            let (display_pat, display_members) = display_pat_members(fields);
            let (fmt, args) = display.expand_shorthand(&display_members);
            let fmt = fmt.value();
            (display_pat, quote! { #fmt #args })
        }
        Url::DocsRs => {
            let pat = gen_unused_pat(fields);
            let fmt = "https://docs.rs/{crate_name}/{crate_version}/{mod_name}/{item_path}";
            let args = quote! {
                ,
                crate_name=env!("CARGO_PKG_NAME"),
                crate_version=env!("CARGO_PKG_VERSION"),
                mod_name=env!("CARGO_PKG_NAME").replace('-', "_"),
                item_path=#item_path
            };
            (pat, quote! { #fmt #args })
        }
    }
}

impl Url {
    pub(crate) fn gen_enum(enum_name: &Ident, variants: &[DiagnosticDef]) -> Option<TokenStream> {
        gen_all_variants_with(
            variants,
            WhichFn::Url,
            |ident, fields, DiagnosticConcreteArgs { url, .. }| {
                let item_path = format!("enum.{}.html#variant.{}", enum_name, ident);
                let (pat, fmt_args) = parts(url.as_ref()?, fields, item_path);
                Some(quote! {
                    Self::#ident #pat => std::option::Option::Some(std::boxed::Box::new(format!(#fmt_args))),
                })
            },
        )
    }

    pub(crate) fn gen_struct(&self, struct_name: &Ident, fields: &Fields) -> Option<TokenStream> {
        let (pat, fmt_args) = parts(self, fields, format!("struct.{}.html", struct_name));
        Some(quote! {
            fn url(&self) -> std::option::Option<std::boxed::Box<dyn std::fmt::Display + '_>> {
                #[allow(unused_variables, deprecated)]
                let Self #pat = self;
                std::option::Option::Some(std::boxed::Box::new(format!(#fmt_args)))
            }
        })
    }
}
