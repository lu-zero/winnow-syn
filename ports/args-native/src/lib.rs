//! A port of the winnow-args 0.6.8 derives to winnow-syn's native AST and
//! emit APIs, adapted from the released derive. There is no syn-shaped shim
//! in this crate.

mod arg_group;
mod args;
mod common;
mod grammar;
mod occurrence;
#[cfg(doc_fragments)]
mod spec;
mod subcommand;
mod value_enum;

use proc_macro::TokenStream;
use proc_macro2::TokenStream as TokenStream2;

/// The derive input.  Options are read by each derive's grammars; doc comments must be split.
fn parse(
    input: TokenStream,
) -> std::result::Result<winnow_syn::derive::DeriveInput, common::Error> {
    let tokens: TokenStream2 = input.into();
    winnow_syn::derive::derive_input_with_helpers(tokens, &["doc"]).map_err(common::parse_error)
}

/// Derive `Args` for a struct: its fields become command-line arguments.
#[proc_macro_derive(Args, attributes(arg, winnow_args))]
pub fn derive_args(input: TokenStream) -> TokenStream {
    let out = parse(input).and_then(|input| args::expand(&input));
    common::finish(out).into()
}

/// Derive `Subcommand` for an enum: its variants become subcommands.
#[proc_macro_derive(Subcommand, attributes(arg, winnow_args))]
pub fn derive_subcommand(input: TokenStream) -> TokenStream {
    let out = parse(input).and_then(|input| subcommand::expand(&input));
    common::finish(out).into()
}

/// Derive `ArgGroup` for an enum: its variants become the members of an argument group.
#[proc_macro_derive(ArgGroup, attributes(arg, winnow_args))]
pub fn derive_arg_group(input: TokenStream) -> TokenStream {
    let out = parse(input).and_then(|input| arg_group::expand(&input));
    common::finish(out).into()
}

/// Derive `Occurrence` for an enum: its variants become flags whose occurrences are recorded.
#[proc_macro_derive(Occurrence, attributes(arg, winnow_args))]
pub fn derive_occurrence(input: TokenStream) -> TokenStream {
    let out = parse(input).and_then(|input| occurrence::expand(&input));
    common::finish(out).into()
}

/// Derive `ValueEnum` for an enum: its variants become the values an argument accepts.
#[proc_macro_derive(ValueEnum, attributes(arg, winnow_args))]
pub fn derive_value_enum(input: TokenStream) -> TokenStream {
    let out = parse(input).and_then(|input| value_enum::expand(&input));
    common::finish(out).into()
}
