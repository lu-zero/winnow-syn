mod generics;
mod on;

pub(crate) use generics::GenericsConfig;
pub(crate) use on::OnConfig;

use crate::parsing::{BonCratePath, ItemSigConfig, ItemSigConfigParsing, SpannedKey};
use crate::util::prelude::*;
use winnow_syn::Ident;
use winnow_syn::impl_from_meta;
use winnow_syn::item::Item;
use winnow_syn::meta::Flag;
use winnow_syn::meta::FromMeta;

fn parse_finish_fn(meta: &winnow_syn::meta::NestedMeta) -> Result<ItemSigConfig> {
    ItemSigConfigParsing::new(meta, Some("builder struct's impl block")).parse()
}

fn parse_builder_type(meta: &winnow_syn::meta::NestedMeta) -> Result<ItemSigConfig> {
    ItemSigConfigParsing::new(meta, Some("builder struct")).parse()
}

fn parse_state_mod(meta: &winnow_syn::meta::NestedMeta) -> Result<ItemSigConfig> {
    ItemSigConfigParsing::new(meta, Some("builder's state module")).parse()
}

fn parse_start_fn(meta: &winnow_syn::meta::NestedMeta) -> Result<ItemSigConfig> {
    ItemSigConfigParsing::new(meta, None).parse()
}

#[derive(Debug)]
pub(crate) struct TopLevelConfig {
    /// Specifies whether the generated functions should be `const`.
    ///
    /// It is skipped because `const` is a keyword, that
    /// can't be parsed as a `proc_macro2::Ident` and therefore as a meta item.
    /// We manually parse it from the beginning `builder(...)`.
    pub(crate) const_: Option<Span>,

    /// Overrides the path to the `bon` crate. This is useful when the macro is
    /// wrapped in another macro that also reexports `bon`.
    pub(crate) bon: BonCratePath,

    pub(crate) start_fn: ItemSigConfig,

    pub(crate) finish_fn: ItemSigConfig,

    pub(crate) builder_type: ItemSigConfig,

    pub(crate) state_mod: ItemSigConfig,

    pub(crate) on: Vec<OnConfig>,

    /// Specifies the derives to apply to the builder.
    pub(crate) derive: DerivesConfig,

    /// Specifies configuration for generic parameter conversion methods.
    pub(crate) generics: Option<SpannedKey<GenericsConfig>>,
}

impl_from_meta! {
    impl [] TopLevelConfig [] [] {
        const_: Option<Span> = [skip];
        "crate" bon: BonCratePath = [default];
        start_fn: ItemSigConfig = [default with(parse_start_fn)];
        finish_fn: ItemSigConfig = [default with(parse_finish_fn)];
        builder_type: ItemSigConfig = [default with(parse_builder_type)];
        state_mod: ItemSigConfig = [default with(parse_state_mod)];
        on: Vec<OnConfig> = [multiple with(crate::parsing::parse_non_empty_paren_meta_list)];
        derive: DerivesConfig = [default with(crate::parsing::parse_non_empty_paren_meta_list)];
        generics: Option<SpannedKey<GenericsConfig>> = [default with(crate::parsing::parse_non_empty_paren_meta_list)];
    }
}

impl TopLevelConfig {
    pub(crate) fn parse_for_fn(fn_item: &Item, config: Option<TokenStream>) -> Result<Self> {
        let other_configs = fn_item
            .attrs
            .iter()
            .filter(|attr| attr.path() == "builder")
            .map(|attr| match attr.args() {
                Some(args) if args.is_empty() => {
                    bail!(
                        &crate::parsing::attr_delim_join_span(attr),
                        "expected parameters in parentheses"
                    )
                }
                Some(args) => Ok(args.iter().cloned().collect()),
                None => Ok(TokenStream::new()),
            });

        let configs = config
            .map(Ok)
            .into_iter()
            .chain(other_configs)
            .collect::<Result<Vec<_>>>()?;

        let me = Self::parse_for_any(configs)?;

        if me.start_fn.name.is_none() {
            let ItemSigConfig { name: _, vis, docs } = &me.start_fn;

            let unexpected_param = None
                .or_else(|| vis.as_ref().map(SpannedKey::key))
                .or_else(|| docs.as_ref().map(SpannedKey::key));

            if let Some(unexpected_param) = unexpected_param {
                bail!(
                    unexpected_param,
                    "#[builder(start_fn({unexpected_param}))] requires that you \
                    also specify #[builder(start_fn(name))] which makes the starting \
                    function not to replace the positional function under the #[builder] \
                    attribute; by default (without the explicit #[builder(start_fn(name))]) \
                    the name, visibility and documentation of the positional \
                    function are all copied to the starting function, and the positional \
                    function under the #[builder] attribute becomes private with \
                    #[doc(hidden)] and it's renamed (the name is not guaranteed \
                    to be stable) to make it inaccessible even within the current module",
                );
            }
        }

        Ok(me)
    }

