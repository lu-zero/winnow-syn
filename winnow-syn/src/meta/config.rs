//! Feature `meta-derive`: a darling-style config layer over the meta parser.
//!
//! `darling` is a derive layer over syn's attributes. This module does its job
//! with [`crate::meta`] and a little glue:
//!
//! - [`FromMeta`] reads one option from a [`NestedMeta`] entry (`flag`,
//!   `key = value` or `key(...)`), and [`FromAttributes`] reads a whole helper
//!   attribute list.
//! - [`Flag`] marks a bare word such as `#[builder(into)]`.
//! - [`ConfigError`] accumulates field errors with their locations and suggests
//!   a close field name ("did you mean").
//! - [`impl_from_meta!`](crate::impl_from_meta) generates the impls for a
//!   struct, because a proc-macro crate cannot use its own proc-macro derives.
//!
//! The layer follows darling's documented behavior. It is written against
//! that behavior rather than copied from darling, though some short idiomatic
//! lines coincide with darling_core 0.24.1's MIT-licensed source, Copyright
//! (c) 2017 Ted Driggs. See `THIRD-PARTY.md` at the repository root for what
//! was used, and darling_core's `LICENSE` for the full notice.

use super::{FromMeta, MetaValue, NestedMeta, NestedMetaKind};
use proc_macro2::{Delimiter, Span, TokenStream};
use quote::spanned::Spanned;
use std::fmt;

/// A parsed attribute, as [`FromAttributes`] reads it.
pub use crate::attrs::Attribute;
/// The derive replacement, also available at the crate root.
pub use crate::impl_from_meta;

/// A result whose error is a [`ConfigError`].
pub type ConfigResult<T = (), E = ConfigError> = std::result::Result<T, E>;

// ---------------------------------------------------------------------------
// Errors
// ---------------------------------------------------------------------------

/// An error encountered while parsing attributes.
///
/// This mirrors the observable behavior of `darling::Error`: it can hold
/// several errors, carries an optional span, and formats field locations.
#[derive(Debug, Clone)]
pub struct ConfigError {
    kind: ErrorKind,
    locations: Vec<String>,
    span: Option<Span>,
}

#[derive(Debug, Clone)]
enum ErrorKind {
    Custom(String),
    MissingField(String),
    DuplicateField(String),
    UnknownField {
        value: String,
        alts: Vec<String>,
        did_you_mean: Option<String>,
    },
    UnexpectedFormat(String),
    UnexpectedType(String),
    Multiple(Vec<ConfigError>),
}

impl ConfigError {
    fn new(kind: ErrorKind) -> Self {
        Self {
            kind,
            locations: Vec::new(),
            span: None,
        }
    }

    /// An error with the given message.
    pub fn custom<T: fmt::Display>(msg: T) -> Self {
        Self::new(ErrorKind::Custom(msg.to_string()))
    }

    /// A required field was not set.
    pub fn missing_field(name: &str) -> Self {
        Self::new(ErrorKind::MissingField(name.to_owned()))
    }

    /// A field was set more than once.
    pub fn duplicate_field(name: &str) -> Self {
        Self::new(ErrorKind::DuplicateField(name.to_owned()))
    }

    /// An unknown field, with the values it could have been.
    ///
    /// The closest alternate is suggested when one is close enough.
    pub fn unknown_field_with_alts(name: &str, alternates: &[&str]) -> Self {
        let alts = alternates.iter().map(|alt| (*alt).to_owned()).collect();
        let did_you_mean = did_you_mean(name, alternates);
        Self::new(ErrorKind::UnknownField {
            value: name.to_owned(),
            alts,
            did_you_mean,
        })
    }

    /// A meta-item shape the type does not accept.
    pub fn unsupported_format(format: &str) -> Self {
        Self::new(ErrorKind::UnexpectedFormat(format.to_owned()))
    }

    /// A value of the wrong type.
    pub fn unexpected_type(ty: &str) -> Self {
        Self::new(ErrorKind::UnexpectedType(ty.to_owned()))
    }

    fn multiple(errors: Vec<ConfigError>) -> Self {
        debug_assert!(!errors.is_empty(), "an error collection is never empty");
        match errors.len() {
            1 => errors.into_iter().next().expect("checked len"),
            _ => Self::new(ErrorKind::Multiple(errors)),
        }
    }

    /// A fresh [`Accumulator`].
    pub fn accumulator() -> Accumulator {
        Accumulator::default()
    }

    /// Attaches the span of `node` if no span was set yet.
    pub fn with_span<T: Spanned>(mut self, node: &T) -> Self {
        if self.span.is_none() {
            self.span = Some(node.__span());
        }
        self
    }

    /// Attaches `span` if no span was set yet.
    pub fn with_span_span(mut self, span: Span) -> Self {
        if self.span.is_none() {
            self.span = Some(span);
        }
        self
    }

