mod builder_gen;

pub(crate) mod item_impl;

mod item_fn;
mod item_struct;

use crate::normalization::{ExpandCfg, Expansion, GenericsNamespace};
use crate::util;
use crate::util::prelude::*;
use builder_gen::TopLevelConfig;

pub(crate) fn generate_from_derive(item: TokenStream) -> TokenStream {
    try_generate_from_derive(item).unwrap_or_else(Error::write_errors)
}

fn try_generate_from_derive(item: TokenStream) -> Result<TokenStream> {
    let input = winnow_syn::derive::derive_input_with_helpers(item, &["builder"])
        .map_err(crate::winnow_compat::winnow_error)?;

    if !matches!(input.data, winnow_syn::derive::Data::Struct(_)) {
        bail!(
            &Span::call_site(),
            "only `struct` items are supported by the `#[derive(bon::Builder)]` attribute"
        );
    }

    item_struct::generate(input)
}

pub(crate) fn generate_from_attr(params: TokenStream, item: TokenStream) -> TokenStream {
    crate::error::handle_errors(item.clone(), || {
        try_generate_from_attr(params.clone(), item)
    })
    .unwrap_or_else(|fallback| [generate_completion_triggers(params), fallback].concat())
}

fn try_generate_from_attr(params: TokenStream, item: TokenStream) -> Result<TokenStream> {
    let item =
        winnow_syn::item::parse_item_stream(item).map_err(crate::winnow_compat::winnow_error)?;

    crate::winnow_compat::validate_item_syntax(&item)?;

    let ctx = ExpandCfg {
        current_macro: format_ident!("builder"),
        config: params,
        item,
    };

    let input = match ctx.expand_cfg()? {
        Expansion::Expanded(input) => input,
        Expansion::Recurse(output) => return Ok(output),
    };

    let main_output = match &input.item.kind {
        winnow_syn::item::ItemKind::Fn(_) => {
            let mut namespace = GenericsNamespace::default();

            namespace.visit_token_stream(input.config.clone());
            namespace.visit_winnow_item(&input.item);

            let config = TopLevelConfig::parse_for_fn(&input.item, Some(input.config.clone()))?;

            let triggers = generate_completion_triggers(input.config);

            item_fn::generate(config, input.item, &namespace, triggers)?
        }
        winnow_syn::item::ItemKind::Derive(derive_input)
            if matches!(derive_input.data, winnow_syn::derive::Data::Struct(_)) =>
        {
            bail!(
                &derive_input.keyword_span,
                "to generate a builder for a struct, use `#[derive(bon::Builder)]` instead; \
                 `#[bon::builder]` syntax is supported only for functions starting with bon v3"
            )
        }
        _ => bail!(
            &Span::call_site(),
            "only `fn` items are supported by the `#[bon::builder]` attribute"
        ),
    };

    Ok(main_output)
}

fn generate_completion_triggers(params: TokenStream) -> TokenStream {
    let meta = util::ide::parse_comma_separated_meta(params);

    util::ide::generate_completion_triggers(meta)
}
