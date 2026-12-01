//! Deser derive semantics and code generation built on winnow-syn.
//!
//! The generic Rust-syntax grammar lives in `winnow-syn`; everything here is
//! deser-specific: attribute names, validation, adapter rules and generated
//! `Serialize`/`Deserialize` impls.

// Keep the moved modules' `crate::attrs` / `crate::ty` imports working; the
// generic syntax lives in winnow-syn.
pub(crate) use winnow::error::ErrMode;
pub(crate) use winnow_syn::{
    angle_args, group_with, ident, keyword, literal, parse_stream, punct, raw_until_comma,
    split_commas, token_vec,
};
pub(crate) use winnow_syn::{
    attrs, derive, emit, error, expr, generics, item, meta, pat, path, ty, Delimiter, Group, Ident,
    Input, Literal, PResult, SharedStr, Span, SpanError, TokenStream, TokenTree,
};

pub(crate) mod codegen;
pub(crate) mod de;
pub(crate) mod derive_levels;
pub(crate) mod deser_attrs;
pub(crate) mod deser_rules;
pub(crate) mod enums;
#[cfg(feature = "open-enums")]
pub(crate) mod open_enum;
pub(crate) mod ser;

pub(crate) use codegen::{expand_both, expand_deserialize, expand_serialize, AdapterMode, Direction};
pub(crate) use deser_attrs::{DeserAttrs, Direction as AttrDirection};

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
pub(crate) fn render_policy_diagnostics(
    diagnostics: &deser_attrs::Diagnostics,
) -> proc_macro2::TokenStream {
    diagnostics.to_compile_error()
}


// Proc-macro attributes must be declared at the crate root, so this file is
// included here rather than compiled as a submodule.
// Thin `proc_macro_attribute` entry points for open enums.
//
// The parsing and code generation live in `winnow-syn::open_enum`; this file
// only converts between the proc-macro and proc-macro2 token streams and turns
// a span-aware error into a `compile_error!`.
// It is meant to be `include!`d at the root of a proc-macro crate.


#[cfg(feature = "open-enums")]
type Expand = fn(
    proc_macro2::TokenStream,
    proc_macro2::TokenStream,
) -> Result<proc_macro2::TokenStream, winnow_syn::SpanError>;

#[cfg(feature = "open-enums")]
fn expand(args: proc_macro::TokenStream, input: proc_macro::TokenStream, function: Expand) -> proc_macro::TokenStream {
    let args: proc_macro2::TokenStream = args.into();
    let input: proc_macro2::TokenStream = input.into();
    match function(args, input) {
        Ok(tokens) => tokens.into(),
        Err(err) => {
            let message = format!("deser open enum: expected {}", err.expected);
            let span = err.span;
            quote::quote_spanned! {span=> compile_error!(#message); }.into()
        }
    }
}

/// `#[deser::open_enum]` on a trait.
#[cfg(feature = "open-enums")]
#[proc_macro_attribute]
pub fn open_enum(args: proc_macro::TokenStream, input: proc_macro::TokenStream) -> proc_macro::TokenStream {
    expand(args, input, crate::open_enum::expand_open_enum)
}

/// `#[deser::variant]` on an implementation of an open enum trait.
#[cfg(feature = "open-enums")]
#[proc_macro_attribute]
pub fn variant(args: proc_macro::TokenStream, input: proc_macro::TokenStream) -> proc_macro::TokenStream {
    expand(args, input, crate::open_enum::expand_variant)
}


use quote::{quote, quote_spanned};
use winnow_syn::derive::derive_input_with_helpers;

fn expand_derive(
    input: proc_macro::TokenStream,
    which: codegen::Direction,
) -> proc_macro::TokenStream {
    let tokens: proc_macro2::TokenStream = input.into();
    let result = derive_input_with_helpers(tokens, &["deser"])
        .map_err(|err| {
            err.into_inner().unwrap_or_else(|_| {
                winnow_syn::SpanError::new(winnow_syn::Span::call_site(), "incomplete input")
            })
        })
        .and_then(|input| match which {
            codegen::Direction::Serialize => codegen::expand_serialize(&input),
            codegen::Direction::Deserialize => codegen::expand_deserialize(&input),
        });
    match result {
        Ok(tokens) => tokens.into(),
        Err(err) => {
            let msg = format!("deser derive: expected {}", err.expected);
            let span = err.span;
            quote_spanned! { span=> compile_error!(#msg); }.into()
        }
    }
}

#[proc_macro_derive(Serialize, attributes(deser))]
pub fn derive_serialize(input: proc_macro::TokenStream) -> proc_macro::TokenStream {
    expand_derive(input, codegen::Direction::Serialize)
}

#[proc_macro_derive(Deserialize, attributes(deser))]
pub fn derive_deserialize(input: proc_macro::TokenStream) -> proc_macro::TokenStream {
    expand_derive(input, codegen::Direction::Deserialize)
}

// Keep quote imported for the diagnostic emission above.
#[allow(dead_code)]
fn _quote_marker() -> proc_macro2::TokenStream {
    quote! {}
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
