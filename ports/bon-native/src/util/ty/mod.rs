mod match_types;

pub(crate) use match_types::respan_unsupported;

use crate::util::prelude::*;
use winnow_syn::Ident;
use winnow_syn::path::{GenericArg, Path};
use winnow_syn::ty::Type;

pub(crate) trait TypeExt {
    /// Try downcasting the type to [`Type::Path`]
    fn as_path(&self) -> Option<&Path>;

    /// Try downcasting the type to [`Type::Path`]. If it has a [`winnow_syn::path::QSelf`]
    /// then this method will return `None`.
    fn as_path_no_qself(&self) -> Option<&Path>;

    /// Detects if the type is [`Option`] and returns its generic type parameter
    fn option_type_param(&self) -> Option<&Type>;

    /// Validates that this type is a generic type (path without a qself)
    /// which ends with the given last segment that passes the predicate
    /// `is_desired_last_segment`.
    fn as_generic_angle_bracketed_path(
        &self,
        is_desired_last_segment: impl FnOnce(&Ident) -> bool,
    ) -> Option<GenericAngleBracketedPath<'_>>;

    /// Heuristically detects if the type is [`Option`]
    fn is_option(&self) -> bool;

    /// Recursively strips the [`Type::Paren`] wrapper
    fn peel(&self) -> &Self;

    /// Returns `true` if the given type matches the pattern. The types match only if
    /// their tokens are equal or if they differ in the places where the pattern has
    /// a wildcard [`Type::Infer`] e.g. `Vec<i32>` matches the pattern `Vec<_>`.
    ///
    /// Any wildcards in `Self` will not be specially handled. Only wildcards in
    /// `pattern` have semantic meaning.
    fn matches(&self, pattern: &Type) -> Result<bool>;
}

impl TypeExt for Type {
    fn as_path(&self) -> Option<&Path> {
        match self.peel() {
            Self::Path(path) => Some(path),
            _ => None,
        }
    }

    fn as_path_no_qself(&self) -> Option<&Path> {
        let path = self.as_path()?;
        if path.qself.is_some() {
            return None;
        }
        Some(path)
    }

    fn option_type_param(&self) -> Option<&Type> {
        let ty = self.as_generic_angle_bracketed_path(|last_segment| last_segment == "Option")?;

        if ty.args.len() != 1 {
            return None;
        }

        let arg = ty.args.first()?;

        match arg {
            GenericArg::Type(arg) => Some(arg),
            _ => None,
        }
    }

    fn as_generic_angle_bracketed_path(
        &self,
        is_desired_last_segment: impl FnOnce(&Ident) -> bool,
    ) -> Option<GenericAngleBracketedPath<'_>> {
        let path = self.as_path_no_qself()?;

        let last_segment = path.segments.last()?;

        if !is_desired_last_segment(&last_segment.ident) {
            return None;
        }

        let args = &last_segment.args.args;

        Some(GenericAngleBracketedPath { path, args })
    }

    fn is_option(&self) -> bool {
        self.option_type_param().is_some()
    }

    fn peel(&self) -> &Self {
        match self {
            Self::Paren(paren) => paren.peel(),
            _ => self,
        }
    }

    fn matches(&self, pattern: &Type) -> Result<bool> {
        match_types::match_types(self, pattern)
    }
}

pub(crate) struct GenericAngleBracketedPath<'a> {
    pub(crate) path: &'a Path,
    pub(crate) args: &'a [GenericArg],
}
