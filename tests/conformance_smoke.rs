//! First conformance smoke test: real `#[deser(...)]` spellings lifted from
//! the read-only deser checkout, plus one real derive-shaped item.
//!
//! The full directory walker lives in `conformance.rs`; this file is kept
//! independent of that checkout so the basic surface stays pinned everywhere.

use deser_derive_winnow::deser_attrs::{DeserAttrs, Level};
use winnow_syn::derive::derive_input;
use winnow_syn::error::{render, render_result, same_span, Spanned};
use winnow_syn::{Span, TokenStream};

/// Attribute bodies copied verbatim from deser 0.10.2's tests and derive docs.
const REAL_ATTRIBUTES: &[(&str, Level)] = &[
    (r#"default"#, Level::Container),
    (r#"deny_unknown_fields"#, Level::Container),
    (
        r#"rename_all = "camelCase", tag = "kind", content = "data""#,
        Level::Container,
    ),
    (r#"alias = "a", alias = "alpha""#, Level::Container),
    (r#"alias_all = "lowercase", tag = "type""#, Level::Container),
    (r#"as = BTreeMap<_, Hex>"#, Level::Container),
    (r#"as = (DisplayFromStr, DisplayFromStr)"#, Level::Container),
    (r#"bound(T: Clone, U: Send)"#, Level::Container),
    (
        r#"skip_serializing_if = std::ops::Not::not"#,
        Level::NamedField,
    ),
    (
        r#"deserialize_as = deser::adapters::FromInto<T>"#,
        Level::NamedField,
    ),
    (r#"skip, rename = "removed""#, Level::NamedField),
];

#[test]
fn real_deser_attribute_spellings_parse() {
    for (src, level) in REAL_ATTRIBUTES {
        let tokens: TokenStream = src.parse().unwrap_or_else(|e| panic!("{src}: {e}"));
        let parsed = DeserAttrs::parse(tokens, *level)
            .unwrap_or_else(|e| panic!("{src}: failed to parse: {e:?}"));
        assert!(!parsed.seen.is_empty(), "{src}: no attributes seen");
    }
}

#[test]
fn real_derive_shaped_item_parses() {
    // deser/tests/test_de_derive.rs, `default` container test.
    let src: TokenStream = r#"
        #[derive(Deserialize, Default)]
        #[deser(default)]
        pub struct MyContainer {
            field1: usize,
            #[deser(default)]
            field2: bool,
        }
    "#
    .parse()
    .unwrap();
    let parsed = render_result(derive_input(src)).expect("real item should parse");
    assert_eq!(parsed.ident.to_string(), "MyContainer");
    assert_eq!(parsed.attrs.len(), 2);
    assert!(same_span(Spanned::span(&parsed), parsed.ident.span()));
}

#[test]
fn rejected_real_spelling_renders_with_span_and_expected() {
    // deser rejects unknown rename styles; so do we, with a pinned expected.
    let tokens: TokenStream = r#"rename_all = "nope""#.parse().unwrap();
    let failure = DeserAttrs::parse(tokens.clone(), Level::Container).unwrap_err();
    let error = winnow_syn::error::error_of(&failure).unwrap();
    assert_eq!(error.expected, "unknown rename_all style");
    let rendered = render(error).with_note("use one of the eight deser styles");
    assert!(rendered.message().contains("unknown rename_all style"));
    // `Expr::Lit` carries a call-site span, so this diagnostic points there.
    assert!(same_span(rendered.span, Span::call_site()));
}
