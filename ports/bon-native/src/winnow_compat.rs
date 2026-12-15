//! Boundary helpers between `bon`'s macros and `winnow-syn`.
//!
//! Ported syntax-processing modules parse with `winnow-syn` and keep the
//! result in its AST. The helpers here normalize raw token input for those
//! parsers and convert their errors into the crate's error type.

use crate::util::prelude::*;

/// Converts a winnow-syn error into the crate's error type.
pub(crate) fn winnow_error(error: winnow_syn::SpanError) -> Error {
    winnow_syn::meta::ConfigError::from(error)
}

/// Validates that every function body in `item` is syntactically complete.
///
/// winnow-syn keeps function bodies as raw token groups, while syn parsed
/// them, so this preserves the old behavior of rejecting an incomplete item
/// at the entry point. The walk and the block parsing live in
/// [`winnow_syn::item::validate_fn_bodies`]; this keeps bon's syn-style
/// wording for the diagnostics.
pub(crate) fn validate_item_syntax(item: &winnow_syn::item::Item) -> Result<()> {
    match winnow_syn::item::validate_fn_bodies(item) {
        Ok(()) => Ok(()),
        // A failure at the end of the input is an incomplete body. The token
        // the block parser wants at that point is the block's closing brace,
        // so use the wording syn used.
        Err(error) if error.at_end() => {
            let expected = match error.expected {
                "token" => "curly braces".to_owned(),
                other => other.to_owned(),
            };
            Err(
                Error::custom(format!("unexpected end of input, expected {expected}"))
                    .with_span_span(error.span),
            )
        }
        Err(error) => Err(winnow_error(error)),
    }
}
