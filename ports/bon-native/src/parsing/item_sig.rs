use super::SpannedKey;
use crate::util::prelude::*;
use winnow_syn::Ident;
use winnow_syn::attrs::Attribute;
use winnow_syn::derive::Visibility;
use winnow_syn::impl_from_meta;
use winnow_syn::meta::FromMeta;
use winnow_syn::meta::{NestedMeta, NestedMetaKind};

/// "Item signature" is a set of parameters that configures some aspects of
/// an item like a function, struct, struct field, module, trait. All of them
/// have configurable properties that are specified here.
///
/// The generic parameter `N` specifies the type used for the name field:
/// - `Ident` (default): For regular identifiers
/// - `String`: For pattern strings (e.g., "conv_{}")
#[derive(Debug, Clone)]
pub(crate) struct ItemSigConfig<N = Ident> {
    pub(crate) name: Option<SpannedKey<N>>,
    pub(crate) vis: Option<SpannedKey<Visibility>>,
    pub(crate) docs: Option<SpannedKey<Vec<Attribute>>>,
}

impl<N> Default for ItemSigConfig<N> {
    fn default() -> Self {
        Self {
            name: None,
            vis: None,
            docs: None,
        }
    }
}

impl ItemSigConfig<Ident> {
    pub(crate) fn name(&self) -> Option<&Ident> {
        self.name.as_ref().map(|name| &name.value)
    }
}

impl<N> ItemSigConfig<N> {
    pub(crate) fn vis(&self) -> Option<&Visibility> {
        self.vis.as_ref().map(|vis| &vis.value)
    }

    pub(crate) fn docs(&self) -> Option<&[Attribute]> {
        self.docs.as_ref().map(|docs| docs.value.as_slice())
    }
}

pub(crate) struct ItemSigConfigParsing<'a> {
    pub(crate) meta: &'a NestedMeta,
    pub(crate) reject_self_mentions: Option<&'static str>,
}

impl<'a> ItemSigConfigParsing<'a> {
    pub(crate) fn new(meta: &'a NestedMeta, reject_self_mentions: Option<&'static str>) -> Self {
        ItemSigConfigParsing {
            meta,
            reject_self_mentions,
        }
    }

    pub(crate) fn parse<N>(self) -> Result<ItemSigConfig<N>>
    where
        N: FromMeta,
    {
        let meta = self.meta;

        if matches!(meta.kind, NestedMetaKind::Value(_)) {
            let name = SpannedKey::from_nested_meta(meta)?;
            return Ok(ItemSigConfig {
                name: Some(name),
                vis: None,
                docs: None,
            });
        }

        struct Full<N> {
            name: Option<SpannedKey<N>>,
            vis: Option<SpannedKey<Visibility>>,
            doc: Option<SpannedKey<Vec<Attribute>>>,
        }

        impl_from_meta! {
            impl [<N>] Full [<N>] [where N: FromMeta] {
                name: Option<SpannedKey<N>> = [];
                vis: Option<SpannedKey<Visibility>> = [];
                doc: Option<SpannedKey<Vec<Attribute>>> = [default with(super::parse_docs) map(Some)];
            }
        }

        let full: Full<N> = crate::parsing::parse_non_empty_paren_meta_list(meta)?;

        if let Some(context) = self.reject_self_mentions
            && let Some(docs) = &full.doc
        {
            crate::parsing::reject_self_mentions_in_docs(context, &docs.value)?;
        }

        let config = ItemSigConfig {
            name: full.name,
            vis: full.vis,
            docs: full.doc,
        };

        Ok(config)
    }
}