    /// Adds a location to the error, such as a field name.
    ///
    /// Locations are stored in the order they are added, from the most
    /// specific to the least, and rendered in the reverse order.
    pub fn at<T: fmt::Display>(mut self, location: T) -> Self {
        self.locations.push(location.to_string());
        self
    }

    /// The attached span, or the call site.
    pub fn span(&self) -> Span {
        self.span.unwrap_or(Span::call_site())
    }

    fn into_vec(self) -> Vec<ConfigError> {
        let Self {
            kind,
            locations,
            span,
        } = self;
        match kind {
            ErrorKind::Multiple(errors) => errors
                .into_iter()
                .flat_map(|error| {
                    locations
                        .iter()
                        .fold(error, |error, location| error.at(location.clone()))
                        .into_vec()
                })
                .collect(),
            kind @ (ErrorKind::Custom(_)
            | ErrorKind::MissingField(_)
            | ErrorKind::DuplicateField(_)
            | ErrorKind::UnknownField { .. }
            | ErrorKind::UnexpectedFormat(_)
            | ErrorKind::UnexpectedType(_)) => vec![Self {
                kind,
                locations,
                span,
            }],
        }
    }

    /// Renders the errors as `compile_error!` invocations.
    pub fn write_errors(self) -> TokenStream {
        use quote::quote_spanned;

        self.into_vec()
            .into_iter()
            .map(|error| {
                // Like darling: an explicit span makes the location path
                // redundant, so only the message is rendered; without one,
                // the locations help pinpoint the issue at the call site.
                let (span, message) = match error.span {
                    Some(span) => (span, error.kind.to_string()),
                    None => (Span::call_site(), error.to_string()),
                };
                quote_spanned!(span=> ::core::compile_error! { #message })
            })
            .collect()
    }
}

/// Turns a winnow-syn parse error into a [`ConfigError`].
impl From<crate::SpanError> for ConfigError {
    fn from(error: crate::SpanError) -> Self {
        let message = match &error.message {
            Some(message) => message.to_string(),
            None => format!("expected {}", error.expected),
        };
        Self::custom(message).with_span_span(error.span)
    }
}

impl fmt::Display for ConfigError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(&self.kind, f)?;
        let mut locations = self.locations.iter().rev();
        if let Some(first) = locations.next() {
            write!(f, " at {first}")?;
            for location in locations {
                write!(f, "/{location}")?;
            }
        }
        Ok(())
    }
}

impl std::error::Error for ConfigError {}

impl fmt::Display for ErrorKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Custom(msg) => f.write_str(msg),
            Self::MissingField(field) => write!(f, "Missing field `{field}`"),
            Self::DuplicateField(field) => write!(f, "Duplicate field `{field}`"),
            Self::UnknownField {
                value,
                alts,
                did_you_mean,
            } => {
                write!(f, "Unknown field: `{value}`")?;
                if let Some(suggestion) = did_you_mean {
                    write!(f, ". Did you mean `{suggestion}`?")?;
                } else if !alts.is_empty() && alts.len() < 10 {
                    write!(f, ". Available values: ")?;
                    for (i, alt) in alts.iter().enumerate() {
                        if i > 0 {
                            f.write_str(", ")?;
                        }
                        write!(f, "`{alt}`")?;
                    }
                }
                Ok(())
            }
            Self::UnexpectedFormat(format) => {
                write!(f, "Unexpected meta-item format `{format}`")
            }
            Self::UnexpectedType(ty) => write!(f, "Unexpected type `{ty}`"),
            Self::Multiple(errors) if errors.len() == 1 => fmt::Display::fmt(&errors[0], f),
            Self::Multiple(errors) => {
                f.write_str("Multiple errors: (")?;
                for (i, error) in errors.iter().enumerate() {
                    if i > 0 {
                        f.write_str(", ")?;
                    }
                    fmt::Display::fmt(error, f)?;
                }
                f.write_str(")")
            }
        }
    }
}

/// Jaro-Winkler similarity, matching `strsim`'s scoring closely enough for
/// darling-style "did you mean" suggestions.
fn did_you_mean(field: &str, alternates: &[&str]) -> Option<String> {
    let mut best: Option<(f64, &str)> = None;
    for candidate in alternates {
        let score = jaro_winkler(field, candidate);
        if score > 0.8 && best.map_or(true, |(best_score, _)| best_score < score) {
            best = Some((score, candidate));
        }
    }
    best.map(|(_, candidate)| candidate.to_owned())
}

fn jaro_winkler(a: &str, b: &str) -> f64 {
    let jaro = jaro(a, b);
    let prefix = a
        .chars()
        .zip(b.chars())
        .take(4)
        .take_while(|(a, b)| a == b)
        .count() as f64;
    jaro + prefix * 0.1 * (1.0 - jaro)
}

