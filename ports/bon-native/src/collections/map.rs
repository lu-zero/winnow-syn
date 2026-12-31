use crate::util::prelude::*;
use winnow::Parser;
use winnow_syn::Input;
use winnow_syn::Result as WinnowResult;
use winnow_syn::punctuated::Punctuated;

use super::SpannedExpr;

pub(crate) fn parse_macro_input(
    tokens: TokenStream,
) -> Result<Punctuated<(SpannedExpr, SpannedExpr), ()>> {
    winnow_syn::parse_stream(tokens, parse_terminated_map_pairs)
        .map_err(crate::winnow_compat::winnow_error)
}

/// A manual `Punctuated::parse_terminated`: winnow-syn's `Punctuated` parser
/// works on the borrowing `Tokens` stream, while `expr` works on `Input`.
fn parse_terminated_map_pairs(
    input: &mut Input<'_>,
) -> WinnowResult<Punctuated<(SpannedExpr, SpannedExpr), ()>> {
    let mut list = Punctuated::new();

    while !input.is_empty() {
        let key = super::parse_spanned(input)?;
        winnow_syn::punct(':').parse_next(input)?;
        let value = super::parse_spanned(input)?;

        list.push_value((key, value));

        if input.is_empty() {
            break;
        }

        winnow_syn::punct(',').parse_next(input)?;
        list.push_punct(());
    }

    Ok(list)
}

pub(crate) fn generate(entries: Punctuated<(SpannedExpr, SpannedExpr), ()>) -> TokenStream {
    let error =
        super::validate_expressions_are_unique("key in the map", entries.iter().map(|(k, _)| k));

    let items = entries.into_iter().map(|(key, value)| {
        let (key, value) = (key.expr, value.expr);
        quote!((
            ::core::convert::Into::into(#key),
            ::core::convert::Into::into(#value),
        ))
    });

    let output = quote! {
        ::core::iter::FromIterator::from_iter([
            #(#items),*
        ])
    };

    // We unconditionally return `output` as part of the result to make sure IDEs
    // see this output and see what input tokens map to what output tokens. This
    // way IDEs can provide better help to the developer even when there are errors.
    error
        .map(|err| {
            let err = err.write_errors();
            quote! {{
                #err
                #output
            }}
        })
        .unwrap_or(output)
}
