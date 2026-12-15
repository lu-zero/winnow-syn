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

/// Removes invisible (`None`-delimited) groups, which `macro_rules!` inserts
/// around substituted fragments.  winnow-syn's parsers already see through
/// them; this stays for callers that parse a raw group's contents directly.
///
/// This is [`winnow_syn::flatten_invisible_groups`]: grouping is preserved
/// where it matters, since attribute contents and brace groups (function
/// bodies, blocks, const-generic expressions) are kept as they are.
pub(crate) fn normalize_none_groups(tokens: TokenStream) -> TokenStream {
    winnow_syn::flatten_invisible_groups(tokens)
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

#[cfg(test)]
mod tests {
    use super::*;
    use proc_macro2::{Delimiter, Group, TokenTree};

    #[test]
    fn normalize_splices_invisible_groups_but_keeps_braces() {
        let invisible = TokenTree::Group(Group::new(Delimiter::None, "a + b".parse().unwrap()));
        let mut tokens = TokenStream::new();
        tokens.extend([invisible]);
        tokens.extend(quote::quote! { { c } });

        let normalized: Vec<TokenTree> = normalize_none_groups(tokens).into_iter().collect();
        assert_eq!(normalized.len(), 4, "{normalized:?}");
        assert!(matches!(&normalized[0], TokenTree::Ident(i) if i == "a"));
        assert!(matches!(&normalized[1], TokenTree::Punct(p) if p.as_char() == '+'));
        assert!(matches!(&normalized[2], TokenTree::Ident(i) if i == "b"));
        assert!(matches!(&normalized[3], TokenTree::Group(g) if g.delimiter() == Delimiter::Brace));
    }
}