fn jaro(a: &str, b: &str) -> f64 {
    let a: Vec<char> = a.chars().collect();
    let b: Vec<char> = b.chars().collect();
    if a.is_empty() && b.is_empty() {
        return 1.0;
    }
    if a.is_empty() || b.is_empty() {
        return 0.0;
    }

    let match_distance = a.len().max(b.len()).saturating_div(2).saturating_sub(1);
    let mut a_matched = vec![false; a.len()];
    let mut b_matched = vec![false; b.len()];
    let mut matches = 0usize;

    for (i, a_char) in a.iter().enumerate() {
        let start = i.saturating_sub(match_distance);
        let end = (i + match_distance + 1).min(b.len());
        for j in start..end {
            if !b_matched[j] && b[j] == *a_char {
                a_matched[i] = true;
                b_matched[j] = true;
                matches += 1;
                break;
            }
        }
    }

    if matches == 0 {
        return 0.0;
    }

    let mut transpositions = 0usize;
    let mut k = 0usize;
    for i in 0..a.len() {
        if a_matched[i] {
            while !b_matched[k] {
                k += 1;
            }
            if a[i] != b[k] {
                transpositions += 1;
            }
            k += 1;
        }
    }

    let matches = matches as f64;
    (matches / a.len() as f64
        + matches / b.len() as f64
        + (matches - transpositions as f64 / 2.0) / matches)
        / 3.0
}

/// Collects errors while parsing continues.
#[derive(Default)]
pub struct Accumulator(Option<Vec<ConfigError>>);

impl Accumulator {
    /// Adds one error.
    pub fn push(&mut self, error: ConfigError) {
        self.0.get_or_insert_with(Vec::new).push(error);
    }

    /// Adds every error of an iterator.
    pub fn extend(&mut self, errors: impl IntoIterator<Item = ConfigError>) {
        for error in errors {
            self.push(error);
        }
    }

    /// Keeps `result`'s value, recording its error if any.
    pub fn handle<T>(&mut self, result: ConfigResult<T>) -> Option<T> {
        match result {
            Ok(value) => Some(value),
            Err(error) => {
                self.push(error);
                None
            }
        }
    }

    /// The collected errors, or `Ok(())` when there are none.
    pub fn finish(self) -> ConfigResult<()> {
        match self.0 {
            None => Ok(()),
            Some(errors) => Err(ConfigError::multiple(errors)),
        }
    }
}

// ---------------------------------------------------------------------------
// Flags
// ---------------------------------------------------------------------------

/// Presence marker for a bare word attribute such as `#[builder(into)]`.
#[derive(Debug, Clone, Copy, Default)]
pub struct Flag(Option<Span>);

impl Flag {
    /// Whether the word was written.
    pub fn is_present(&self) -> bool {
        self.0.is_some()
    }

    /// The word's span, or the call site when it is absent.
    pub fn span(&self) -> Span {
        self.0.unwrap_or(Span::call_site())
    }
}

impl From<Flag> for bool {
    fn from(flag: Flag) -> Self {
        flag.is_present()
    }
}

// ---------------------------------------------------------------------------
// Traits
// ---------------------------------------------------------------------------

/// Create a value from the helper attributes on a derive input.
pub trait FromAttributes: Sized {
    /// Reads the helper attributes.
    fn from_attributes(attrs: &[Attribute]) -> ConfigResult<Self>;
}

// ---------------------------------------------------------------------------
// Helpers over the meta AST
// ---------------------------------------------------------------------------

/// Parses a comma-separated meta list.
pub fn parse_meta_list(tokens: TokenStream) -> ConfigResult<Vec<NestedMeta>> {
    crate::meta::parse_nested_meta(tokens).map_err(ConfigError::from)
}

/// Parses a comma-separated meta list from tokens the caller already has.
pub fn parse_meta_list_tokens(tokens: &[proc_macro2::TokenTree]) -> ConfigResult<Vec<NestedMeta>> {
    crate::attrs::meta_list_tokens(tokens).map_err(ConfigError::from)
}

/// The delimiter and tokens of the group that follows a meta item's path.
pub fn meta_group_tokens(meta: &NestedMeta) -> Option<(Delimiter, TokenStream)> {
    meta.raw.clone().into_iter().find_map(|tt| match tt {
        proc_macro2::TokenTree::Group(group) => Some((group.delimiter(), group.stream())),
        _ => None,
    })
}

/// Renders the path of a meta item as `a::b`.
pub fn meta_path_to_string(meta: &NestedMeta) -> String {
    meta.path
        .segments
        .iter()
        .map(ToString::to_string)
        .collect::<Vec<_>>()
        .join("::")
}

// ---------------------------------------------------------------------------
// Implementations for standard and syn types
// ---------------------------------------------------------------------------

impl FromMeta for () {
    fn from_word() -> ConfigResult<Self> {
        Ok(())
    }

    fn from_list(items: &[NestedMeta]) -> ConfigResult<Self> {
        let mut errors = ConfigError::accumulator();
        for item in items {
            errors.push(
                ConfigError::unknown_field_with_alts(&meta_path_to_string(item), &[])
                    .with_span_span(item.full_span),
            );
        }
        errors.finish()
    }
}

