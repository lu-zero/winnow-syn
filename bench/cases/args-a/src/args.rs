//! `Args` derive ported from winnow-args-derive onto winnow-syn.

#[path = "args_syn.rs"]
mod args_syn;
#[path = "args_spec.rs"]
mod args_spec;
#[path = "args_port.rs"]
mod port;

use proc_macro2::TokenStream as TokenStream2;
use winnow_syn::derive::DeriveInput;

pub fn expand(input: &DeriveInput) -> crate::common::Result<TokenStream2> {
    port::expand(input)
}
