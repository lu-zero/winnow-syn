use crate::util::prelude::*;
use winnow::Parser;
use winnow_syn::Input;
use winnow_syn::Result as WinnowResult;
use winnow_syn::expr::Expr;
use winnow_syn::punctuated::Punctuated;

pub(crate) fn parse_macro_input(tokens: TokenStream) -> Result<Punctuated<Expr, ()>> {
    winnow_syn::parse_stream(tokens, parse_terminated_exprs)
        .map_err(crate::winnow_compat::winnow_error)
}

/// A manual `Punctuated::parse_terminated`: winnow-syn's `Punctuated` parser
/// works on the borrowing `Tokens` stream, while `expr` works on `Input`.
fn parse_terminated_exprs(input: &mut Input<'_>) -> WinnowResult<Punctuated<Expr, ()>> {
    let mut list = Punctuated::new();

    while !input.is_empty() {
        list.push_value(winnow_syn::expr::expr(input)?);

        if input.is_empty() {
            break;
        }

        winnow_syn::punct(',').parse_next(input)?;
        list.push_punct(());
    }

    Ok(list)
}

pub(crate) fn generate(entries: Punctuated<Expr, ()>) -> TokenStream {
    let error = super::validate_expressions_are_unique("value in the set", &entries);
    let entries = entries.into_iter();
    let output = quote! {
        ::core::iter::FromIterator::from_iter([
            #(::core::convert::Into::into(#entries)),*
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