impl FromMeta for bool {
    fn from_meta(value: &MetaValue) -> Option<Self> {
        match value.tokens.to_string().as_str() {
            "true" => Some(true),
            "false" => Some(false),
            _ => None,
        }
    }

    fn from_word() -> ConfigResult<Self> {
        Ok(true)
    }

    fn from_value(value: &MetaValue) -> ConfigResult<Self> {
        Self::from_meta(value)
            .ok_or_else(|| ConfigError::unexpected_type("value").with_span_span(value.span()))
    }
}

impl FromMeta for String {
    fn from_meta(value: &MetaValue) -> Option<Self> {
        value.as_str().map(str::to_owned)
    }

    fn from_value(value: &MetaValue) -> ConfigResult<Self> {
        Self::from_meta(value)
            .ok_or_else(|| ConfigError::unexpected_type("value").with_span_span(value.span()))
    }
}

impl FromMeta for crate::ty::Type {
    fn from_meta(value: &MetaValue) -> Option<Self> {
        crate::ty::parse_type(value.tokens.clone()).ok()
    }

    fn from_value(value: &MetaValue) -> ConfigResult<Self> {
        crate::ty::parse_type(value.tokens.clone()).map_err(ConfigError::from)
    }
}

impl<T: FromMeta> FromMeta for Option<T> {
    fn from_meta(value: &MetaValue) -> Option<Self> {
        T::from_meta(value).map(Some)
    }

    fn from_none() -> Option<Self> {
        Some(None)
    }

    fn from_nested_meta(meta: &NestedMeta) -> ConfigResult<Self> {
        T::from_nested_meta(meta).map(Some)
    }
}

