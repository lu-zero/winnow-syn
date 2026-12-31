use super::builder_gen::TopLevelConfig;
use super::builder_gen::input_fn::{FnInputCtx, FnInputCtxParams, ImplCtx};
use super::builder_gen::{MacroOutput, StartFnGenerics};
use crate::normalization::{GenericsNamespace, SyntaxVariant};
use crate::parsing::BonCratePath;
use crate::util::prelude::*;
use std::rc::Rc;
use winnow_syn::impl_from_meta;
use winnow_syn::item::{ImplItem, Item, ItemKind};

pub(crate) struct ImplInputParams {
    /// Overrides the path to the `bon` crate. This is useful when the macro is
    /// wrapped in another macro that also reexports `bon`.
    bon: BonCratePath,
}

impl_from_meta! {
    impl [] ImplInputParams [] [] {
        "crate" bon: BonCratePath = [default];
    }
}

pub(crate) fn generate(impl_params: &ImplInputParams, mut orig_item: Item) -> Result<TokenStream> {
    let orig_impl_block = match &orig_item.kind {
        ItemKind::Impl(impl_item) => impl_item,
        _ => {
            bail!(
                &orig_item.span,
                "`#[bon]` attribute is expected to be placed on an `impl` block \
                 but it was placed on other syntax instead"
            )
        }
    };

    let mut namespace = GenericsNamespace::default();
    namespace.visit_winnow_impl(orig_impl_block);

    if let Some(trait_path) = &orig_impl_block.trait_ {
        bail!(trait_path, "Impls of traits are not supported yet");
    }

    let (builder_fns, other_items): (Vec<_>, Vec<_>) =
        std::mem::take(&mut impl_block_mut(&mut orig_item)?.items)
            .into_iter()
            .partition(|item| {
                let fn_item = match &item.kind {
                    ItemKind::Fn(fn_item) => fn_item,
                    _ => return false,
                };
                let _ = fn_item;

                item.attrs.iter().any(|attr| attr.path() == "builder")
            });

    if builder_fns.is_empty() {
        return Err(no_builder_attrs_error(&other_items));
    }

    impl_block_mut(&mut orig_item)?.items = builder_fns;

    // We do this back-and-forth with normalizing various syntax and saving original
    // to provide cleaner code generation that is easier to consume for IDEs and for
    // rust-analyzer specifically.
    //
    // For codegen logic we would like to have everything normalized. For example, we
    // want to assume `Self` is replaced with the original type and all lifetimes are
    // named, and `impl Traits` are desugared into type parameters.
    //
    // However, in output code we want to preserve existing `Self` references to make
    // sure rust-analyzer highlights them properly. If we just strip `Self` from output
    // code, then rust-analyzer won't be able to associate what `Self` token maps to in
    // the input. It would highlight `Self` as an "unresolved symbol"
    let mut norm_item = orig_item.clone();

    let norm_impl_block = impl_block_mut(&mut norm_item)?;

    crate::normalization::NormalizeLifetimes::new(&namespace)
        .visit_winnow_impl_mut(norm_impl_block);

    crate::normalization::NormalizeImplTraits::new(&namespace)
        .visit_winnow_impl_mut(norm_impl_block);

    // Retain a variant of the impl block without the normalized `Self` mentions.
    // This way we preserve the original code that the user wrote with `Self` mentions
    // as much as possible, therefore IDE's are able to provide correct syntax highlighting
    // for `Self` mentions, because they aren't removed from the generated code output
    let mut norm_selfful_item = norm_item.clone();

    let norm_impl_block = impl_block_mut(&mut norm_item)?;
    let self_ty = norm_impl_block.self_ty.clone();

    crate::normalization::NormalizeSelfTy { self_ty: &self_ty }
        .visit_winnow_impl_mut(norm_impl_block);

    let norm_impl_block = impl_block(&norm_item)?;

    let impl_ctx = Rc::new(ImplCtx {
        self_ty: Box::new(norm_impl_block.self_ty.clone()),
        generics: norm_impl_block.generics.clone(),
        allow_attrs: orig_item
            .attrs
            .iter()
            .filter_map(|attr| attr.to_allow())
            .collect(),
    });

    let orig_impl_block = impl_block(&orig_item)?;

    let outputs = orig_impl_block
        .items
        .iter()
        .cloned()
        .zip(norm_impl_block.items.iter().cloned())
        .map(|(orig_item, norm_item)| {
            let mut config = TopLevelConfig::parse_for_fn(&orig_item, None)?;

            if let BonCratePath::Explicit(_, span) = config.bon {
                bail!(
                    &span,
                    "`crate` parameter should be specified via `#[bon(crate = path::to::bon)]` \
                    when impl block syntax is used; no need to specify it in the method's \
                    `#[builder]` attribute"
                );
            }

            config.bon.clone_from(&impl_params.bon);

            let fn_item = SyntaxVariant {
                orig: orig_item,
                norm: norm_item,
            };

            let ctx = FnInputCtx::new(FnInputCtxParams {
                namespace: &namespace,
                fn_item,
                impl_ctx: Some(impl_ctx.clone()),
                config,
            })?;

            let adapted_fn = ctx.adapted_fn()?;
            let warnings = ctx.warnings();

            let MacroOutput {
                start_fn,
                impl_generics: _,
                mut other_items,
            } = ctx.into_builder_gen_ctx()?.output(StartFnGenerics::OnFn)?;
            other_items.extend(warnings);

            // The impl block assembles its items as syntax trees, so re-parse.
            let start_fn_item: Item = winnow_syn::parse_quote!(#start_fn);

            Result::<_>::Ok((adapted_fn, start_fn_item, other_items))
        })
        .collect::<Result<Vec<_>>>()?;

    let new_impl_items = outputs
        .iter()
        .flat_map(|(adapted_fn, start_fn, _)| [adapted_fn.clone(), start_fn.clone()]);

    let norm_selfful_impl_block = impl_block_mut(&mut norm_selfful_item)?;

    norm_selfful_impl_block.items = other_items;
    norm_selfful_impl_block.items.extend(new_impl_items);

    let other_items = outputs.iter().map(|(_, _, other_items)| other_items);

    Ok(quote! {
        // Keep the original impl block at the top. It seems like rust-analyzer
        // does better job of highlighting syntax when it is here. Assuming
        // this is because rust-analyzer prefers the first occurrence of the
        // span when highlighting.
        //
        // See this issue for details: https://github.com/rust-lang/rust-analyzer/issues/18438
        #norm_selfful_item

        #(#other_items)*
    })
}

fn no_builder_attrs_error(other_items: &[Item]) -> Error {
    let builder_like_err = other_items.iter().find_map(|item| {
        let fn_item = match &item.kind {
            ItemKind::Fn(fn_item) => fn_item,
            _ => return None,
        };
        let _ = fn_item;

        let builder_like = item
            .attrs
            .iter()
            .find(|attr| attr.path().ends_with("builder"))?;

        let builder_like_str = builder_like
            .path_ast()
            .segments
            .iter()
            .map(ToString::to_string)
            .collect::<Vec<_>>()
            .join("::");
        let builder_like_prefix = builder_like_str
            .strip_suffix("builder")
            .unwrap_or(&builder_like_str);

        Some(err!(
            &builder_like.path_ast().span,
            "#[bon] macro found no #[builder] attributes in the impl block, but \
            it looks like this attribute was meant for #[bon]; note that #[bon] \
            expects a bare #[builder] attribute without the `{builder_like_prefix}` \
            prefix; #[builder] acts as a simple config attribute for the active \
            #[bon] attribute in impl blocks; more info on inert vs active attributes: \
            https://doc.rust-lang.org/reference/attributes.html#active-and-inert-attributes"
        ))
    });

    if let Some(err) = builder_like_err {
        return err;
    }

    err!(
        &Span::call_site(),
        "there are no #[builder] functions in the impl block, so there is no \
        need for a #[bon] attribute here"
    )
}

/// The `impl` block of `item`, or an internal error if it changed kind.
///
/// `generate` checks the kind before using these, so the error is
/// unreachable; it keeps a malformed AST from panicking the macro.
fn impl_block(item: &Item) -> Result<&ImplItem> {
    match &item.kind {
        ItemKind::Impl(impl_item) => Ok(impl_item),
        _ => Err(err!(&item.span, "internal error: expected an `impl` block")),
    }
}

fn impl_block_mut(item: &mut Item) -> Result<&mut ImplItem> {
    let span = item.span;
    match &mut item.kind {
        ItemKind::Impl(impl_item) => Ok(impl_item),
        _ => Err(err!(&span, "internal error: expected an `impl` block")),
    }
}
