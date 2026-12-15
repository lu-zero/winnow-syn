use crate::util::prelude::*;
use proc_macro2::Ident;
use winnow_syn::derive::{Visibility, VisibilityKind, visibility_from_tokens};
use winnow_syn::path::Path;

pub(crate) trait VisibilityExt {
    /// Returns a [`Visibility`] that is equivalent to the current visibility
    /// but for an item that is inside of the child module. This basically does
    /// the following conversions.
    ///
    /// - `pub` -> `pub` (unchanged)
    /// - `pub(crate)` -> `pub(crate)` (unchanged)
    /// - `pub(self)` or ` ` (default private visibility) -> `pub(super)`
    /// - `pub(super)` -> `pub(in super::super)`
    /// - `pub(in relative::path)` -> `pub(in super::relative::path)`
    /// - `pub(in ::absolute::path)` -> `pub(in ::absolute::path)` (unchanged)
    /// - `pub(in crate::path)` -> `pub(in crate::path)` (unchanged)
    /// - `pub(in self::path)` -> `pub(in super::path)`
    /// - `pub(in super::path)` -> `pub(in super::super::path)`
    ///
    /// Note that absolute paths in `pub(in ...)` are not supported with Rust 2018+,
    /// according to the [Rust reference]:
    ///
    /// > Edition Differences: Starting with the 2018 edition, paths for pub(in path)
    /// > must start with crate, self, or super. The 2015 edition may also use paths
    /// > starting with :: or modules from the crate root.
    ///
    /// # Errors
    ///
    /// This function may return an error if it encounters some unexpected syntax.
    /// For example, some syntax that isn't known to the latest version of Rust
    /// this code was written for.
    ///
    /// [Rust reference]: https://doc.rust-lang.org/reference/visibility-and-privacy.html#pubin-path-pubcrate-pubsuper-and-pubself
    fn into_equivalent_in_child_module(self) -> Result<Visibility>;
}

impl VisibilityExt for Visibility {
    fn into_equivalent_in_child_module(self) -> Result<Visibility> {
        match self.kind {
            VisibilityKind::Public => Ok(self),
            VisibilityKind::Inherited => Ok(visibility_from_tokens(quote!(pub(super)))?),
            VisibilityKind::Restricted => {
                let path = match &self.path {
                    Some(path) => path.clone(),
                    None => {
                        bail!(
                            &self,
                            "Expected a path inside of `pub(...)` but found none. This may be \
                            because a new syntax for visibility was released in a newer Rust \
                            version, but this crate doesn't support it."
                        )
                    }
                };

                if self.in_token.is_none() {
                    if path.is_ident("crate") {
                        return Ok(self);
                    }

                    if path.is_ident("super") {
                        return Ok(visibility_from_tokens(quote!(pub(in super::super)))?);
                    }

                    if path.is_ident("self") {
                        return Ok(visibility_from_tokens(quote!(pub(super)))?);
                    }

                    bail!(
                        &self,
                        "Expected either `crate` or `super` or `in some::path` inside of \
                        `pub(...)` but got something else. This may be because a new \
                        syntax for visibility was released in a newer Rust version, \
                        but this crate doesn't support it."
                    );
                }

                if path.leading_colon {
                    return Ok(self);
                }

                if path
                    .segments
                    .first()
                    .is_some_and(|segment| segment.ident == "crate")
                {
                    return Ok(self);
                }

                let mut path = path;
                if let Some(first_segment) = path.segments.first_mut()
                    && first_segment.ident == "self"
                {
                    let span = first_segment.ident.span();
                    first_segment.ident = Ident::new("super", span);
                    return Ok(visibility_from_tokens(quote!(pub(in #path)))?);
                }

                path.segments.insert(
                    0,
                    winnow_syn::path::PathSegment {
                        ident: Ident::new("super", Span::call_site()),
                        args: Default::default(),
                    },
                );

                Ok(visibility_from_tokens(quote!(pub(in #path)))?)
            }
        }
    }
}

/// The `pub` path of a restricted visibility, used by the error messages.
#[allow(dead_code)]
fn path_display(path: &Path) -> String {
    path.segments
        .iter()
        .map(|segment| segment.ident.to_string())
        .collect::<Vec<_>>()
        .join("::")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(text: &str) -> Visibility {
        Visibility::try_from(text.parse::<TokenStream>().unwrap()).unwrap()
    }

    #[test]
    fn all_tests() {
        #[track_caller]
        fn test(vis: &str, expected: &str) {
            let actual = parse(vis).into_equivalent_in_child_module().unwrap();
            let expected = parse(expected);
            assert!(
                actual.tokens.to_string() == expected.tokens.to_string(),
                "got:\nactual: {}\nexpected: {}",
                actual.tokens,
                expected.tokens
            );
        }

        test("pub", "pub");
        test("pub(crate)", "pub(crate)");
        test("pub(self)", "pub(super)");
        test("", "pub(super)");
        test("pub(super)", "pub(in super::super)");

        test("pub(in relative::path)", "pub(in super::relative::path)");
        test("pub(in crate::path)", "pub(in crate::path)");
        test("pub(in self::path)", "pub(in super::path)");
        test("pub(in super::path)", "pub(in super::super::path)");

        test("pub(in ::absolute::path)", "pub(in ::absolute::path)");
    }
}
