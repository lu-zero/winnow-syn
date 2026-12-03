//! A from-scratch port of the winnow-args derives using only winnow-syn's
//! native AST and emit APIs. There is no syn-shaped shim in this crate.

mod args;
mod common;
mod occurrence;
mod subcommand;
mod value_enum;

use proc_macro::TokenStream;
use proc_macro2::TokenStream as TokenStream2;
use winnow_syn::SpanError;

const HELPERS: &[&str] = &["arg", "winnow_args"];

fn parse(
    input: TokenStream,
) -> std::result::Result<winnow_syn::derive::DeriveInput, common::Error> {
    parse_with(input, HELPERS)
}

fn parse_with(
    input: TokenStream,
    helpers: &[&str],
) -> std::result::Result<winnow_syn::derive::DeriveInput, common::Error> {
    let tokens: TokenStream2 = input.into();
    winnow_syn::derive::derive_input_with_helpers(tokens, helpers).map_err(|err| {
        common::Error::new(err.span, err.message().to_string())
    })
}

#[proc_macro_derive(Args, attributes(arg, winnow_args))]
pub fn derive_args(input: TokenStream) -> TokenStream {
    let out = parse(input).and_then(|input| args::expand(&input));
    common::finish(out).into()
}

#[proc_macro_derive(Subcommand, attributes(arg, winnow_args))]
pub fn derive_subcommand(input: TokenStream) -> TokenStream {
    let out = parse(input).and_then(|input| subcommand::expand(&input));
    common::finish(out).into()
}

#[proc_macro_derive(Occurrence, attributes(arg, winnow_args))]
pub fn derive_occurrence(input: TokenStream) -> TokenStream {
    let out = parse(input).and_then(|input| occurrence::expand(&input));
    common::finish(out).into()
}

#[proc_macro_derive(ValueEnum, attributes(arg, winnow_args))]
pub fn derive_value_enum(input: TokenStream) -> TokenStream {
    // Its options are read by its own grammar, so only doc comments are split here.
    let out = parse_with(input, &["doc"]).and_then(|input| value_enum::expand(&input));
    common::finish(out).into()
}
