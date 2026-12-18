use crate::util::prelude::*;
use winnow::Parser;
use winnow_syn::impl_from_meta;
use winnow_syn::meta::Flag;
use winnow_syn::meta::FromMeta;
use winnow_syn::visit::Visit;

#[derive(Debug)]
pub(crate) struct OnConfig {
    pub(crate) type_pattern: winnow_syn::ty::Type,
    pub(crate) into: Flag,
    pub(crate) overwritable: Flag,
    pub(crate) required: Flag,
    pub(crate) default: Flag,
    pub(crate) setters: OnSettersConfig,
}

#[derive(Debug, Default)]
pub(crate) struct OnSettersConfig {
    pub(crate) doc: OnSettersDocConfig,
}

impl_from_meta! {
    impl [] OnSettersConfig [] [] {
        doc: OnSettersDocConfig = [default with(crate::parsing::parse_non_empty_paren_meta_list)];
    }
}

#[derive(Debug, Default)]
pub(crate) struct OnSettersDocConfig {
    pub(crate) default: OnSettersDocDefaultConfig,
}

impl_from_meta! {
    impl [] OnSettersDocConfig [] [] {
        default: OnSettersDocDefaultConfig = [default with(crate::parsing::parse_non_empty_paren_meta_list)];
    }
}

#[derive(Debug, Default)]
pub(crate) struct OnSettersDocDefaultConfig {
    pub(crate) skip: Flag,
}

impl_from_meta! {
    impl [] OnSettersDocDefaultConfig [] [] {
        skip: Flag = [];
    }
}

fn parse_on_config(tokens: TokenStream) -> Result<OnConfig> {
    let all: Vec<proc_macro2::TokenTree> = tokens.into_iter().collect();
    let mut input: winnow_syn::Input<'_> = &all;

    let type_pattern =
        winnow_syn::ty::ty(&mut input).map_err(crate::winnow_compat::winnow_error)?;

    let comma_span = input
        .first()
        .map(proc_macro2::TokenTree::span)
        .unwrap_or_else(Span::call_site);

    winnow_syn::punct(',')
        .parse_next(&mut input)
        .map_err(crate::winnow_compat::winnow_error)?;

    let rest: TokenStream = input.iter().cloned().collect();

    struct Parsed {
        into: Flag,
        overwritable: Flag,
        required: Flag,
        default: Flag,
        setters: OnSettersConfig,
    }

    impl_from_meta! {
        impl [] Parsed [] [] {
            into: Flag = [];
            overwritable: Flag = [];
            required: Flag = [];
            default: Flag = [];
            setters: OnSettersConfig = [default with(crate::parsing::parse_non_empty_paren_meta_list)];
        }
    }

    if rest.is_empty() {
        return Err(err!(
            &comma_span,
            "expected at least one parameter after the comma in `on(type_pattern, ...)`",
        ));
    }

    let synthetic = winnow_syn::meta::parse_meta_list(quote_spanned!(comma_span=> on(#rest)))?;
    let synthetic = synthetic
        .into_iter()
        .next()
        .ok_or_else(|| err!(&comma_span, "expected `on(type_pattern, ...)`"))?;
    let parsed: Parsed = crate::parsing::parse_non_empty_paren_meta_list(&synthetic)?;

    if !cfg!(feature = "experimental-overwritable") && parsed.overwritable.is_present() {
        return Err(err!(
            &parsed.overwritable.span(),
            "🔬 `overwritable` attribute is experimental and requires \
             \"experimental-overwritable\" cargo feature to be enabled; \
             we would be glad to make this attribute stable if you find it useful; \
             please leave a 👍 reaction under the issue https://github.com/elastio/bon/issues/149 \
             to help us measure the demand for this feature; it would be \
             double-awesome if you could also describe your use case in \
             a comment under the issue for us to understand how it's used \
             in practice",
        ));
    }

    struct FindAttr {
        attr: Option<Span>,
    }

    impl<'ast> Visit<'ast> for FindAttr {
        fn visit_attribute(&mut self, attr: &'ast winnow_syn::attrs::Attribute) {
            self.attr.get_or_insert(attr.span());
        }
    }

    let mut find_attr = FindAttr { attr: None };
    find_attr.visit_type(&type_pattern);

    if let Some(attr) = find_attr.attr {
        return Err(err!(
            &attr,
            "nested attributes are not allowed in the type pattern of \
            #[builder(on(type_pattern, ...))]",
        ));
    }

    // The validation is done in the process of matching the types. To make
    // sure that matching traverses the full pattern we match it with itself.
    let type_pattern_matches_itself = type_pattern.matches(&type_pattern)?;

    assert!(
        type_pattern_matches_itself,
        "BUG: the type pattern does not match itself: {type_pattern:#?}"
    );

    Ok(OnConfig {
        type_pattern,
        into: parsed.into,
        overwritable: parsed.overwritable,
        required: parsed.required,
        default: parsed.default,
        setters: parsed.setters,
    })
}

impl FromMeta for OnConfig {
    fn from_nested_meta(meta: &winnow_syn::meta::NestedMeta) -> Result<Self> {
        let (_, tokens) = winnow_syn::meta::meta_group_tokens(meta).ok_or_else(|| {
            err!(
                &meta.full_span,
                "expected an attribute of form `on(type_pattern, ...)`"
            )
        })?;

        parse_on_config(tokens)
    }
}