impl FromMeta for crate::generics::WherePredicate {
    fn from_nested_meta(meta: &NestedMeta) -> ConfigResult<Self> {
        let tokens = meta.raw.clone();
        let generics = crate::generics::parse_generics(quote::quote!(where #tokens))
            .map_err(ConfigError::from)?;
        generics
            .where_clause
            .and_then(|clause| clause.predicates.into_iter().next())
            .ok_or_else(|| {
                ConfigError::custom("expected a where predicate").with_span_span(meta.full_span)
            })
    }
}

impl<T: FromMeta, P: Default> FromMeta for crate::punctuated::Punctuated<T, P> {
    fn from_list(items: &[NestedMeta]) -> ConfigResult<Self> {
        let mut list = Self::new();
        for (i, item) in items.iter().enumerate() {
            if i > 0 {
                list.push_punct(P::default());
            }
            list.push_value(T::from_nested_meta(item)?);
        }
        Ok(list)
    }
}

impl FromMeta for Flag {
    fn from_none() -> Option<Self> {
        Some(Self(None))
    }

    fn from_nested_meta(meta: &NestedMeta) -> ConfigResult<Self> {
        if matches!(meta.kind, NestedMetaKind::Flag) {
            Ok(Self(Some(meta.span)))
        } else {
            Err(match <()>::from_nested_meta(meta) {
                Ok(()) => ConfigError::unsupported_format("word"),
                Err(error) => error,
            })
        }
    }
}

// ---------------------------------------------------------------------------
// The derive replacement
// ---------------------------------------------------------------------------

/// Generates [`FromMeta`] and [`FromAttributes`] implementations for a struct.
///
/// Field syntax: `name: Type = spec;` where an optional leading string
/// literal renames the attribute key and `spec` is one of:
///
/// - nothing: required field, parsed with [`FromMeta`]
/// - `default`: falls back to `Default::default()`
/// - `with(path)`: parsed with `path`
/// - `with(path) map(path2)`: `path(&NestedMeta).map(path2)`
/// - `default with(path) [map(path2)]`: like above, with a default fallback
/// - `multiple with(path)`: repeats and collects into the field
/// - `flatten`: receives every unclaimed meta item via [`FromMeta::from_list`]
/// - `skip`: not parsed; initialized with `Default::default()`
///
/// The `@attributes("name")` form also implements [`FromAttributes`], reading
/// every `#[name(...)]` attribute of the input.
#[macro_export]
macro_rules! impl_from_meta {
    (
        @attributes($attr_name:literal)
        impl [$($impl_generics:tt)*] $name:ident [$($ty_generics:tt)*] [$($where_clause:tt)*] {
            $(
                $(#[$field_attr:meta])*
                $($rename:literal)?
                $field:ident : $ty:ty = [$($spec:tt)*] ;
            )*
        }
    ) => {
        $crate::impl_from_meta! {
            impl [$($impl_generics)*] $name [$($ty_generics)*] [$($where_clause)*] {
                $(
                    $(#[$field_attr])*
                    $($rename)?
                    $field : $ty = [$($spec)*] ;
                )*
            }
        }

        impl $($impl_generics)* $crate::meta::FromAttributes
            for $name $($ty_generics)* $($where_clause)*
        {
            fn from_attributes(__attrs: &[$crate::meta::Attribute])
                -> $crate::meta::ConfigResult<Self>
            {
                let mut __items: ::std::vec::Vec<$crate::meta::NestedMeta> =
                    ::std::vec::Vec::new();
                let mut __errors = $crate::meta::ConfigError::accumulator();

                for __attr in __attrs {
                    if __attr.path() != $attr_name {
                        continue;
                    }

                    let __tokens = match __attr.args() {
                        ::core::option::Option::Some(__tokens) => __tokens,
                        ::core::option::Option::None => continue,
                    };

                    match $crate::meta::parse_meta_list_tokens(__tokens) {
                        ::core::result::Result::Ok(__parsed) => {
                            if !__parsed.is_empty() {
                                __items.extend(__parsed);
                            }
                        }
                        ::core::result::Result::Err(__error) => __errors.push(__error),
                    }
                }

                __errors.finish()?;

                <Self as $crate::meta::FromMeta>::from_list(&__items)
            }
        }
    };

    (
        impl [$($impl_generics:tt)*] $name:ident [$($ty_generics:tt)*] [$($where_clause:tt)*] {
            $(
                $(#[$field_attr:meta])*
                $($rename:literal)?
                $field:ident : $ty:ty = [$($spec:tt)*] ;
            )*
        }
    ) => {
        impl $($impl_generics)* $crate::meta::FromMeta
            for $name $($ty_generics)* $($where_clause)*
        {
            fn from_list(__items: &[$crate::meta::NestedMeta])
                -> $crate::meta::ConfigResult<Self>
            {
                $(
                    $crate::impl_from_meta!(@decl $field : $ty = $($spec)*);
                )*

                let mut __flatten: ::std::vec::Vec<$crate::meta::NestedMeta> =
                    ::std::vec::Vec::new();
                let mut __flatten_consumed = false;
                let mut __errors = $crate::meta::ConfigError::accumulator();

                for __item in __items {
                    let __meta = __item;
                    let __name = $crate::meta::meta_path_to_string(__meta);
                    let mut __handled = false;

                    $(
                        $crate::impl_from_meta!(@extract [__meta, __name, __handled, __errors]
                            $field : $ty, $($rename)? = $($spec)*);
                    )*

                    if !__handled {
                        __flatten.push(__item.clone());
                    }
                }

                $(
                    $crate::impl_from_meta!(@after [__flatten, __flatten_consumed, __errors]
                        $field : $ty = $($spec)*);
                )*

                if !__flatten_consumed {
                    let __names: &[&str] =
                        &[ $( $crate::impl_from_meta!(@name $field $($rename)?) ),* ];

                    for __meta in &__flatten {
                        let __name = $crate::meta::meta_path_to_string(__meta);
                        __errors.push(
                            $crate::meta::ConfigError::unknown_field_with_alts(&__name, __names)
                                .with_span_span(__meta.full_span),
                        );
                    }
                }

                $(
                    $crate::impl_from_meta!(@require [__errors] $field : $ty, $($rename)? = $($spec)*);
                )*

                __errors.finish()?;

                ::core::result::Result::Ok(Self {
                    $(
                        $field: $crate::impl_from_meta!(@init $field : $ty = $($spec)*)
                    ),*
                })
            }
        }
    };

    // Field state for plain/default/with specs:
    //   (false, None)  unset       -> @require may fall back to from_none()
    //   (true,  Some)  parsed      -> @init returns the value
    //   (true,  None)  parse error -> already in __errors; @init is never reached

    // Phases: @decl once, @extract per item, @after once, @require once, @init once.
    // A new spec kind must cover every phase; a missing arm silently falls into a catch-all.
    // @init runs only after __errors.finish() succeeds, so a field that is still unset has
    // already failed @extract or @require.

    (@name $field:ident) => { ::std::stringify!($field) };
    (@name $field:ident $rename:literal) => { $rename };

    (@decl $field:ident : $ty:ty = skip) => {
        let $field: $ty = ::core::default::Default::default();
    };
    (@decl $field:ident : $ty:ty = flatten) => {
        let mut $field: ::core::option::Option<$ty> = ::core::option::Option::None;
    };
    (@decl $field:ident : $ty:ty = multiple $($rest:tt)*) => {
        let mut $field: $ty = ::std::vec::Vec::new();
    };
    (@decl $field:ident : $ty:ty = $($rest:tt)*) => {
        let mut $field: (bool, ::core::option::Option<$ty>) = (false, ::core::option::Option::None);
    };

    (@extract [$meta:ident, $name:ident, $handled:ident, $errors:ident]
        $field:ident : $ty:ty, $($rename:literal)? = skip) => {};
    (@extract [$meta:ident, $name:ident, $handled:ident, $errors:ident]
        $field:ident : $ty:ty, $($rename:literal)? = flatten) => {};
    (@extract [$meta:ident, $name:ident, $handled:ident, $errors:ident]
        $field:ident : $ty:ty, $($rename:literal)? = multiple $($rest:tt)*) => {
        if !$handled && $name == $crate::impl_from_meta!(@name $field $($rename)?) {
            $handled = true;
            let __len = $field.len();
            let __parsed = $crate::impl_from_meta!(@parse [$meta] $ty = $($rest)*)
                .map_err(|__error| {
                    __error
                        .with_span_span($meta.full_span)
                        .at(::std::format!(
                            "{}[{}]",
                            $crate::impl_from_meta!(@name $field $($rename)?),
                            __len,
                        ))
                });
            if let ::core::option::Option::Some(__value) = $errors.handle(__parsed) {
                $field.push(__value);
            }
        }
    };
    (@extract [$meta:ident, $name:ident, $handled:ident, $errors:ident]
        $field:ident : $ty:ty, $($rename:literal)? = $($rest:tt)*) => {
        if !$handled && $name == $crate::impl_from_meta!(@name $field $($rename)?) {
            $handled = true;
            if $field.0 {
                $errors.push(
                    $crate::meta::ConfigError::duplicate_field(
                        $crate::impl_from_meta!(@name $field $($rename)?),
                    )
                    .with_span_span($meta.full_span),
                );
            } else {
                $field.0 = true;
                let __parsed = $crate::impl_from_meta!(@parse [$meta] $ty = $($rest)*)
                    .map_err(|__error| {
                        __error
                            .with_span_span($meta.full_span)
                            .at($crate::impl_from_meta!(@name $field $($rename)?))
                    });
                $field.1 = $errors.handle(__parsed);
            }
        }
    };

    (@parse [$meta:ident] $ty:ty =) => {
        <$ty as $crate::meta::FromMeta>::from_nested_meta($meta)
    };
    (@parse [$meta:ident] $ty:ty = with($path:path)) => {
        $path($meta)
    };
    (@parse [$meta:ident] $ty:ty = with($path:path) map($map:path)) => {
        $path($meta).map($map)
    };
    (@parse [$meta:ident] $ty:ty = default) => {
        <$ty as $crate::meta::FromMeta>::from_nested_meta($meta)
    };
    (@parse [$meta:ident] $ty:ty = default with($path:path)) => {
        $path($meta)
    };
    (@parse [$meta:ident] $ty:ty = default with($path:path) map($map:path)) => {
        $path($meta).map($map)
    };

    (@after [$flatten:ident, $flatten_consumed:ident, $errors:ident] $field:ident : $ty:ty = flatten) => {
        $flatten_consumed = true;
        match <$ty as $crate::meta::FromMeta>::from_list(&$flatten) {
            ::core::result::Result::Ok(__value) => $field = ::core::option::Option::Some(__value),
            ::core::result::Result::Err(__error) => $errors.push(__error),
        }
    };
    (@after [$flatten:ident, $flatten_consumed:ident, $errors:ident] $field:ident : $ty:ty = $($rest:tt)*) => {};

    (@require [$errors:ident] $field:ident : $ty:ty, $($rename:literal)? = skip) => {};
    (@require [$errors:ident] $field:ident : $ty:ty, $($rename:literal)? = flatten) => {};
    (@require [$errors:ident] $field:ident : $ty:ty, $($rename:literal)? = multiple $($rest:tt)*) => {};
    (@require [$errors:ident] $field:ident : $ty:ty, $($rename:literal)? = default $($rest:tt)*) => {};
    (@require [$errors:ident] $field:ident : $ty:ty, $($rename:literal)? = $($rest:tt)*) => {
        if !$field.0 {
            match <$ty as $crate::meta::FromMeta>::from_none() {
                ::core::option::Option::Some(__fallback) => {
                    $field.1 = ::core::option::Option::Some(__fallback);
                }
                ::core::option::Option::None => {
                    $errors.push(
                        $crate::meta::ConfigError::missing_field(
                            $crate::impl_from_meta!(@name $field $($rename)?),
                        ),
                    );
                }
            }
        }
    };

    (@init $field:ident : $ty:ty = skip) => { $field };
    (@init $field:ident : $ty:ty = flatten) => { $field.expect("BUG: uninitialized field was not checked") };
    (@init $field:ident : $ty:ty = multiple $($rest:tt)*) => { $field };
    (@init $field:ident : $ty:ty = default $($rest:tt)*) => {
        match $field.1 {
            ::core::option::Option::Some(__value) => __value,
            ::core::option::Option::None => ::core::default::Default::default(),
        }
    };
    (@init $field:ident : $ty:ty = $($rest:tt)*) => {
        $field.1.expect("BUG: uninitialized field was not checked")
    };
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::meta::parse_nested_meta;
    use quote::ToTokens;

    fn list(src: &str) -> Vec<NestedMeta> {
        parse_nested_meta(src.parse().unwrap()).unwrap()
    }

    fn parse_string(meta: &NestedMeta) -> ConfigResult<String> {
        String::from_nested_meta(meta)
    }

    #[test]
    fn unknown_field_suggests_the_closest_name() {
        let error = ConfigError::unknown_field_with_alts("nam", &["name", "value"]);
        assert_eq!(
            error.to_string(),
            "Unknown field: `nam`. Did you mean `name`?"
        );
    }

    #[test]
    fn unknown_field_lists_alternates_without_a_close_match() {
        let error = ConfigError::unknown_field_with_alts("zzz", &["alpha", "beta"]);
        assert_eq!(
            error.to_string(),
            "Unknown field: `zzz`. Available values: `alpha`, `beta`"
        );

        let bare = ConfigError::unknown_field_with_alts("zzz", &[]);
        assert_eq!(bare.to_string(), "Unknown field: `zzz`");
    }

    #[test]
    fn locations_are_joined_root_first() {
        let error = ConfigError::missing_field("name").at("field").at("builder");
        assert_eq!(error.to_string(), "Missing field `name` at builder/field");
    }

    #[test]
    fn a_collection_gives_its_locations_to_every_error() {
        let error = ConfigError::multiple(vec![
            ConfigError::missing_field("a"),
            ConfigError::custom("b"),
        ])
        .at("field")
        .at("builder");
        let rendered: Vec<String> = error
            .into_vec()
            .into_iter()
            .map(|error| error.to_string())
            .collect();
        assert_eq!(
            rendered,
            ["Missing field `a` at builder/field", "b at builder/field"]
        );
    }

    #[test]
    fn accumulator_keeps_every_error() {
        let mut errors = ConfigError::accumulator();
        errors.push(ConfigError::missing_field("a"));
        errors.extend([ConfigError::duplicate_field("b")]);
        assert_eq!(errors.handle(Ok::<_, ConfigError>(1)), Some(1));
        let failed: Option<u8> = errors.handle(Err(ConfigError::custom("c")));
        assert_eq!(failed, None);

        let error = errors.finish().unwrap_err();
        assert_eq!(
            error.to_string(),
            "Multiple errors: (Missing field `a`, Duplicate field `b`, c)"
        );
    }

    #[test]
    fn one_error_is_not_wrapped() {
        let mut errors = ConfigError::accumulator();
        errors.push(ConfigError::custom("only"));
        assert_eq!(errors.finish().unwrap_err().to_string(), "only");
    }

    #[test]
    fn write_errors_emits_one_compile_error_per_error() {
        let mut errors = ConfigError::accumulator();
        errors.push(ConfigError::custom("first"));
        errors.push(ConfigError::missing_field("second").at("field"));
        let tokens = errors.finish().unwrap_err().write_errors().to_string();
        assert_eq!(tokens.matches("compile_error").count(), 2, "{tokens}");
        assert!(tokens.contains("first"), "{tokens}");
        assert!(
            tokens.contains("Missing field `second` at field"),
            "{tokens}"
        );
    }

    #[test]
    fn write_errors_drops_locations_when_a_span_is_set() {
        let error = ConfigError::missing_field("second")
            .at("field")
            .with_span_span(Span::call_site());
        let tokens = error.write_errors().to_string();
        assert!(tokens.contains("Missing field `second`"), "{tokens}");
        assert!(!tokens.contains(" at field"), "{tokens}");
    }

    #[test]
    fn a_parse_error_keeps_its_span_and_message() {
        let error = ConfigError::from(crate::SpanError::new(Span::call_site(), "token"));
        assert_eq!(error.to_string(), "expected token");
    }

    #[test]
    fn flag_reads_a_bare_word() {
        let items = list("into");
        let flag = Flag::from_nested_meta(&items[0]).unwrap();
        assert!(flag.is_present());
        assert!(bool::from(flag));

        let absent = <Flag as FromMeta>::from_none().unwrap();
        assert!(!absent.is_present());
    }

    #[test]
    fn standard_types_read_their_shapes() {
        let items = list("s = \"x\", b = true, b2 = false, word, unit");
        assert_eq!(String::from_nested_meta(&items[0]).unwrap(), "x");
        assert!(bool::from_nested_meta(&items[1]).unwrap());
        assert!(!bool::from_nested_meta(&items[2]).unwrap());
        assert!(bool::from_nested_meta(&items[3]).unwrap());
        <()>::from_nested_meta(&items[4]).unwrap();

        assert_eq!(
            String::from_nested_meta(&items[1]).unwrap_err().to_string(),
            "Unexpected type `value`"
        );
        assert_eq!(
            bool::from_nested_meta(&items[0]).unwrap_err().to_string(),
            "Unexpected type `value`"
        );
        assert_eq!(
            String::from_nested_meta(&items[3]).unwrap_err().to_string(),
            "Unexpected meta-item format `word`"
        );
    }

    #[test]
    fn option_accepts_a_value_or_nothing() {
        let items = list("s = \"x\"");
        let some: Option<String> = FromMeta::from_nested_meta(&items[0]).unwrap();
        assert_eq!(some.as_deref(), Some("x"));
        let none: Option<String> = FromMeta::from_none().unwrap();
        assert_eq!(none, None);
    }

    #[test]
    fn punctuated_collects_a_list() {
        let items = list("a(T: Clone, U: Send)");
        let list: crate::punctuated::Punctuated<crate::generics::WherePredicate, ()> =
            FromMeta::from_nested_meta(&items[0]).unwrap();
        let bounded: Vec<String> = list
            .iter()
            .map(|predicate| predicate.bounded.to_token_stream().to_string())
            .collect();
        assert_eq!(bounded, ["T", "U"]);
    }

    #[test]
    fn where_predicate_reads_a_bound() {
        let items = list("T: Clone");
        let predicate = crate::generics::WherePredicate::from_nested_meta(&items[0]).unwrap();
        assert_eq!(predicate.bounded.to_token_stream().to_string(), "T");
    }

    #[derive(Debug, Default, PartialEq)]
    struct Inner {
        names: Vec<String>,
    }

    impl FromMeta for Inner {
        fn from_meta(_value: &MetaValue) -> Option<Self> {
            None
        }

        fn from_list(items: &[NestedMeta]) -> ConfigResult<Self> {
            Ok(Self {
                names: items.iter().map(meta_path_to_string).collect(),
            })
        }
    }

    #[derive(Debug)]
    struct Options {
        required: String,
        renamed: bool,
        skipped: u8,
        repeated: Vec<String>,
        nested: Inner,
    }

    crate::impl_from_meta! {
        impl [] Options [] [] {
            required: String = [];
            "alias" renamed: bool = [];
            skipped: u8 = [skip];
            repeated: Vec<String> = [multiple with(parse_string)];
            nested: Inner = [flatten];
        }
    }

    #[test]
    fn field_options_extract_repeat_flatten_and_skip() {
        let items = list("required = \"r\", alias, repeated = \"a\", repeated = \"b\", extra(1)");
        let options = <Options as FromMeta>::from_list(&items).unwrap();
        assert_eq!(options.required, "r");
        assert!(options.renamed);
        assert_eq!(options.skipped, 0);
        assert_eq!(options.repeated, ["a", "b"]);
        assert_eq!(options.nested.names, ["extra"]);
    }

    #[test]
    fn field_options_report_missing_and_duplicate_fields() {
        let missing = <Options as FromMeta>::from_list(&list("alias")).unwrap_err();
        assert_eq!(missing.to_string(), "Missing field `required`");

        let duplicate =
            <Options as FromMeta>::from_list(&list("alias, required = \"a\", required = \"b\""))
                .unwrap_err();
        assert_eq!(duplicate.to_string(), "Duplicate field `required`");
    }

    #[test]
    fn a_missing_renamed_field_uses_the_attribute_name() {
        let missing = <Options as FromMeta>::from_list(&list("required = \"r\"")).unwrap_err();
        assert_eq!(missing.to_string(), "Missing field `alias`");
    }

    #[derive(Debug)]
    struct Failing;

    impl FromMeta for Failing {
        fn from_list(_items: &[NestedMeta]) -> ConfigResult<Self> {
            Err(ConfigError::custom("flatten failed"))
        }
    }

    #[derive(Debug)]
    struct FlattenErrorOptions {
        required: String,
        nested: Failing,
    }

    crate::impl_from_meta! {
        impl [] FlattenErrorOptions [] [] {
            required: String = [];
            nested: Failing = [flatten];
        }
    }

    #[test]
    fn a_flatten_error_keeps_the_ones_already_accumulated() {
        let error = <FlattenErrorOptions as FromMeta>::from_list(&list("")).unwrap_err();
        let text = error.to_string();
        assert!(text.contains("flatten failed"), "{text}");
        assert!(text.contains("Missing field `required`"), "{text}");
    }

    #[derive(Debug)]
    struct Simple {
        name: String,
    }

    crate::impl_from_meta! {
        impl [] Simple [] [] {
            name: String = [];
        }
    }

    #[test]
    fn unknown_fields_are_reported_with_the_known_names() {
        let parsed = <Simple as FromMeta>::from_list(&list("name = \"y\"")).unwrap();
        assert_eq!(parsed.name, "y");

        let error =
            <Simple as FromMeta>::from_list(&list("nam = \"x\", name = \"y\"")).unwrap_err();
        assert_eq!(
            error.to_string(),
            "Unknown field: `nam`. Did you mean `name`?"
        );
    }

    #[derive(Debug)]
    struct AttrOptions {
        name: String,
    }

    crate::meta::impl_from_meta! {
        @attributes("helper")
        impl [] AttrOptions [] [] {
            name: String = [];
        }
    }

    #[test]
    fn from_attributes_reads_only_the_named_helper() {
        let attrs = crate::parse_stream(
            "#[other(name = \"no\")] #[helper(name = \"yes\")]"
                .parse()
                .unwrap(),
            crate::attrs::attributes,
        )
        .unwrap();
        let parsed = <AttrOptions as FromAttributes>::from_attributes(&attrs).unwrap();
        assert_eq!(parsed.name, "yes");
    }
}
