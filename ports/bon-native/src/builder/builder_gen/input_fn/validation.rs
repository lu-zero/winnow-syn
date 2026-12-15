use crate::util::prelude::*;
use winnow_syn::item::Item;
use winnow_syn::path::Path;
use winnow_syn::visit::Visit;

impl super::FnInputCtx<'_> {
    pub(super) fn validate(&self) -> Result {
        if self.impl_ctx.is_none() {
            let explanation = "\
                which likely means the builder attribute was used inside of an \
                impl block; the impl block needs to be annotated with the #[bon] \
                attribute and the builder attribute must be spelled as #[builder] \
                without any additional path prefix, since it's used as a simple \
                inert config attribute for #[bon] in impl blocks; more info on \
                inert vs active attributes: \
                https://doc.rust-lang.org/reference/attributes.html#active-and-inert-attributes";

            let orig_fn = super::fn_item(&self.fn_item.orig);

            if let Some(receiver) = orig_fn.sig.inputs.iter().find_map(|arg| match arg {
                winnow_syn::item::FnArg::Receiver(receiver) => Some(receiver),
                _ => None,
            }) {
                bail!(
                    &receiver.self_span,
                    "this function contains a `self` parameter {explanation}"
                );
            }

            let mut ctx = FindSelfReference::default();
            ctx.visit_item_fn(orig_fn);
            if let Some(self_span) = ctx.self_span {
                bail!(
                    &self_span,
                    "this function contains a `Self` type reference {explanation}"
                );
            }
        }

        if let Some(const_) = &self.config.const_
            && super::fn_item(&self.fn_item.orig).sig.constness.is_none()
        {
            bail!(
                const_,
                "#[builder(const)] requires the underlying function to be marked as `const fn`"
            );
        }

        Ok(())
    }

    pub(crate) fn warnings(&self) -> TokenStream {
        // We used to emit some warnings here previously, but then that logic
        // was removed. The code for the `warnings()` method was preserved just
        // in case if we need to issue some new warnings again. However, it's not
        // critical. Feel free to eliminate this method if you feel like it.
        let _ = self;

        TokenStream::new()
    }
}

#[derive(Default)]
struct FindSelfReference {
    self_span: Option<Span>,
}

impl<'ast> Visit<'ast> for FindSelfReference {
    fn visit_item(&mut self, _: &'ast Item) {
        // Don't recurse into nested items. We are interested in the reference
        // to `Self` on the current item level
    }

    fn visit_path(&mut self, path: &'ast Path) {
        if self.self_span.is_some() {
            return;
        }
        winnow_syn::visit::visit_path(self, path);

        let Some(first_segment) = path.segments.first() else {
            return;
        };

        if first_segment.ident == "Self" {
            self.self_span = Some(first_segment.ident.span());
        }
    }
}
