//! Only the attribute grammar is compiled into this proc macro.

use proc_macro::TokenStream;
use winnow_syn::attrs::deser_meta;

#[proc_macro_derive(AttrsOnly, attributes(deser))]
pub fn attrs_only(input: TokenStream) -> TokenStream {
    let _ = deser_meta(input.into());
    TokenStream::new()
}
