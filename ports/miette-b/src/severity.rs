use crate::diagnostic::{DiagnosticConcreteArgs, DiagnosticDef};
use crate::forward::WhichFn;
use crate::tokens::{end, fail, ident, is_lit_str, is_parens, lit_str, Parsed};
use crate::utils::gen_all_variants_with;
use proc_macro2::{Ident, Span, TokenStream};
use quote::quote;
use winnow::prelude::*;
use winnow_syn::attrs::{eq, parens};
use winnow_syn::derive::Fields;
use winnow_syn::Tokens;

pub struct Severity(pub Ident);

/// `("warn")`, `(Warning)` or `= "warn"`, after `severity`.
pub fn parse(input: &mut Tokens<'_>) -> Parsed<Severity> {
    let (text, span) = if is_parens(input.first()) {
        parens(|input: &mut Tokens<'_>| {
            let level = match is_lit_str(input.first()) {
                true => lit_str(input).map(|s| (s.value().to_owned(), s.span()))?,
                false => ident(input).map(|i| (i.to_string(), i.span()))?,
            };
            end(input)?;
            Ok(level)
        })
        .parse_next(input)?
    } else {
        eq(lit_str)
            .map(|s| (s.value().to_owned(), s.span()))
            .parse_next(input)?
    };
    Ok(Severity(Ident::new(get_severity(&text, span)?, span)))
}

fn get_severity(input: &str, span: Span) -> Parsed<&'static str> {
    match input.to_lowercase().as_ref() {
        "error" | "err" => Ok("Error"),
        "warning" | "warn" => Ok("Warning"),
        "advice" | "adv" | "info" => Ok("Advice"),
        _ => fail(
            span,
            "Invalid severity level. Only Error, Warning, and Advice are supported.",
        ),
    }
}

impl Severity {
    pub(crate) fn gen_enum(variants: &[DiagnosticDef]) -> Option<TokenStream> {
        gen_all_variants_with(
            variants,
            WhichFn::Severity,
            |ident, fields, DiagnosticConcreteArgs { severity, .. }| {
                let severity = &severity.as_ref()?.0;
                let fields = match fields {
                    Fields::Named(_) => quote! { { .. } },
                    Fields::Unnamed(_) => quote! { (..) },
                    Fields::Unit => quote! {},
                };
                Some(
                    quote! { Self::#ident #fields => std::option::Option::Some(miette::Severity::#severity), },
                )
            },
        )
    }

    pub(crate) fn gen_struct(&self) -> Option<TokenStream> {
        let sev = &self.0;
        Some(quote! {
            fn severity(&self) -> std::option::Option<miette::Severity> {
                Some(miette::Severity::#sev)
            }
        })
    }
}
