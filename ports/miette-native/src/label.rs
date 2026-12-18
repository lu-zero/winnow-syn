use crate::diagnostic::{DiagnosticConcreteArgs, DiagnosticDef};
use crate::error::{Error, Result};
use crate::fmt::{self, Display};
use crate::forward::WhichFn;
use crate::tokens::{fail, is_ident, is_lit_str, is_punct, lit_str, Member, Parsed};
use crate::utils::{display_pat_members, gen_all_variants_with};
use proc_macro2::{Delimiter, Span, TokenStream, TokenTree};
use quote::quote;
use winnow::prelude::*;
use winnow::stream::Stream;
use winnow_syn::attrs::{AttrKind, Attribute};
use winnow_syn::derive::Fields;
use winnow_syn::ty::Type;
use winnow_syn::Tokens;

pub struct Labels(Vec<Label>);

#[derive(PartialEq, Eq)]
enum LabelType {
    Default,
    Primary,
    Collection,
}

struct Label {
    label: Option<Display>,
    ty: Type,
    span: Member,
    lbl_ty: LabelType,
}

const INVALID: &str = "Invalid argument to label() attribute. The argument must be a literal string or either the keyword `primary` or `collection`.";

/// `#[label]`, `#[label = "text"]` or `#[label(primary?|collection?, "format", args...)]`.
fn label_attr(attr: &Attribute) -> Result<(LabelType, Option<Display>)> {
    Ok(match attr.kind() {
        AttrKind::Flag => (LabelType::Default, None),
        AttrKind::Value(value) => {
            let tokens = winnow_syn::token_vec(value.clone());
            let fmt = lit_str.parse_next(&mut Tokens::new(&tokens))?;
            if let Some(token) = tokens.get(1) {
                return Err(Error::new(token.span(), "unexpected token"));
            }
            let args = TokenStream::new();
            (LabelType::Default, Some(Display { fmt, args }))
        }
        AttrKind::List(group) if group.delimiter() == Delimiter::Parenthesis => {
            let tokens = winnow_syn::token_vec(group.stream());
            label_args.parse_next(&mut Tokens::new(&tokens))?
        }
        AttrKind::List(group) => return Err(Error::new(group.span(), "unexpected token")),
    })
}

fn label_args(input: &mut Tokens<'_>) -> Parsed<(LabelType, Option<Display>)> {
    let lbl_ty = match input.first() {
        Some(TokenTree::Ident(word)) if is_ident(input.first()) => {
            let lbl_ty = match word.to_string().as_str() {
                "primary" => LabelType::Primary,
                "collection" => LabelType::Collection,
                _ => return fail(Span::call_site(), INVALID),
            };
            let _ = input.next_token();
            if input.first().is_some_and(|t| is_punct(t, ',')) {
                let _ = input.next_token();
            }
            lbl_ty
        }
        _ => LabelType::Default,
    };
    if is_lit_str(input.first()) {
        Ok((lbl_ty, Some(fmt::parse(input)?)))
    } else if !input.is_empty() {
        fail(Span::call_site(), INVALID)
    } else {
        Ok((lbl_ty, None))
    }
}

impl Labels {
    pub fn from_fields(fields: &Fields) -> Result<Option<Self>> {
        let mut labels = Vec::new();
        for (i, field) in fields.iter().enumerate() {
            for attr in field.attrs.iter().filter(|attr| attr.path() == "label") {
                let (lbl_ty, label) = label_attr(attr)?;
                if lbl_ty == LabelType::Primary
                    && labels
                        .iter()
                        .any(|l: &Label| l.lbl_ty == LabelType::Primary)
                {
                    return Err(Error::new(
                        field.whole_span(),
                        "Cannot have more than one primary label.",
                    ));
                }
                labels.push(Label {
                    label,
                    span: Member::of(i, field),
                    ty: field.ty.clone(),
                    lbl_ty,
                });
            }
        }
        Ok((!labels.is_empty()).then_some(Labels(labels)))
    }

