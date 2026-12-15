use super::GenericsNamespace;
use winnow_syn::generics::{GenericParam, Generics};
use winnow_syn::item::{FnArg, Item};
use winnow_syn::path::{GenericArgs, Path, PathSegment};
use winnow_syn::ty::Type;
use winnow_syn::visit_mut::VisitMut;

pub(crate) struct NormalizeImplTraits<'a> {
    namespace: &'a GenericsNamespace,
}

impl<'a> NormalizeImplTraits<'a> {
    pub(crate) fn new(namespace: &'a GenericsNamespace) -> Self {
        Self { namespace }
    }

    pub(crate) fn visit_winnow_impl_mut(&mut self, item: &mut winnow_syn::item::ImplItem) {
        WinnowNormalizeImplTraits {
            namespace: self.namespace,
        }
        .visit_item_impl_mut(item);
    }

    pub(crate) fn visit_winnow_item_mut(&mut self, item: &mut winnow_syn::item::Item) {
        if let winnow_syn::item::ItemKind::Fn(fn_item) = &mut item.kind {
            WinnowNormalizeImplTraits {
                namespace: self.namespace,
            }
            .visit_item_fn_mut(fn_item);
        }
    }
}

struct WinnowNormalizeImplTraits<'a> {
    namespace: &'a GenericsNamespace,
}

impl VisitMut for WinnowNormalizeImplTraits<'_> {
    fn visit_impl_item_fn_mut(&mut self, fn_item: &mut winnow_syn::item::FnItem) {
        // We are interested only in signatures of functions. Don't recurse
        // into the function's block.
        self.visit_signature_mut(&mut fn_item.sig);
    }

    fn visit_signature_mut(&mut self, signature: &mut winnow_syn::item::Signature) {
        let mut visitor = AssignTypeParams {
            base: self,
            generics: &mut signature.generics,
            next_type_param_index: 1,
        };

        for arg in &mut signature.inputs {
            visitor.visit_fn_arg_mut(arg);
        }
    }
}

struct AssignTypeParams<'a, 'b> {
    base: &'a mut WinnowNormalizeImplTraits<'b>,
    generics: &'a mut Generics,
    next_type_param_index: usize,
}

impl VisitMut for AssignTypeParams<'_, '_> {
    fn visit_item_mut(&mut self, _item: &mut Item) {
        // Don't recurse into nested items because `impl Trait` isn't available there.
    }

    fn visit_signature_mut(&mut self, signature: &mut winnow_syn::item::Signature) {
        for arg in &mut signature.inputs {
            let ty = match arg {
                FnArg::Receiver(arg) => match &mut arg.ty {
                    Some(ty) => ty,
                    None => continue,
                },
                FnArg::Typed(arg) => &mut arg.ty,
                FnArg::Variadic(_) => continue,
            };

            self.visit_type_mut(ty);
        }
    }

    fn visit_type_mut(&mut self, ty: &mut Type) {
        winnow_syn::visit_mut::visit_type_mut(self, ty);

        if !matches!(ty, Type::ImplTrait(_)) {
            return;
        }

        let index = self.next_type_param_index;
        self.next_type_param_index += 1;

        let type_param = self.base.namespace.unique_ident(format!("I{index}"));

        let type_path = Type::Path(Path {
            leading_colon: false,
            qself: None,
            segments: vec![PathSegment {
                ident: type_param.clone(),
                args: GenericArgs::default(),
            }],
        });

        let impl_trait = std::mem::replace(ty, type_path.clone());

        let Type::ImplTrait(bounds) = impl_trait else {
            unreachable!("BUG: code higher validated that this is impl trait");
        };

        self.generics.params.push(GenericParam::Type {
            attrs: Vec::new(),
            ident: type_param,
            bounds: Vec::new(),
            default: None,
        });

        self.generics
            .make_where_clause()
            .predicates
            .push(winnow_syn::generics::WherePredicate {
                bounded: type_path,
                bounds,
            });
    }
}
