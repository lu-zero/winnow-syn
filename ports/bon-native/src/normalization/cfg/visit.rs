use crate::util::prelude::*;
use winnow_syn::attrs::Attribute;
use winnow_syn::generics::GenericParam;
use winnow_syn::item::{FnArg, FnItem, ImplItem, Item, ItemKind, Signature};

pub(crate) fn visit_attrs(
    item: &mut Item,
    mut visit: impl FnMut(&mut Vec<Attribute>) -> Result<bool>,
) -> Result {
    VisitAttrs { visit: &mut visit }.visit_item(item)
}

struct VisitAttrs<'a, T> {
    visit: &'a mut T,
}

impl<T> VisitAttrs<'_, T>
where
    T: FnMut(&mut Vec<Attribute>) -> Result<bool>,
{
    fn visit(&mut self, attrs: &mut Vec<Attribute>) -> Result<bool> {
        (self.visit)(attrs)
    }

    fn visit_item(&mut self, item: &mut Item) -> Result {
        match &mut item.kind {
            ItemKind::Fn(fn_item) => self.visit_item_fn(&mut item.attrs, fn_item),
            ItemKind::Impl(impl_item) => self.visit_item_impl(&mut item.attrs, impl_item),
            _ => Ok(()),
        }
    }

    fn visit_item_fn(&mut self, attrs: &mut Vec<Attribute>, fn_item: &mut FnItem) -> Result {
        if !self.visit(attrs)? {
            bail!(
                &fn_item.span,
                "This code should never be executed if there is a `#[cfg(...)]` attribute \
                on the function itself, because if that cfg evaluates to `false`, \
                no other proc macro on the item should be called."
            )
        }

        self.visit_signature(&mut fn_item.sig)
    }

    fn visit_impl_item_fn(
        &mut self,
        attrs: &mut Vec<Attribute>,
        fn_item: &mut FnItem,
    ) -> Result<bool> {
        if !self.visit(attrs)? {
            return Ok(false);
        }

        self.visit_signature(&mut fn_item.sig)?;

        Ok(true)
    }

    fn visit_signature(&mut self, sig: &mut Signature) -> Result {
        sig.inputs.try_retain_mut(|arg| match arg {
            FnArg::Typed(arg) => self.visit(&mut arg.attrs),
            FnArg::Receiver(arg) => self.visit(&mut arg.attrs),
        })?;

        self.visit_generics(&mut sig.generics)?;

        let keep_variadic = match &mut sig.variadic {
            Some(variadic) => self.visit(&mut variadic.attrs)?,
            None => true,
        };
        if !keep_variadic {
            sig.variadic = None;
        }

        Ok(())
    }

    fn visit_generics(&mut self, generics: &mut winnow_syn::generics::Generics) -> Result {
        generics.params.try_retain_mut(|param| match param {
            GenericParam::Lifetime { attrs, .. }
            | GenericParam::Type { attrs, .. }
            | GenericParam::Const { attrs, .. } => self.visit(attrs),
        })?;

        Ok(())
    }

    fn visit_item_impl(&mut self, attrs: &mut Vec<Attribute>, impl_item: &mut ImplItem) -> Result {
        if !self.visit(attrs)? {
            bail!(
                &impl_item.span,
                "This code should never be executed if there is a `#[cfg(...)]` attribute \
                on the impl itself, because if that cfg evaluates to `false`, \
                no other proc macro on the item should be called."
            )
        }

        self.visit_generics(&mut impl_item.generics)?;

        impl_item
            .items
            .try_retain_mut(|item| match &mut item.kind {
                ItemKind::Fn(fn_item) => self.visit_impl_item_fn(&mut item.attrs, fn_item),
                _ => Ok(true),
            })?;

        Ok(())
    }
}
