//! Deser derive semantics and code generation built on winnow-syn.
//!
//! The generic Rust-syntax grammar lives in `winnow-syn`; everything here is
//! deser-specific: attribute names, validation, adapter rules and generated
//! `Serialize`/`Deserialize` impls.

// Keep the moved modules' `crate::attrs` / `crate::ty` imports working; the
// generic syntax lives in winnow-syn.
pub use winnow::error::ErrMode;
pub use winnow_syn::{
    angle_args, group_with, ident, keyword, literal, parse_stream, punct, raw_until_comma,
    split_commas, token_vec,
};
pub use winnow_syn::{
    attrs, derive, emit, error, expr, generics, item, meta, pat, path, ty, Delimiter, Group, Ident,
    Input, Literal, PResult, SharedStr, Span, SpanError, TokenStream, TokenTree,
};

pub mod codegen;
pub mod de;
pub mod derive_levels;
pub mod deser_attrs;
pub mod deser_rules;
pub mod enums;
pub mod open_enum;
pub mod ser;

pub use codegen::{expand_both, expand_deserialize, expand_serialize, AdapterMode, Direction};
pub use deser_attrs::{DeserAttrs, Direction as AttrDirection};

winnow_syn::impl_spanned!(deser_attrs::Name => |this| match this {
    deser_attrs::Name::Lit(_) => Span::call_site(),
    deser_attrs::Name::Expr(e) => e.span(),
});

winnow_syn::impl_spanned!(deser_attrs::TypeDefault => |this| match this {
    deser_attrs::TypeDefault::Implicit => Span::call_site(),
    deser_attrs::TypeDefault::Explicit(e) => e.span(),
    deser_attrs::TypeDefault::Verbatim(tokens) => tokens
        .clone()
        .into_iter()
        .next()
        .map(|tt| tt.span())
        .unwrap_or_else(Span::call_site),
});

winnow_syn::impl_spanned!(deser_attrs::Diagnostic => span);

/// Render the collected derive-policy errors as `compile_error!` tokens.
pub fn render_policy_diagnostics(
    diagnostics: &deser_attrs::Diagnostics,
) -> proc_macro2::TokenStream {
    diagnostics.to_compile_error()
}

#[cfg(test)]
mod tests {
    use super::*;
    use proc_macro2::TokenTree;
    use winnow_syn::error::Spanned as _;

    #[test]
    fn policy_errors_point_at_the_offending_node() {
        let parsed = derive::derive_input("struct S { f: u8 }".parse().unwrap()).unwrap();
        let derive::Data::Struct(derive::Fields::Named(fields)) = &parsed.data else {
            panic!("named fields");
        };
        let field = &fields[0];

        let mut diagnostics = deser_attrs::Diagnostics::new();
        diagnostics.error(field.span(), "first policy error");
        diagnostics.error(parsed.ident.span(), "second policy error");
        let all = render_policy_diagnostics(&diagnostics);
        let text = all.to_string();
        assert!(text.contains("first policy error"), "{text}");
        assert!(text.contains("second policy error"), "{text}");
        let spans: Vec<_> = all
            .into_iter()
            .filter_map(|tt| match tt {
                TokenTree::Ident(i) if i == "compile_error" => Some(i.span()),
                _ => None,
            })
            .collect();
        assert_eq!(spans.len(), 2);
        assert!(error::same_span(spans[0], field.span()));
        assert!(error::same_span(spans[1], parsed.ident.span()));
    }
}
