use crate::parsing::{ItemSigConfig, ItemSigConfigParsing, SpannedKey};
use crate::util::prelude::*;
use winnow_syn::impl_from_meta;
use winnow_syn::meta::Flag;
use winnow_syn::meta::FromMeta;

const DOCS_CONTEXT: &str = "builder struct's impl block";

fn parse_docs(
    meta: &winnow_syn::meta::NestedMeta,
) -> Result<SpannedKey<Vec<winnow_syn::meta::Attribute>>> {
    let docs = crate::parsing::parse_docs(meta)?;
    crate::parsing::reject_self_mentions_in_docs(DOCS_CONTEXT, &docs.value)?;
    Ok(docs)
}

fn parse_setter_fn(meta: &winnow_syn::meta::NestedMeta) -> Result<SpannedKey<ItemSigConfig>> {
    let params = ItemSigConfigParsing::new(meta, Some(DOCS_CONTEXT)).parse()?;
    let key = meta
        .path
        .ident()
        .cloned()
        .ok_or_else(|| err!(&meta.path, "expected an unqualified identifier"))?;
    Ok(SpannedKey { key, value: params })
}

#[derive(Debug, Default)]
pub(crate) struct SettersConfig {
    pub(crate) name: Option<SpannedKey<proc_macro2::Ident>>,
    pub(crate) vis: Option<SpannedKey<winnow_syn::derive::Visibility>>,
    pub(crate) doc: SettersDocConfig,
    pub(crate) fns: SettersFnsConfig,
}

impl FromMeta for SettersConfig {
    fn from_nested_meta(meta: &winnow_syn::meta::NestedMeta) -> Result<Self> {
        crate::parsing::require_non_empty_paren_meta_list_or_name_value(meta)?;

        let items = match &meta.kind {
            winnow_syn::meta::NestedMetaKind::List(_) => meta.items()?,
            _ => return Err(Error::unsupported_format("meta").with_span_span(meta.full_span)),
        };

        let (docs, remaining_meta): (Vec<_>, Vec<_>) =
            items.into_iter().partition(|meta| meta.is("doc"));

        let doc = SettersDocConfig::from_docs_entries(docs)?;

        struct Parsed {
            name: Option<SpannedKey<proc_macro2::Ident>>,
            vis: Option<SpannedKey<winnow_syn::derive::Visibility>>,
            fns: SettersFnsConfig,
        }

        impl_from_meta! {
            impl [] Parsed [] [] {
                name: Option<SpannedKey<proc_macro2::Ident>> = [];
                vis: Option<SpannedKey<winnow_syn::derive::Visibility>> = [];
                fns: SettersFnsConfig = [flatten];
            }
        }

        let parsed: Parsed = Parsed::from_list(&remaining_meta)?;

        Ok(Self {
            name: parsed.name,
            vis: parsed.vis,
            fns: parsed.fns,
            doc,
        })
    }
}

#[derive(Debug, Default)]
pub(crate) struct SettersFnsConfig {
    /// Config for the setter that accepts the value of type T for a member of
    /// type `Option<T>` or with `#[builder(default)]`.
    ///
    /// By default, it's named `{member}` without any prefix or suffix.
    pub(crate) some_fn: Option<SpannedKey<ItemSigConfig>>,

    /// The setter that accepts the value of type `Option<T>` for a member of
    /// type `Option<T>` or with `#[builder(default)]`.
    ///
    /// By default, it's named `maybe_{member}`.
    pub(crate) option_fn: Option<SpannedKey<ItemSigConfig>>,
}

impl_from_meta! {
    impl [] SettersFnsConfig [] [] {
        some_fn: Option<SpannedKey<ItemSigConfig>> = [default with(parse_setter_fn) map(Some)];
        option_fn: Option<SpannedKey<ItemSigConfig>> = [default with(parse_setter_fn) map(Some)];
    }
}

#[derive(Debug, Default)]
pub(crate) struct SettersDocConfig {
    /// Overrides the content of the doc comments.
    pub(crate) content: Option<SpannedKey<Vec<winnow_syn::meta::Attribute>>>,

    /// Overrides the look of the default value showcase in the docs header.
    pub(crate) default: Option<SpannedKey<SettersDocDefaultConfig>>,
}

impl SettersDocConfig {
    fn from_docs_entries(docs: Vec<winnow_syn::meta::NestedMeta>) -> Result<Self> {
        let mut doc_config = None;
        let mut doc_content = None;

        for doc in docs {
            let delimiter = winnow_syn::meta::meta_group_tokens(&doc)
                .map(|(delimiter, _)| delimiter)
                .unwrap_or(proc_macro2::Delimiter::Parenthesis);
            match delimiter {
                proc_macro2::Delimiter::Parenthesis => {
                    if doc_config.is_some() {
                        bail!(
                            &doc.full_span,
                            "repeated `doc(...)` attribute is not allowed"
                        );
                    }
                    doc_config = Some(doc);
                }
                proc_macro2::Delimiter::Brace => {
                    if doc_content.is_some() {
                        bail!(
                            &doc.full_span,
                            "repeated `doc {{...}}` attribute is not allowed"
                        );
                    }
                    doc_content = Some(doc);
                }
                proc_macro2::Delimiter::Bracket => {
                    bail!(
                        &doc.full_span,
                        "wrong delimiter, expected doc(...) or doc {{...}}",
                    );
                }
                proc_macro2::Delimiter::None => {}
            }
        }

        struct Parsed {
            default: Option<SpannedKey<SettersDocDefaultConfig>>,
        }

        impl_from_meta! {
            impl [] Parsed [] [] {
                default: Option<SpannedKey<SettersDocDefaultConfig>> = [with(crate::parsing::parse_non_empty_paren_meta_list)];
            }
        }

        let config = doc_config
            .as_ref()
            .map(crate::parsing::parse_non_empty_paren_meta_list::<Parsed>)
            .transpose()?;

        let content = doc_content.as_ref().map(parse_docs).transpose()?;

        let mut me = Self {
            content,
            default: None,
        };

        if let Some(Parsed { default }) = config {
            me.default = default;
            // More keys may be added here in the future
        }

        Ok(me)
    }
}

#[derive(Debug, Default)]
pub(crate) struct SettersDocDefaultConfig {
    /// If `true`, the default value showcase in the docs header will be skipped.
    pub(crate) skip: Flag,
}

impl_from_meta! {
    impl [] SettersDocDefaultConfig [] [] {
        skip: Flag = [];
    }
}
