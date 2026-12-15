use crate::parsing::{ItemSigConfig, ItemSigConfigParsing};
use crate::util::prelude::*;
use winnow_syn::impl_from_meta;
use winnow_syn::meta::FromMeta;

#[derive(Debug, Clone, Default)]
pub(crate) struct GenericsConfig {
    pub(crate) setters: Option<ItemSigConfig<String>>,
}

impl FromMeta for GenericsConfig {
    fn from_nested_meta(meta: &winnow_syn::meta::NestedMeta) -> Result<Self> {
        meta.require_parens_delim()?;

        struct Parsed {
            setters: Option<ItemSigConfig<String>>,
        }

        impl_from_meta! {
            impl [] Parsed [] [] {
                setters: Option<ItemSigConfig<String>> = [default with(parse_setters_config) map(Some)];
            }
        }

        let parsed = Parsed::from_nested_meta(meta)?;

        Ok(Self {
            setters: parsed.setters,
        })
    }
}

fn parse_setters_config(meta: &winnow_syn::meta::NestedMeta) -> Result<ItemSigConfig<String>> {
    if !cfg!(feature = "experimental-generics-setters") {
        bail!(
            &meta.full_span,
            "🔬 `generics(setters(...))` attribute is experimental and requires \
             \"experimental-generics-setters\" cargo feature to be enabled",
        );
    }

    const DOCS_CONTEXT: &str = "builder struct's impl block";
    let config: ItemSigConfig<String> =
        ItemSigConfigParsing::new(meta, Some(DOCS_CONTEXT)).parse()?;

    // Validate that name is provided and contains the placeholder
    let name_pattern = config.name.as_ref().ok_or_else(|| {
        err!(
            &meta.full_span,
            "`name` parameter is required for `generics(setters(...))`; \
             specify a pattern like `name = \"conv_{{}}\"` where `{{}}` will be \
             replaced with the snake_case name of each generic parameter"
        )
    })?;

    if !name_pattern.value.contains("{}") {
        bail!(
            &name_pattern.key,
            "the `name` pattern must contain the `{{}}` placeholder, \
             which will be replaced with the snake_case name of each generic parameter"
        );
    }

    Ok(config)
}
