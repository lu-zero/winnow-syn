use crate::util::prelude::*;
use crate::winnow_compat;
use proc_macro2::{Delimiter, TokenTree};
use winnow::Parser;
use winnow_syn::Input;
use winnow_syn::attrs::MetaItem;

pub(crate) fn parse_predicate_results(tokens: TokenStream) -> Result<Option<PredicateResults>> {
    let all: Vec<TokenTree> = tokens.into_iter().collect();
    let mut input: Input<'_> = &all;

    if !matches!(input.first(), Some(TokenTree::Ident(ident)) if ident == "__cfgs") {
        return Ok(None);
    }

    winnow_syn::keyword("__cfgs")
        .parse_next(&mut input)
        .map_err(winnow_compat::winnow_error)?;

    let (recursion_counter, results) = winnow_syn::group_with(Delimiter::Parenthesis, |outer| {
        // `macro_rules!` wraps substituted fragments in invisible groups.
        let flat = winnow_compat::normalize_none_groups(outer.iter().cloned().collect());
        let all: Vec<TokenTree> = flat.into_iter().collect();
        let mut input: Input<'_> = &all;

        let parsed = (|| {
            let counter = winnow_syn::literal.parse_next(&mut input)?;
            let recursion_counter = parse_usize(&counter.to_string())?;

            winnow_syn::punct(',').parse_next(&mut input)?;

            let mut results = Vec::new();
            while !input.is_empty() {
                let value = winnow_syn::ident.parse_next(&mut input)?;
                results.push(match value.to_string().as_str() {
                    "true" => true,
                    "false" => false,
                    _ => {
                        return Err(winnow_syn::SpanError::new(
                            value.span(),
                            "a boolean literal",
                        ));
                    }
                });

                if input.first().is_some() {
                    winnow_syn::punct(',').parse_next(&mut input)?;
                }
            }

            Ok((recursion_counter, results))
        })();

        if parsed.is_ok() {
            *outer = &outer[outer.len()..];
        }

        parsed
    })
    .parse_next(&mut input)
    .map_err(winnow_compat::winnow_error)?;

    let rest = input.iter().cloned().collect();

    Ok(Some(PredicateResults {
        results,
        recursion_counter,
        rest,
    }))
}

fn parse_usize(text: &str) -> winnow_syn::Result<usize> {
    let digits: String = text
        .chars()
        .take_while(|c| c.is_ascii_digit() || *c == '_')
        .filter(|c| *c != '_')
        .collect();

    digits
        .parse()
        .map_err(|_| winnow_syn::SpanError::new(Span::call_site(), "an integer literal"))
}

/// Represents a special directive inserted at the beginning of the macro parameters
/// that has the syntax `__cfgs(recursion_counter, true, false, true)`. It delivers the
/// results of cfg evaluations to the macro.
#[derive(Debug)]
pub(crate) struct PredicateResults {
    pub(crate) results: Vec<bool>,
    pub(crate) recursion_counter: usize,
    pub(crate) rest: TokenStream,
}

pub(crate) enum CfgSyntax {
    Cfg(TokenStream),
    CfgAttr(CfgAttr),
}

impl CfgSyntax {
    pub(crate) fn from_attr(attr: &winnow_syn::attrs::Attribute) -> Result<Option<Self>> {
        if attr.path == "cfg" {
            let predicate: TokenStream = join_meta(&attr.meta);
            return Ok(Some(Self::Cfg(predicate)));
        }

        if attr.path == "cfg_attr" {
            let mut metas = attr.meta.iter();
            let Some(predicate) = metas.next() else {
                return Ok(None);
            };

            let predicate = quote::ToTokens::to_token_stream(predicate);
            let then_branch = metas.map(quote::ToTokens::to_token_stream).collect();

            return Ok(Some(Self::CfgAttr(CfgAttr {
                predicate,
                then_branch,
            })));
        }

        Ok(None)
    }
}

fn join_meta(metas: &[MetaItem]) -> TokenStream {
    let mut tokens = TokenStream::new();
    for (i, meta) in metas.iter().enumerate() {
        if i > 0 {
            tokens.extend([proc_macro2::TokenTree::Punct(proc_macro2::Punct::new(
                ',',
                proc_macro2::Spacing::Alone,
            ))]);
        }
        tokens.extend(quote::ToTokens::to_token_stream(meta));
    }
    tokens
}

pub(crate) struct CfgAttr {
    pub(crate) predicate: TokenStream,
    pub(crate) then_branch: Vec<TokenStream>,
}
