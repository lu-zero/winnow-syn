use proc_macro2::{Ident, TokenStream, TokenTree};

pub(crate) trait AttributeExt {
    fn is_doc_expr(&self) -> bool;
    fn to_allow(&self) -> Option<winnow_syn::attrs::Attribute>;
}

impl AttributeExt for winnow_syn::attrs::Attribute {
    fn is_doc_expr(&self) -> bool {
        self.is_doc()
    }

    /// Returns `Some` if this is an `#[allow(...)]` or `#[expect(...)]` attribute.
    /// Turns an `#[expect(...)]` into `#[allow(...)]`, which is useful to make sure
    /// that macro doesn't trigger another warning that there is actually no
    /// instance of a lint warning under the `#[expect(...)]`.
    fn to_allow(&self) -> Option<winnow_syn::attrs::Attribute> {
        if self.path() == "allow" {
            return Some(self.clone());
        }

        if self.path() != "expect" {
            return None;
        }

        // Replace only the attribute's own path, not a nested `expect`.
        let mut tokens = TokenStream::new();
        let mut replaced = false;
        for token in self.tokens().clone() {
            match token {
                TokenTree::Ident(ident) if !replaced && ident == "expect" => {
                    replaced = true;
                    tokens.extend([TokenTree::Ident(Ident::new("allow", ident.span()))]);
                }
                other => tokens.extend([other]),
            }
        }

        winnow_syn::parse_stream(tokens, winnow_syn::attrs::attributes)
            .ok()?
            .pop()
    }
}
