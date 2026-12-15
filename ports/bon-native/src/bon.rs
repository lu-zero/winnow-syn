use crate::builder;
use crate::normalization::{ExpandCfg, Expansion};
use crate::util::prelude::*;
use winnow_syn::meta::FromMeta;

pub(crate) fn generate(params: TokenStream, item: TokenStream) -> TokenStream {
    crate::error::handle_errors(item.clone(), || try_generate(params, item))
        .unwrap_or_else(std::convert::identity)
}

pub(crate) fn try_generate(params: TokenStream, item: TokenStream) -> Result<TokenStream> {
    let item =
        winnow_syn::item::parse_item_stream(item).map_err(crate::winnow_compat::winnow_error)?;

    crate::winnow_compat::validate_item_syntax(&item)?;

    let ctx = ExpandCfg {
        current_macro: format_ident!("bon"),
        config: params,
        item,
    };

    let input = match ctx.expand_cfg()? {
        Expansion::Expanded(input) => input,
        Expansion::Recurse(output) => return Ok(output),
    };

    let params = winnow_syn::meta::parse_meta_list(input.config)?;
    let params = FromMeta::from_list(&params)?;

    match input.item.kind {
        winnow_syn::item::ItemKind::Impl(_) => builder::item_impl::generate(&params, input.item),
        _ => bail!(
            &input.item.span,
            "`#[bon]` attribute is expected to be placed on an `impl` block \
             but it was placed on other syntax instead"
        ),
    }
}
