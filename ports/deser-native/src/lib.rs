//! Native deser derive semantics and code generation.
//!
//! Modules import winnow-syn directly; there is no `crate::attrs` /
//! `crate::ty` re-export layer.

pub(crate) mod codegen;
pub(crate) mod de;
pub(crate) mod derive_levels;
pub(crate) mod deser_attrs;
pub(crate) mod deser_rules;
pub(crate) mod enums;
pub(crate) mod open_enum;
pub(crate) mod ser;

pub(crate) use codegen::{
    AdapterMode, Direction, expand_both, expand_deserialize, expand_serialize,
};
pub(crate) use deser_attrs::{DeserAttrs, Direction as AttrDirection};

winnow_syn::impl_spanned!(deser_attrs::Name => |this| match this {
    deser_attrs::Name::Lit(_) => winnow_syn::Span::call_site(),
    deser_attrs::Name::Expr(e) => e.span(),
});

winnow_syn::impl_spanned!(deser_attrs::TypeDefault => |this| match this {
    deser_attrs::TypeDefault::Implicit => winnow_syn::Span::call_site(),
    deser_attrs::TypeDefault::Explicit(e) => e.span(),
    deser_attrs::TypeDefault::Verbatim(tokens) => tokens
        .clone()
        .into_iter()
        .next()
        .map(|tt| tt.span())
        .unwrap_or_else(winnow_syn::Span::call_site),
});

winnow_syn::impl_spanned!(deser_attrs::Diagnostic => span);

/// Diagnostics from the validation path that the derive entry point should
/// report before generating code. `None` means the input passed every rule.
pub(crate) fn validation_diagnostics(
    input: &winnow_syn::derive::DeriveInput,
    direction: Direction,
) -> Option<proc_macro2::TokenStream> {
    let parsed = derive_levels::ParsedInput::parse(input, direction);
    let mut diagnostics = parsed.diagnostics.clone();
    derive_levels::validate_all(&parsed, &mut diagnostics);
    (!diagnostics.is_empty()).then(|| render_policy_diagnostics(&diagnostics))
}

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

type Expand = fn(
    proc_macro2::TokenStream,
    proc_macro2::TokenStream,
) -> Result<proc_macro2::TokenStream, winnow_syn::SpanError>;

fn expand(
    args: proc_macro::TokenStream,
    input: proc_macro::TokenStream,
    function: Expand,
) -> proc_macro::TokenStream {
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
#[proc_macro_attribute]
pub fn open_enum(
    args: proc_macro::TokenStream,
    input: proc_macro::TokenStream,
) -> proc_macro::TokenStream {
    expand(args, input, crate::open_enum::expand_open_enum)
}

/// `#[deser::variant]` on an implementation of an open enum trait.
#[proc_macro_attribute]
pub fn variant(
    args: proc_macro::TokenStream,
    input: proc_macro::TokenStream,
) -> proc_macro::TokenStream {
    expand(args, input, crate::open_enum::expand_variant)
}

use quote::{quote, quote_spanned};
use winnow_syn::derive::derive_input_with_helpers;

fn expand_derive(
    input: proc_macro::TokenStream,
    which: codegen::Direction,
) -> proc_macro::TokenStream {
    let tokens: proc_macro2::TokenStream = input.into();
    let input = match derive_input_with_helpers(tokens, &["deser"]) {
        Ok(input) => input,
        Err(err) => {
            let msg = format!("deser derive: expected {}", err.expected);
            let span = err.span;
            return quote_spanned! { span=> compile_error!(#msg); }.into();
        }
    };
    // Semantic rules are reported before code generation, so invalid attribute
    // combinations get a targeted diagnostic instead of questionable impls.
    if let Some(diagnostics) = crate::validation_diagnostics(&input, which) {
        return diagnostics.into();
    }
    let result = match which {
        codegen::Direction::Serialize => codegen::expand_serialize(&input),
        codegen::Direction::Deserialize => codegen::expand_deserialize(&input),
    };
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

// In tests/, which the benchmark does not copy; here, because a proc-macro crate exports only macros.
#[cfg(test)]
#[path = "../tests/compile_fail.rs"]
mod compile_fail;
#[cfg(test)]
#[path = "../tests/conformance.rs"]
mod conformance;
#[cfg(test)]
#[path = "../tests/conformance_smoke.rs"]
mod conformance_smoke;

#[cfg(test)]
mod tests {
    use super::*;
    use winnow_syn::error::Spanned as _;

    #[test]
    fn policy_errors_point_at_the_offending_node() {
        let parsed =
            winnow_syn::derive::derive_input("struct S { f: u8 }".parse().unwrap()).unwrap();
        let winnow_syn::derive::Data::Struct(winnow_syn::derive::Fields::Named(fields)) =
            &parsed.data
        else {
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
                winnow_syn::TokenTree::Ident(i) if i == "compile_error" => Some(i.span()),
                _ => None,
            })
            .collect();
        assert_eq!(spans.len(), 2);
        assert!(winnow_syn::error::same_span(spans[0], field.span()));
        assert!(winnow_syn::error::same_span(spans[1], parsed.ident.span()));
    }
}
