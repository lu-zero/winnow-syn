use super::GenericsNamespace;
use crate::util::prelude::*;
use proc_macro2::Ident;
use winnow_syn::generics::{GenericParam, Generics};
use winnow_syn::item::{FnArg, Item, Receiver};
use winnow_syn::ty::Type;
use winnow_syn::visit::Visit;
use winnow_syn::visit_mut::VisitMut;

pub(crate) struct NormalizeLifetimes<'a> {
    namespace: &'a GenericsNamespace,
}

impl<'a> NormalizeLifetimes<'a> {
    pub(crate) fn new(namespace: &'a GenericsNamespace) -> Self {
        Self { namespace }
    }

    pub(crate) fn visit_winnow_impl_mut(&mut self, item: &mut winnow_syn::item::ImplItem) {
        WinnowNormalizeLifetimes {
            namespace: self.namespace,
        }
        .visit_item_impl_mut(item);
    }

    pub(crate) fn visit_winnow_item_mut(&mut self, item: &mut winnow_syn::item::Item) {
        if let winnow_syn::item::ItemKind::Fn(fn_item) = &mut item.kind {
            WinnowNormalizeLifetimes {
                namespace: self.namespace,
            }
            .visit_item_fn_mut(fn_item);
        }
    }
}

struct WinnowNormalizeLifetimes<'a> {
    namespace: &'a GenericsNamespace,
}

impl VisitMut for WinnowNormalizeLifetimes<'_> {
    fn visit_item_impl_mut(&mut self, impl_block: &mut winnow_syn::item::ImplItem) {
        for item in &mut impl_block.items {
            self.visit_impl_item_mut(item);
        }

        AssignLifetimes {
            base: self,
            prefix: "i",
            generics: &mut impl_block.generics,
            next_lifetime_index: 1,
        }
        .visit_type_mut(&mut impl_block.self_ty);
    }

    fn visit_impl_item_mut(&mut self, item: &mut Item) {
        if let winnow_syn::item::ItemKind::Fn(fn_item) = &mut item.kind {
            self.visit_signature_mut(&mut fn_item.sig);
        }
    }

    fn visit_item_fn_mut(&mut self, fn_item: &mut winnow_syn::item::FnItem) {
        self.visit_signature_mut(&mut fn_item.sig);
    }

    fn visit_signature_mut(&mut self, signature: &mut winnow_syn::item::Signature) {
        {
            let mut visitor = AssignLifetimes {
                base: self,
                prefix: "f",
                generics: &mut signature.generics,
                next_lifetime_index: 1,
            };
            for arg in &mut signature.inputs {
                visitor.visit_fn_arg_mut(arg);
            }
        }

        let return_type = match &mut signature.output {
            Some(return_type) => return_type,
            None => return,
        };

        // Now perform lifetime elision for the lifetimes in the return type.
        // This code implements the logic described in the Rust reference:
        // https://doc.rust-lang.org/reference/lifetime-elision.html

        let elided_output_lifetime = signature
            .inputs
            .first()
            .and_then(receiver_lifetime)
            .cloned()
            .or_else(|| {
                let lifetime =
                    signature
                        .inputs
                        .iter()
                        .fold(LifetimeCollector::None, |mut acc, arg| {
                            if let FnArg::Typed(pat_type) = arg {
                                acc.visit_pat_type(pat_type);
                            }
                            acc
                        });

                match lifetime {
                    LifetimeCollector::Single(lifetime) => Some(lifetime),
                    _ => None,
                }
            });

        let elided_lifetime = match elided_output_lifetime {
            Some(elided_lifetime) => elided_lifetime,
            _ => return,
        };

        ElideOutputLifetime {
            elided_lifetime: &elided_lifetime,
        }
        .visit_type_mut(return_type);
    }
}

/// The lifetime of `&'a self` or `self: &'a Self`, if written.
fn receiver_lifetime(arg: &FnArg) -> Option<&Ident> {
    let FnArg::Receiver(receiver) = arg else {
        return None;
    };
    match &receiver.reference {
        Some((_, lifetime)) => lifetime.as_ref(),
        None => match receiver.ty.as_ref()? {
            Type::Ref { lifetime, .. } => lifetime.as_ref(),
            _ => None,
        },
    }
}

struct AssignLifetimes<'a, 'b> {
    base: &'a mut WinnowNormalizeLifetimes<'b>,

    prefix: &'static str,

    /// Generics where the assigned lifetimes should be stored.
    generics: &'a mut Generics,

