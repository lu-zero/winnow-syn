//! A port of miette-derive 7.6.0 (Apache-2.0) to winnow-syn.  The modules follow miette-derive's,
//! so the two can be read side by side.

mod code;
mod diagnostic;
mod diagnostic_arg;
mod diagnostic_source;
mod error;
mod fmt;
mod forward;
mod help;
mod label;
mod related;
mod severity;
mod source_code;
mod tokens;
mod url;
mod utils;

use diagnostic::Diagnostic;
use proc_macro2::TokenStream;

#[proc_macro_derive(
    Diagnostic,
    attributes(diagnostic, source_code, label, related, help, diagnostic_source)
)]
pub fn derive_diagnostic(input: proc_macro::TokenStream) -> proc_macro::TokenStream {
    let input = match winnow_syn::derive::derive_input_with_helpers(TokenStream::from(input), &[]) {
        Ok(input) => input,
        Err(err) => return error::Error::from(err).to_compile_error().into(),
    };
    match Diagnostic::from_derive_input(input) {
        Ok(cmd) => cmd.gen().into(),
        Err(err) => err.to_compile_error().into(),
    }
}
