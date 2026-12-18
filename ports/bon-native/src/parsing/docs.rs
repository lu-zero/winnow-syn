use super::SpannedKey;
use crate::util::prelude::*;
use winnow_syn::attrs::Attribute;
use winnow_syn::meta::NestedMeta;

pub(crate) fn parse_docs(meta: &NestedMeta) -> Result<SpannedKey<Vec<Attribute>>> {
    meta.require_curly_braces_delim()?;

    let (_, tokens) = winnow_syn::meta::meta_group_tokens(meta)
        .ok_or_else(|| err!(&meta.full_span, "expected `doc {{ ... }}`"))?;

    let attrs = winnow_syn::parse_stream(tokens, winnow_syn::attrs::attributes)
        .map_err(crate::winnow_compat::winnow_error)?;

    for attr in &attrs {
        if !attr.is_doc() {
            bail!(&attr.span(), "expected a doc comment");
        }
    }

    let key = meta
        .path
        .ident()
        .cloned()
        .ok_or_else(|| err!(&meta.path, "expected an unqualified identifier"))?;

    Ok(SpannedKey { key, value: attrs })
}

/// Validates the docs for the presence of `Self` mentions to prevent users from
/// shooting themselves in the foot where they would think that `Self` resolves
/// to the current item the docs were placed on, when in fact the docs are moved
/// to a different context where `Self` has a different meaning.
pub(crate) fn reject_self_mentions_in_docs(context: &'static str, attrs: &[Attribute]) -> Result {
    for attr in attrs {
        let Some(doc) = attr.doc_text() else {
            continue;
        };

        let doc = doc.to_string();

        let self_references = ["[`Self`]", "[Self]"];

        if self_references
            .iter()
            .any(|self_ref| doc.contains(self_ref))
        {
            bail!(
                &attr.span(),
                "the documentation should not reference `Self` because it will \
                be moved to the {context} where `Self` changes meaning, which \
                may confuse the reader of this code; use explicit type names instead.",
            );
        }
    }

    Ok(())
}