    next_lifetime_index: usize,
}

impl VisitMut for AssignLifetimes<'_, '_> {
    fn visit_item_mut(&mut self, _item: &mut Item) {
        // Don't recurse into nested items because lifetimes aren't available there.
    }

    fn visit_type_fn_ptr_mut(&mut self, _fn_ptr: &mut Type) {
        // Skip function pointers because anon lifetimes that appear in them
        // don't belong to the surrounding function signature.
    }

    fn visit_parenthesized_generic_arguments_mut(&mut self, _args: &mut Type) {
        // Skip Fn traits for the same reason as function pointers described higher.
    }

    fn visit_lifetime_mut(&mut self, lifetime: &mut Ident) {
        if lifetime == "_" {
            *lifetime = self.next_lifetime();
        }
    }

    fn visit_type_reference_mut(&mut self, reference: &mut Type) {
        winnow_syn::visit_mut::visit_type_reference_mut(self, reference);
        if let Type::Ref { lifetime, .. } = reference {
            lifetime.get_or_insert_with(|| self.next_lifetime());
        }
    }

    fn visit_receiver_mut(&mut self, receiver: &mut Receiver) {
        match (&mut receiver.reference, &mut receiver.ty) {
            // If this is a `self: Type` syntax, then it's not a special case
            // and we can just visit the explicit type of the receiver as usual
            (None, Some(ty)) => {
                self.visit_type_mut(ty);
            }
            (Some((_, lifetime)), _) => {
                if matches!(lifetime, Some(lifetime) if lifetime != "_") {
                    return;
                }

                *lifetime = Some(self.next_lifetime());
            }
            _ => {}
        }
    }
}

impl AssignLifetimes<'_, '_> {
    /// Make a lifetime with the next index. It's used to generate unique
    /// lifetimes for every occurrence of a reference with the anonymous
    /// lifetime.
    fn next_lifetime(&mut self) -> Ident {
        let index = self.next_lifetime_index;
        self.next_lifetime_index += 1;

        let lifetime = self
            .base
            .namespace
            .unique_lifetime(format!("{}{index}", self.prefix));

        let lifetime = Ident::new(&lifetime, Span::call_site());

        let lifetime_param = GenericParam::Lifetime {
            attrs: Vec::new(),
            ident: lifetime.clone(),
            bounds: Vec::new(),
        };
        self.generics.params.insert(index - 1, lifetime_param);

        lifetime
    }
}

enum LifetimeCollector {
    None,
    Single(Ident),
    Multiple,
}

impl Visit for LifetimeCollector {
    fn visit_item(&mut self, _item: &Item) {
        // Don't recurse into nested items because lifetimes aren't available there.
    }

    fn visit_type_fn_ptr(&mut self, _fn_ptr: &Type) {
        // Skip function pointers because anon lifetimes that appear in them
        // don't belong to the surrounding function signature.
    }

    fn visit_parenthesized_generic_arguments(&mut self, _args: &Type) {
        // Skip Fn traits for the same reason as function pointers described higher.
    }

    fn visit_lifetime(&mut self, lifetime: &Ident) {
        match self {
            Self::None => *self = Self::Single(lifetime.clone()),
            Self::Single(_) => *self = Self::Multiple,
            Self::Multiple => {}
        }
    }
}

struct ElideOutputLifetime<'a> {
    elided_lifetime: &'a Ident,
}

impl VisitMut for ElideOutputLifetime<'_> {
    fn visit_item_mut(&mut self, _item: &mut Item) {
        // Don't recurse into nested items because lifetimes aren't available there.
    }

    fn visit_type_fn_ptr_mut(&mut self, _fn_ptr: &mut Type) {
        // Skip function pointers because anon lifetimes that appear in them
        // don't belong to the surrounding function signature.
    }

    fn visit_parenthesized_generic_arguments_mut(&mut self, _args: &mut Type) {
        // Skip Fn traits for the same reason as function pointers described higher.
    }

    fn visit_lifetime_mut(&mut self, lifetime: &mut Ident) {
        if lifetime == "_" {
            *lifetime = self.elided_lifetime.clone();
        }
    }

    fn visit_type_reference_mut(&mut self, reference: &mut Type) {
        winnow_syn::visit_mut::visit_type_reference_mut(self, reference);

        if let Type::Ref { lifetime, .. } = reference {
            lifetime.get_or_insert_with(|| self.elided_lifetime.clone());
        }
    }
}
