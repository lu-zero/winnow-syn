//! What every version pays for: `proc-macro2`, `quote` and one expansion.

use proc_macro::TokenStream;

#[proc_macro]
pub fn options(input: TokenStream) -> TokenStream {
    let input = proc_macro2::TokenStream::from(input);
    let count = input.into_iter().count();
    quote::quote!(const _: usize = #count;).into()
}
