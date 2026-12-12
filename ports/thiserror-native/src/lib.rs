//! A port of thiserror-impl 2.0.21 (MIT OR Apache-2.0) to winnow-syn.  The
//! modules follow thiserror's, so the two can be read side by side.

extern crate proc_macro;

mod ast;
mod attr;
mod error;
mod expand;
mod fallback;
mod fmt;
mod generics;
mod prop;
mod scan_expr;
mod tokens;
mod unraw;
mod valid;

use proc_macro::TokenStream;
use proc_macro2::{Ident, Span, TokenStream as TokenStream2};
use quote::{ToTokens, TokenStreamExt as _};

#[proc_macro_derive(Error, attributes(backtrace, error, from, source))]
pub fn derive_error(input: TokenStream) -> TokenStream {
    let tokens = TokenStream2::from(input);
    match winnow_syn::derive::derive_input_with_helpers(tokens.clone(), &[]) {
        Ok(input) => expand::derive(&input, &tokens).into(),
        Err(err) => error::Error::from(err).to_compile_error().into(),
    }
}

#[allow(non_camel_case_types)]
struct private;

impl ToTokens for private {
    fn to_tokens(&self, tokens: &mut TokenStream2) {
        tokens.append(Ident::new(
            concat!("__private", env!("CARGO_PKG_VERSION_PATCH")),
            Span::call_site(),
        ));
    }
}