    pub(crate) fn parse_for_struct(configs: Vec<TokenStream>) -> Result<Self> {
        Self::parse_for_any(configs)
    }

    fn parse_for_any(mut configs: Vec<TokenStream>) -> Result<Self> {
        fn parse_const_prefix(tokens: TokenStream) -> Result<(Option<Span>, TokenStream)> {
            use winnow::Parser;

            let all: Vec<proc_macro2::TokenTree> = tokens.into_iter().collect();
            let mut input: winnow_syn::Input<'_> = &all;

            let is_const = matches!(
                input.first(),
                Some(proc_macro2::TokenTree::Ident(ident)) if ident == "const"
            );

            let const_ = if is_const {
                let ident = winnow_syn::keyword("const")
                    .parse_next(&mut input)
                    .map_err(crate::winnow_compat::winnow_error)?;

                if !input.is_empty() {
                    winnow_syn::punct(',')
                        .parse_next(&mut input)
                        .map_err(crate::winnow_compat::winnow_error)?;
                }

                Some(ident.span())
            } else {
                None
            };

            let rest = input.iter().cloned().collect();
            Ok((const_, rest))
        }

        // Try to parse the first token of the first config as `const` token.
        // We have to do this manually because `syn` doesn't support parsing
        // keywords in meta keys. Yeah, unfortunately it means that
        // the users must ensure they place `const` right at the beginning of
        // their `#[builder(...)]` attributes.
        let mut const_ = None;

        if let Some(config) = configs.first_mut() {
            (const_, *config) = parse_const_prefix(std::mem::take(config))?;
        }

        let configs = configs
            .into_iter()
            .map(winnow_syn::meta::parse_meta_list)
            .collect::<Result<Vec<_>, _>>()?
            .into_iter()
            .flatten()
            .collect::<Vec<_>>();

        // This is a temporary hack. We only allow `on(_, required)` as the
        // first `on(...)` clause. Instead we should implement an extended design:
        // https://github.com/elastio/bon/issues/152
        let mut on_configs = configs
            .iter()
            .enumerate()
            .filter_map(|(i, meta)| {
                let is_list = matches!(meta.kind, winnow_syn::meta::NestedMetaKind::List(_));
                (meta.is("on") && is_list).then_some((i, meta))
            })
            .peekable();

        while let Some((i, _)) = on_configs.next() {
            if let Some((j, next_on)) = on_configs.peek()
                && *j != i + 1
            {
                bail!(
                    &next_on.full_span,
                    "this `on(...)` clause is out of order; all `on(...)` \
                     clauses must be consecutive; there shouldn't be any \
                     other parameters between them",
                )
            }
        }

        let me = Self {
            const_,
            ..Self::from_list(&configs)?
        };

        if let Some(generics) = &me.generics
            && generics.setters.is_some()
            && let Some(const_) = &me.const_
        {
            bail!(
                const_,
                "`generics(setters(...))` cannot be used together with `const` \
                 functions; if you have a use case for this, consider opening an \
                 issue to discuss it!"
            );
        }

        if let Some(on) = me.on.iter().skip(1).find(|on| on.required.is_present()) {
            bail!(
                &on.required.span(),
                "`required` can only be specified in the first `on(...)` clause; \
                this restriction may be lifted in the future",
            );
        }

        if let Some(first_on) = me.on.first().filter(|on| on.required.is_present())
            && !matches!(first_on.type_pattern, winnow_syn::ty::Type::Infer(_))
        {
            bail!(
                &first_on.type_pattern,
                "`required` can only be used with the wildcard type pattern \
                 i.e. `on(_, required)`; this restriction may be lifted in the future",
            );
        }

        Ok(me)
    }
}

