use crate::error::{Error, Result};
use crate::tokens::{end, fail, ident, int_parts, Index, Parsed};
use proc_macro2::{Ident, Span, TokenStream};
use quote::{format_ident, quote};
use winnow::prelude::*;
use winnow::token::any;
use winnow_syn::attrs::parens;
use winnow_syn::derive::Fields;
use winnow_syn::Tokens;

pub enum Forward {
    Unnamed(usize),
    Named(Ident),
}

/// `(field)` or `(0)`, after `forward`.
pub fn parse(input: &mut Tokens<'_>) -> Parsed<Forward> {
    parens(|input: &mut Tokens<'_>| {
        let forward = match int_parts(input.first()) {
            Some((digits, _)) => {
                let token = any.parse_next(input)?;
                match digits.parse() {
                    Ok(index) => Forward::Unnamed(index),
                    Err(_) => return fail(token.span(), "number too large to fit in target type"),
                }
            }
            None => Forward::Named(ident(input)?),
        };
        end(input)?;
        Ok(forward)
    })
    .context("parentheses")
    .parse_next(input)
}

#[derive(Copy, Clone)]
pub enum WhichFn {
    Code,
    Help,
    Url,
    Severity,
    Labels,
    SourceCode,
    Related,
    DiagnosticSource,
}

impl WhichFn {
    pub fn method_call(&self) -> TokenStream {
        match self {
            Self::Code => quote! { code() },
            Self::Help => quote! { help() },
            Self::Url => quote! { url() },
            Self::Severity => quote! { severity() },
            Self::Labels => quote! { labels() },
            Self::SourceCode => quote! { source_code() },
            Self::Related => quote! { related() },
            Self::DiagnosticSource => quote! { diagnostic_source() },
        }
    }

    pub fn signature(&self) -> TokenStream {
        match self {
            Self::Code => quote! {
                fn code(& self) -> std::option::Option<std::boxed::Box<dyn std::fmt::Display + '_>>
            },
            Self::Help => quote! {
                fn help(& self) -> std::option::Option<std::boxed::Box<dyn std::fmt::Display + '_>>
            },
            Self::Url => quote! {
                fn url(& self) -> std::option::Option<std::boxed::Box<dyn std::fmt::Display + '_>>
            },
            Self::Severity => quote! {
                fn severity(&self) -> std::option::Option<miette::Severity>
            },
            Self::Related => quote! {
                fn related(&self) -> std::option::Option<std::boxed::Box<dyn std::iter::Iterator<Item = &dyn miette::Diagnostic> + '_>>
            },
            Self::Labels => quote! {
                fn labels(&self) -> std::option::Option<std::boxed::Box<dyn std::iter::Iterator<Item = miette::LabeledSpan> + '_>>
            },
            Self::SourceCode => quote! {
                fn source_code(&self) -> std::option::Option<&dyn miette::SourceCode>
            },
            Self::DiagnosticSource => quote! {
                fn diagnostic_source(&self) -> std::option::Option<&dyn miette::Diagnostic>
            },
        }
    }

    pub fn catchall_arm(&self) -> TokenStream {
        quote! { _ => std::option::Option::None }
    }
}

impl Forward {
    pub fn for_transparent_field(fields: &Fields) -> Result<Self> {
        let span = fields_span(fields);
        let make_err = || {
            Error::new(
                span,
                "you can only use #[diagnostic(transparent)] with exactly one field",
            )
        };
        match fields {
            Fields::Named(named) => match named.as_slice() {
                [field] => Ok(Self::Named(
                    field
                        .ident
                        .clone()
                        .unwrap_or_else(|| format_ident!("unnamed")),
                )),
                _ => Err(make_err()),
            },
            Fields::Unnamed(unnamed) => match unnamed.len() {
                1 => Ok(Self::Unnamed(0)),
                _ => Err(make_err()),
            },
            Fields::Unit => Err(Error::new(
                span,
                "you cannot use #[diagnostic(transparent)] with a unit struct or a unit variant",
            )),
        }
    }

    pub fn gen_struct_method(&self, which_fn: WhichFn) -> TokenStream {
        let signature = which_fn.signature();
        let method_call = which_fn.method_call();

        let field_name = match self {
            Forward::Named(field_name) => quote!(#field_name),
            Forward::Unnamed(index) => {
                let index = Index {
                    index: *index as u32,
                    span: Span::call_site(),
                };
                quote!(#index)
            }
        };

        quote! {
            #[inline]
            #signature {
                self.#field_name.#method_call
            }
        }
    }

    pub fn gen_enum_match_arm(&self, variant: &Ident, which_fn: WhichFn) -> TokenStream {
        let method_call = which_fn.method_call();
        match self {
            Forward::Named(field_name) => quote! {
                Self::#variant { #field_name, .. } => #field_name.#method_call,
            },
            Forward::Unnamed(index) => {
                let underscores: Vec<_> = core::iter::repeat_n(quote! { _, }, *index).collect();
                let unnamed = format_ident!("unnamed");
                quote! {
                    Self::#variant ( #(#underscores)* #unnamed, .. ) => #unnamed.#method_call,
                }
            }
        }
    }
}

/// Where syn's `Fields` would point: the first field, or the derive for a unit.
fn fields_span(fields: &Fields) -> Span {
    fields.iter().next().map_or_else(Span::call_site, |field| {
        field.delim_span.unwrap_or_else(|| field.full_span())
    })
}
