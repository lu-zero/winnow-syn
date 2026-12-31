use crate::parsing::SpannedKey;
use crate::util::prelude::*;
use winnow_syn::impl_from_meta;
use winnow_syn::meta::FromMeta;

#[derive(Debug, Default)]
pub(crate) struct GetterConfig {
    pub(crate) name: Option<SpannedKey<proc_macro2::Ident>>,
    pub(crate) vis: Option<SpannedKey<winnow_syn::derive::Visibility>>,
    pub(crate) docs: Option<SpannedKey<Vec<winnow_syn::meta::Attribute>>>,

    /// Returns `&T` if [`None`]
    pub(crate) kind: Option<SpannedKey<GetterKind>>,
}

#[derive(Debug)]
pub(crate) enum GetterKind {
    /// Returns `T` via [`Copy`]
    Copy,

    /// Returns `T` via [`Clone`]
    Clone,

    /// Returns `&<T as Deref>::Target`.
    /// If the type is `None`, it will be inferred from the member's type.
    Deref(Option<Box<winnow_syn::ty::Type>>),
}

impl FromMeta for GetterConfig {
    fn from_nested_meta(meta: &winnow_syn::meta::NestedMeta) -> Result<Self> {
        if matches!(meta.kind, winnow_syn::meta::NestedMetaKind::Flag) {
            return Ok(Self::default());
        }

        // Reject empty parens such as `#[builder(getter())]`
        crate::parsing::require_non_empty_paren_meta_list_or_name_value(meta)?;

        // Nested `Parsed` struct used as a helper for parsing the verbose form
        struct Parsed {
            name: Option<SpannedKey<proc_macro2::Ident>>,
            vis: Option<SpannedKey<winnow_syn::derive::Visibility>>,
            docs: Option<SpannedKey<Vec<winnow_syn::meta::Attribute>>>,
            copy: Option<SpannedKey<()>>,
            clone: Option<SpannedKey<()>>,
            deref: Option<SpannedKey<Option<Box<winnow_syn::ty::Type>>>>,
        }

        impl_from_meta! {
            impl [] Parsed [] [] {
                name: Option<SpannedKey<proc_macro2::Ident>> = [];
                vis: Option<SpannedKey<winnow_syn::derive::Visibility>> = [];
                "doc" docs: Option<SpannedKey<Vec<winnow_syn::meta::Attribute>>> = [default with(parse_docs) map(Some)];
                copy: Option<SpannedKey<()>> = [];
                clone: Option<SpannedKey<()>> = [];
                deref: Option<SpannedKey<Option<Box<winnow_syn::ty::Type>>>> = [default with(parse_deref) map(Some)];
            }
        }

        let Parsed {
            name,
            vis,
            docs,
            copy,
            clone,
            deref,
        } = Parsed::from_nested_meta(meta)?;

        let kinds = [
            copy.map(|cfg| cfg.with_value(GetterKind::Copy)),
            clone.map(|cfg| cfg.with_value(GetterKind::Clone)),
            deref.map(|ty| ty.map_value(GetterKind::Deref)),
        ];

        let kinds = kinds.into_iter().flatten().collect::<Vec<_>>();

        if let [kind1, kind2, ..] = kinds.as_slice() {
            bail!(
                &kind1.key,
                "`{}` can't be specified together with `{}`",
                kind1.key,
                kind2.key
            );
        }

        let kind = kinds.into_iter().next();

        Ok(Self {
            name,
            vis,
            docs,
            kind,
        })
    }
}

fn parse_docs(
    meta: &winnow_syn::meta::NestedMeta,
) -> Result<SpannedKey<Vec<winnow_syn::meta::Attribute>>> {
    let docs = crate::parsing::parse_docs(meta)?;
    crate::parsing::reject_self_mentions_in_docs("builder struct's impl block", &docs.value)?;
    Ok(docs)
}

fn parse_deref(
    meta: &winnow_syn::meta::NestedMeta,
) -> Result<SpannedKey<Option<Box<winnow_syn::ty::Type>>>> {
    use winnow_syn::meta::NestedMetaKind;

    let value = match &meta.kind {
        NestedMetaKind::Value(_) => bail!(
            &meta.full_span,
            "expected `getter(deref)` or `getter(deref(...))` syntax"
        ),
        NestedMetaKind::Flag => None,
        NestedMetaKind::List(_) => {
            let (_, tokens) = winnow_syn::meta::meta_group_tokens(meta)
                .ok_or_else(|| err!(&meta.full_span, "expected `getter(deref(...))`"))?;
            Some(Box::new(
                winnow_syn::ty::parse_type(tokens).map_err(crate::winnow_compat::winnow_error)?,
            ))
        }
        _ => bail!(
            &meta.full_span,
            "expected `getter(deref)` or `getter(deref(...))` syntax"
        ),
    };

    let key = meta
        .path
        .ident()
        .cloned()
        .ok_or_else(|| err!(&meta.path, "expected an unqualified identifier"))?;

    Ok(SpannedKey { key, value })
}