#[derive(Debug, Clone, Default)]
pub(crate) struct DerivesConfig {
    pub(crate) clone: Option<DeriveConfig>,

    pub(crate) debug: Option<DeriveConfig>,

    pub(crate) into: Flag,

    pub(crate) into_future: Option<IntoFutureConfig>,
}

impl_from_meta! {
    impl [] DerivesConfig [] [] {
        "Clone" clone: Option<DeriveConfig> = [];
        "Debug" debug: Option<DeriveConfig> = [];
        "Into" into: Flag = [];
        "IntoFuture" into_future: Option<IntoFutureConfig> = [];
    }
}

#[derive(Debug, Clone, Default)]
pub(crate) struct DeriveConfig {
    pub(crate) bounds:
        Option<winnow_syn::punctuated::Punctuated<winnow_syn::generics::WherePredicate, ()>>,
}

#[derive(Debug, Clone)]
pub(crate) struct IntoFutureConfig {
    pub(crate) box_ident: Ident,
    pub(crate) is_send: bool,
}

impl FromMeta for IntoFutureConfig {
    fn from_nested_meta(meta: &winnow_syn::meta::NestedMeta) -> Result<Self> {
        use winnow::Parser;

        meta.require_parens_delim()?;

        let (_, tokens) = winnow_syn::meta::meta_group_tokens(meta).ok_or_else(|| {
            err!(
                &meta.full_span,
                "expected an attribute of form `IntoFuture(Box, ...)`"
            )
        })?;

        let all: Vec<proc_macro2::TokenTree> = tokens.into_iter().collect();
        let mut input: winnow_syn::Input<'_> = &all;

        let box_ident = winnow_syn::ident
            .parse_next(&mut input)
            .map_err(crate::winnow_compat::winnow_error)?;

        if box_ident != "Box" {
            bail!(
                &box_ident.span(),
                "expected `Box` as the first argument, only boxed futures are supported"
            );
        }

        let is_send = if matches!(
            input.first(),
            Some(proc_macro2::TokenTree::Punct(punct)) if punct.as_char() == ','
        ) {
            winnow_syn::punct(',')
                .parse_next(&mut input)
                .map_err(crate::winnow_compat::winnow_error)?;

            if matches!(
                input.first(),
                Some(proc_macro2::TokenTree::Punct(punct)) if punct.as_char() == '?'
            ) {
                winnow_syn::punct('?')
                    .parse_next(&mut input)
                    .map_err(crate::winnow_compat::winnow_error)?;
                let send_ident = winnow_syn::ident
                    .parse_next(&mut input)
                    .map_err(crate::winnow_compat::winnow_error)?;
                if send_ident != "Send" {
                    bail!(&send_ident.span(), "expected `Send` after ?");
                }
                false
            } else {
                let span = input
                    .first()
                    .map(proc_macro2::TokenTree::span)
                    .unwrap_or_else(Span::call_site);
                bail!(&span, "expected `?Send` as the second argument");
            }
        } else {
            true
        };

        if !input.is_empty() {
            bail!(&meta.full_span, "unexpected tokens after arguments");
        }

        Ok(Self { box_ident, is_send })
    }
}

impl FromMeta for DeriveConfig {
    fn from_nested_meta(meta: &winnow_syn::meta::NestedMeta) -> Result<Self> {
        if matches!(meta.kind, winnow_syn::meta::NestedMetaKind::Flag) {
            return Ok(Self { bounds: None });
        }

        meta.require_parens_delim()?;

        struct Parsed {
            bounds: winnow_syn::punctuated::Punctuated<winnow_syn::generics::WherePredicate, ()>,
        }

        impl_from_meta! {
            impl [] Parsed [] [] {
                bounds: winnow_syn::punctuated::Punctuated<winnow_syn::generics::WherePredicate, ()> = [with(crate::parsing::parse_paren_meta_list_with_terminated)];
            }
        }

        let Parsed { bounds } = Parsed::from_nested_meta(meta)?;

        Ok(Self {
            bounds: Some(bounds),
        })
    }
}
