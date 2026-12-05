//! The parsing kernel of syn 3 on top of winnow, as a migration aid.
//!
//! Code written for syn can use this crate under syn's name:
//!
//! ```toml
//! syn = { package = "winnow-syn-compat", version = "0.1" }
//! ```
//!
//! Only the kernel exists: [`mod@parse`], [`token`], [`punctuated`], [`Error`],
//! identifiers, lifetimes, literals, the group macros, [`parse_quote!`] and
//! [`parse_macro_input!`].
//! There is no Rust grammar yet, so no `DeriveInput` or `Type`.
//!
//! [`parse::ParseBuffer::winnow`] runs any winnow parser over [`buffer::Input`],
//! and [`buffer`] has the parsers for single tokens.
//!
//! It differs from syn in these ways:
//!
//! - Error messages can have different text. Their spans are the same.
//! - [`Error`] is neither `Send` nor `Sync`, because spans are not.
//! - A one-character token has a `span` field and no `spans`.
//! - `Cursor`, `ParseBuffer::step`, `lookahead1` and custom tokens are missing.

#![forbid(unsafe_code)]
#![warn(missing_docs)]

#[cfg(feature = "proc-macro")]
extern crate proc_macro;

pub mod buffer;
mod error;
pub mod ext;
mod group;
mod ident;
mod lifetime;
mod lit;
pub mod parse;
#[cfg(feature = "proc-macro")]
mod parse_macro_input;
mod parse_quote;
pub mod punctuated;
pub mod token;

pub use crate::error::{Error, Result};
#[doc(hidden)]
pub use crate::ident::Ident;
pub use crate::lifetime::Lifetime;
pub use crate::lit::{
    Lit, LitBool, LitByte, LitByteStr, LitCStr, LitChar, LitFloat, LitInt, LitStr,
};
pub use proc_macro2::Ident;

use crate::parse::{Parse, Parser};

/// Parses all of `tokens` as a `T`.
#[cfg(feature = "proc-macro")]
pub fn parse<T: Parse>(tokens: proc_macro::TokenStream) -> Result<T> {
    Parser::parse(T::parse, tokens)
}

/// Parses all of `tokens` as a `T`.
pub fn parse2<T: Parse>(tokens: proc_macro2::TokenStream) -> Result<T> {
    Parser::parse2(T::parse, tokens)
}

/// Parses all of `source` as a `T`.
pub fn parse_str<T: Parse>(source: &str) -> Result<T> {
    Parser::parse_str(T::parse, source)
}

#[doc(hidden)]
pub mod __private {
    pub use crate::group::{parse_braces, parse_brackets, parse_parens};
    pub use crate::parse_quote::parse as parse_quote;
    #[cfg(feature = "proc-macro")]
    pub use proc_macro::TokenStream;
    pub use quote;
    pub use std::result::Result::{Err, Ok};
}
