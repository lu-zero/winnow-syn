//! The full `DeriveInput` subset is compiled into this proc macro.

use proc_macro::TokenStream;
use winnow_syn::derive::derive_input;

#[proc_macro_derive(Full, attributes(deser))]
pub fn full(input: TokenStream) -> TokenStream {
    let _ = derive_input(input.into());
    TokenStream::new()
}
