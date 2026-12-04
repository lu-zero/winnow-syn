use crate::diagnostic::{DiagnosticConcreteArgs, DiagnosticDef};
use crate::forward::WhichFn;
use crate::tokens::{end, is_lit_str, is_parens, lit_str, Parsed};
use crate::utils::gen_all_variants_with;
use proc_macro2::{Span, TokenStream};
use quote::quote;
use winnow::prelude::*;
use winnow_syn::attrs::{eq, parens};
use winnow_syn::derive::Fields;
use winnow_syn::{SpanError, Tokens};

#[derive(Debug)]
pub struct Code(pub String);

/// `("code")`, `(a::path)` or `= "code"`, after `code`.
pub fn parse(input: &mut Tokens<'_>) -> Parsed<Code> {
    if !is_parens(input.first()) {
        return eq(lit_str)
            .map(|s| Code(s.value().to_owned()))
            .parse_next(input);
    }
    parens(|input: &mut Tokens<'_>| {
        let code = match is_lit_str(input.first()) {
            true => lit_str(input)?.value().to_owned(),
            false => path(input)?,
        };
        end(input)?;
        Ok(Code(code))
    })
    .parse_next(input)
}

/// A path as `syn::Path` reads it, as its segments' names joined by `::`.
fn path(input: &mut Tokens<'_>) -> Parsed<String> {
    let mut rest = input.peek_finish();
    let start = rest.len();
    let span = rest
        .first()
        .map_or_else(Span::call_site, |token| token.span());
    let path = winnow_syn::path::path(&mut rest)?;
    if path.qself.is_some() {
        return Err(SpanError::new(span, "identifier"));
    }
    let _ = input.next_slice(start - rest.len());
    let names: Vec<String> = path.segments.iter().map(|s| s.ident.to_string()).collect();
    Ok(names.join("::"))
}

impl Code {
    pub(crate) fn gen_enum(variants: &[DiagnosticDef]) -> Option<TokenStream> {
        gen_all_variants_with(
            variants,
            WhichFn::Code,
            |ident, fields, DiagnosticConcreteArgs { code, .. }| {
                let code = &code.as_ref()?.0;
                Some(match fields {
                    Fields::Named(_) => {
                        quote! { Self::#ident { .. } => std::option::Option::Some(std::boxed::Box::new(#code)), }
                    }
                    Fields::Unnamed(_) => {
                        quote! { Self::#ident(..) => std::option::Option::Some(std::boxed::Box::new(#code)), }
                    }
                    Fields::Unit => {
                        quote! { Self::#ident => std::option::Option::Some(std::boxed::Box::new(#code)), }
                    }
                })
            },
        )
    }

    pub(crate) fn gen_struct(&self) -> Option<TokenStream> {
        let code = &self.0;
        Some(quote! {
            fn code(&self) -> std::option::Option<std::boxed::Box<dyn std::fmt::Display + '_>> {
                std::option::Option::Some(std::boxed::Box::new(#code))
            }
        })
    }
}