    pub(crate) fn gen_struct(&self, fields: &Fields) -> Option<TokenStream> {
        let (display_pat, display_members) = display_pat_members(fields);
        let labels = self.0.iter().filter_map(|highlight| {
            let Label {
                span,
                label,
                ty,
                lbl_ty,
            } = highlight;
            if *lbl_ty == LabelType::Collection {
                return None;
            }
            let var = quote! { __miette_internal_var };
            let display = if let Some(display) = label {
                let (fmt, args) = display.expand_shorthand(&display_members);
                quote! { std::option::Option::Some(format!(#fmt #args)) }
            } else {
                quote! { std::option::Option::None }
            };
            let ctor = if *lbl_ty == LabelType::Primary {
                quote! { miette::LabeledSpan::new_primary_with_span }
            } else {
                quote! { miette::LabeledSpan::new_with_span }
            };

            Some(quote! {
                miette::macro_helpers::OptionalWrapper::<#ty>::new().to_option(&self.#span)
                .map(|#var| #ctor(
                    #display,
                    #var.clone(),
                ))
            })
        });
        let collections_chain = self.0.iter().filter_map(|label| {
            let Label {
                span,
                label,
                ty: _,
                lbl_ty,
            } = label;
            if *lbl_ty != LabelType::Collection {
                return None;
            }
            let display = if let Some(display) = label {
                let (fmt, args) = display.expand_shorthand(&display_members);
                quote! { std::option::Option::Some(format!(#fmt #args)) }
            } else {
                quote! { std::option::Option::None }
            };
            Some(quote! {
                .chain({
                    let display = #display;
                    self.#span.iter().map(move |span| {
                        use miette::macro_helpers::{ToLabelSpanWrapper,ToLabeledSpan};
                        let mut labeled_span = ToLabelSpanWrapper::to_labeled_span(span.clone());
                        if display.is_some() && labeled_span.label().is_none() {
                            labeled_span.set_label(display.clone())
                        }
                        Some(labeled_span)
                    })
                })
            })
        });

        Some(quote! {
            #[allow(unused_variables)]
            fn labels(&self) -> std::option::Option<std::boxed::Box<dyn std::iter::Iterator<Item = miette::LabeledSpan> + '_>> {
                use miette::macro_helpers::ToOption;
                let Self #display_pat = self;

                let labels_iter = vec![
                    #(#labels),*
                ]
                .into_iter()
                #(#collections_chain)*;

                std::option::Option::Some(Box::new(labels_iter.filter(Option::is_some).map(Option::unwrap)))
            }
        })
    }

    pub(crate) fn gen_enum(variants: &[DiagnosticDef]) -> Option<TokenStream> {
        gen_all_variants_with(
            variants,
            WhichFn::Labels,
            |ident, fields, DiagnosticConcreteArgs { labels, .. }| {
                let (display_pat, display_members) = display_pat_members(fields);
                labels.as_ref().and_then(|labels| {
                    let variant_labels = labels.0.iter().filter_map(|label| {
                        let Label { span, label, ty, lbl_ty } = label;
                        if *lbl_ty == LabelType::Collection {
                            return None;
                        }
                        let field = span.binding();
                        let var = quote! { __miette_internal_var };
                        let display = if let Some(display) = label {
                            let (fmt, args) = display.expand_shorthand(&display_members);
                            quote! { std::option::Option::Some(format!(#fmt #args)) }
                        } else {
                            quote! { std::option::Option::None }
                        };
                        let ctor = if *lbl_ty == LabelType::Primary {
                            quote! { miette::LabeledSpan::new_primary_with_span }
                        } else {
                            quote! { miette::LabeledSpan::new_with_span }
                        };

                        Some(quote! {
                            miette::macro_helpers::OptionalWrapper::<#ty>::new().to_option(#field)
                            .map(|#var| #ctor(
                                #display,
                                #var.clone(),
                            ))
                        })
                    });
                    let collections_chain = labels.0.iter().filter_map(|label| {
                        let Label { span, label, ty: _, lbl_ty } = label;
                        if *lbl_ty != LabelType::Collection {
                            return None;
                        }
                        let field = span.binding();
                        let display = if let Some(display) = label {
                            let (fmt, args) = display.expand_shorthand(&display_members);
                            quote! { std::option::Option::Some(format!(#fmt #args)) }
                        } else {
                            quote! { std::option::Option::None }
                        };
                        Some(quote! {
                            .chain({
                                let display = #display;
                                #field.iter().map(move |span| {
                                    use miette::macro_helpers::{ToLabelSpanWrapper,ToLabeledSpan};
                                    let mut labeled_span = ToLabelSpanWrapper::to_labeled_span(span.clone());
                                    if display.is_some() && labeled_span.label().is_none() {
                                        labeled_span.set_label(display.clone());
                                    }
                                    Some(labeled_span)
                                })
                            })
                        })
                    });
                    match fields {
                        Fields::Unit => None,
                        _ => Some(quote! {
                            Self::#ident #display_pat => {
                                use miette::macro_helpers::ToOption;
                                let labels_iter = vec![
                                    #(#variant_labels),*
                                ]
                                .into_iter()
                                #(#collections_chain)*;
                                std::option::Option::Some(std::boxed::Box::new(labels_iter.filter(Option::is_some).map(Option::unwrap)))
                            }
                        }),
                    }
                })
            },
        )
    }
}
