use crate::util::prelude::*;
use winnow_syn::item::{FnItem, Item, Receiver};
use winnow_syn::path::Path;
use winnow_syn::ty::Type;
use winnow_syn::visit_mut::VisitMut;

pub(crate) struct NormalizeSelfTy<'a> {
    pub(crate) self_ty: &'a winnow_syn::ty::Type,
}

impl<'a> NormalizeSelfTy<'a> {
    pub(crate) fn visit_winnow_impl_mut(&mut self, item: &mut winnow_syn::item::ImplItem) {
        WinnowNormalizeSelfTy {
            self_ty: self.self_ty,
        }
        .visit_item_impl_mut(item);
    }

    pub(crate) fn visit_winnow_type_mut(&mut self, ty: &mut winnow_syn::ty::Type) {
        WinnowNormalizeSelfTy {
            self_ty: self.self_ty,
        }
        .visit_type_mut(ty);
    }

    pub(crate) fn visit_derive_input_mut(
        &mut self,
        item: &mut winnow_syn::derive::DeriveInput,
    ) -> Result<()> {
        WinnowNormalizeSelfTy {
            self_ty: self.self_ty,
        }
        .visit_derive_input_mut(item);
        Ok(())
    }
}

struct WinnowNormalizeSelfTy<'a> {
    self_ty: &'a Type,
}

impl VisitMut for WinnowNormalizeSelfTy<'_> {
    fn visit_item_mut(&mut self, _item: &mut Item) {
        // Don't recurse into nested items because `Self` isn't available there.
    }

    fn visit_receiver_mut(&mut self, _receiver: &mut Receiver) {
        // Don't recurse into the receiver. Keep it at `Self` as it was.
        // We normalize `Self` at a later stage. This is to keep the code
        // generated via `quote!()` using the simpler syntax of `self` without
        // an explicit type annotation, which requires that receiver's type
        // is left intact during normalization here.
    }

    fn visit_impl_item_fn_mut(&mut self, fn_item: &mut FnItem) {
        // We are interested only in signatures of functions. Don't recurse
        // into the function's block.
        self.visit_signature_mut(&mut fn_item.sig);
    }

    // TODO: this isn't all. We need to replace `Self` references in const generics
    // expressions as well.

    fn visit_type_mut(&mut self, ty: &mut Type) {
        winnow_syn::visit_mut::visit_type_mut(self, ty);

        match ty {
            Type::SelfType(_) => *ty = self.self_ty.clone(),
            Type::Path(path) if path.is_ident("Self") => *ty = self.self_ty.clone(),
            _ => {}
        }
    }

    fn visit_type_path_mut(&mut self, path: &mut Path) {
        winnow_syn::visit_mut::visit_type_path_mut(self, path);

        let is_self_projection = path.qself.is_none()
            && path.segments.first().is_some_and(|s| s.ident == "Self")
            && path.segments.len() > 1;

        if !is_self_projection {
            return;
        }

        let span = path.segments[0].ident.span();
        path.segments.remove(0);

        path.qself = Some(Box::new(winnow_syn::path::QSelf {
            ty: Box::new(self.self_ty.clone()),
            trait_: None,
            span,
        }));
    }
}
