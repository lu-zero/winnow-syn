mod bon_crate_path;
mod const_;
mod docs;
mod item_sig;
mod simple_closure;
mod spanned_key;

pub(crate) use bon_crate_path::*;
pub(crate) use const_::*;
pub(crate) use docs::*;
pub(crate) use item_sig::*;
pub(crate) use simple_closure::*;
pub(crate) use spanned_key::*;

use crate::util::prelude::*;
use winnow_syn::meta::FromMeta;
use winnow_syn::meta::{NestedMeta, NestedMetaKind};
use winnow_syn::punctuated::Punctuated;

pub(crate) fn parse_non_empty_paren_meta_list<T: FromMeta>(meta: &NestedMeta) -> Result<T> {
    require_non_empty_paren_meta_list_or_name_value(meta)?;
    T::from_nested_meta(meta)
}

/// The span of an attribute's whole argument group, matching the joined
/// delimiter span upstream renders (compiler-provided, unlike `Span::join`).
pub(crate) fn attr_delim_join_span(attr: &winnow_syn::attrs::Attribute) -> Span {
    match attr.args_group() {
        Some(group) => group.span(),
        None => attr.span(),
    }
}

pub(crate) fn require_non_empty_paren_meta_list_or_name_value(meta: &NestedMeta) -> Result {
    match &meta.kind {
        NestedMetaKind::List(group) => {
            meta.require_parens_delim()?;

            // Token-level, like upstream: the list may hold non-meta tokens,
            // such as the type pattern in `on(&str, ...)`.
            if group.stream().is_empty() {
                bail!(&group.span(), "expected parameters in parentheses");
            }
        }
        NestedMetaKind::Flag => bail!(
            &meta.full_span,
            "this empty `{0}` attribute is unexpected; \
            remove it or pass parameters in parentheses: \
            `{0}(...)`",
            winnow_syn::meta::meta_path_to_string(meta)
        ),
        NestedMetaKind::Value(_) => {}
        _ => {}
    }

    Ok(())
}

/// Utility for parsing `with = ...` fields that allows to parse an arbitrary
/// sequence of items inside of parentheses.
pub(crate) fn parse_paren_meta_list_with_terminated(
    meta: &NestedMeta,
) -> Result<Punctuated<winnow_syn::generics::WherePredicate, ()>> {
    meta.require_parens_delim()?;

    let (_, tokens) = winnow_syn::meta::meta_group_tokens(meta)
        .ok_or_else(|| err!(&meta.full_span, "expected parameters in parentheses"))?;

    let predicates = winnow_syn::parse_stream(tokens, winnow_syn::generics::where_predicates)
        .map_err(crate::winnow_compat::winnow_error)?;

    let mut punctuated = Punctuated::new();
    for (i, predicate) in predicates.into_iter().enumerate() {
        if i > 0 {
            punctuated.push_punct(());
        }
        punctuated.push_value(predicate);
    }

    Ok(punctuated)
}

fn parse_path_mod_style(meta: &NestedMeta) -> Result<winnow_syn::path::Path> {
    let value = match &meta.kind {
        NestedMetaKind::Value(value) => value,
        _ => bail!(&meta.full_span, "expected a simple path, like `foo::bar`"),
    };

    winnow_syn::path::parse_path(value.tokens.clone()).map_err(crate::winnow_compat::winnow_error)
}
