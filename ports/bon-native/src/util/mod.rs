mod attrs;
mod ident;
mod iterator;
mod meta_list;
mod ty;
mod vec;
mod visibility;

pub(crate) mod ide;

pub(crate) mod prelude {
    pub(crate) use proc_macro2::{Span, TokenStream};
    pub(crate) use quote::{ToTokens, format_ident, quote, quote_spanned};

    /// The `Error` type in in this crate is supposed to act like `anyhow::Error`
    /// providing a simple way to create and return errors from format strings.
    ///
    /// See [`err!()`] and [`bail!()`] macros for creating errors. This is
    /// winnow-syn's `meta-derive` error type, which provides the same
    /// anyhow-like error handling experience.
    pub(crate) use winnow_syn::meta::ConfigError as Error;

    pub(crate) type Result<T = (), E = Error> = std::result::Result<T, E>;

    pub(crate) use super::attrs::AttributeExt;
    pub(crate) use super::ident::IdentExt;
    pub(crate) use super::iterator::{IntoIteratorExt, IteratorExt};
    pub(crate) use super::meta_list::MetaListExt;
    pub(crate) use super::ty::{TypeExt, respan_unsupported};
    pub(crate) use super::vec::VecExt;
    pub(crate) use super::visibility::VisibilityExt;
    pub(crate) use super::{bail, err};
}

/// Inspired by `anyhow::bail`, but returns a [`Result`] with [`winnow_syn::meta::ConfigError`].
/// It accepts the value that implements [`proc_macro2::Span`]` to attach the
/// span to the error.
macro_rules! bail {
    ($spanned:expr, $($tt:tt)*) => {
        return Err($crate::util::err!($spanned, $($tt)*))
    };
}

/// Inspired by `anyhow::anyhow`, but returns a [`winnow_syn::meta::ConfigError`].
/// It accepts the value that implements [`proc_macro2::Span`]` to attach the
/// span to the error.
macro_rules! err {
    ($spanned:expr, $($tt:tt)*) => {
        $crate::util::prelude::Error::custom(format_args!($($tt)*)).with_span($spanned)
    };
}

pub(crate) use {bail, err};
