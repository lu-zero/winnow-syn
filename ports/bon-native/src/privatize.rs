use crate::util::prelude::*;
use winnow_syn::item::{ItemKind, Signature};

pub(crate) fn privatize_fn(input: TokenStream) -> TokenStream {
    try_privatize_fn(input).unwrap_or_else(|error| error.write_errors())
}

fn try_privatize_fn(input: TokenStream) -> Result<TokenStream> {
    let mut item =
        winnow_syn::item::parse_item_stream(input).map_err(crate::winnow_compat::winnow_error)?;
    crate::winnow_compat::validate_item_syntax(&item)?;

    match &mut item.kind {
        ItemKind::Fn(fn_item) => privatize_fn_name(&mut fn_item.sig),
        _ => bail!(&item.span, "expected a function"),
    }

    Ok(quote!(#item))
}

pub(crate) fn privatize_fn_name(sig: &mut Signature) {
    // We don't generate a random name to ensure reproducible builds. Some of
    // `bon`'s users use custom build systems where the output of the macro is
    // cached and the stability of the output is depended upon.
    sig.ident = quote::format_ident!("__orig_{}", sig.ident.raw_name());
}
