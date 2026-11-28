//! Compile-fail corpus: text fixtures under `tests/compile_fail/`.
//!
//! Each fixture is a Rust snippet plus header comments:
//!
//! ```text
//! // error: <the SpanError::expected string>
//! // span:   <source text of the token the error must point at, or call_site>
//! // parser: attrs | deser | derive | generics | type | expr
//! // level:  Container | Variant | NamedField | UnnamedField   (deser only)
//! ```
//!
//! The harness parses the snippet, requires a parse error, and pins both the
//! expected form and the span. Spans are compared with [`error::same_span`]:
//! with proc-macro2's `span-locations` feature that pins the exact token;
//! without it proc-macro2 collapses every span to `call_site()` and the check
//! degrades to "the error carries a span" (documented in the WP8 report).

use std::fs;
use std::path::{Path, PathBuf};

use winnow::error::ErrMode;
use deser_derive_winnow::deser_attrs::{DeserAttrs, Level};
use winnow_syn::error::{self, same_span, Spanned};
use winnow_syn::{Span, SpanError, TokenStream, TokenTree};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Parser {
    Attrs,
    Deser,
    Derive,
    Generics,
    Type,
    Expr,
}

fn header(text: &str, key: &str) -> Option<String> {
    let prefix = format!("// {key}:");
    text.lines()
        .find_map(|line| line.trim().strip_prefix(&prefix).map(str::trim))
        .map(str::to_owned)
}

fn fixture_source(text: &str) -> String {
    text.lines()
        .filter(|line| !line.trim_start().starts_with("// "))
        .collect::<Vec<_>>()
        .join("\n")
}

fn level(hdr: Option<String>) -> Level {
    match hdr.as_deref() {
        Some("Variant") => Level::Variant,
        Some("NamedField") => Level::NamedField,
        Some("UnnamedField") => Level::UnnamedField,
        _ => Level::Container,
    }
}

fn parse_fixture(
    parser: Parser,
    tokens: TokenStream,
    lvl: Level,
) -> Result<(), ErrMode<SpanError>> {
    match parser {
        Parser::Attrs => winnow_syn::attrs::deser_meta(tokens).map(|_| ()),
        Parser::Deser => DeserAttrs::parse(tokens, lvl).map(|_| ()),
        Parser::Derive => winnow_syn::derive::derive_input(tokens).map(|_| ()),
        Parser::Generics => winnow_syn::generics::parse_generics(tokens).map(|_| ()),
        Parser::Type => winnow_syn::ty::parse_type(tokens).map(|_| ()),
        Parser::Expr => winnow_syn::expr::parse_expr(tokens).map(|_| ()),
    }
}

fn tokens_with_text(tokens: &TokenStream, text: &str, out: &mut Vec<Span>) {
    for tt in tokens.clone() {
        match tt {
            TokenTree::Group(g) => tokens_with_text(&g.stream(), text, out),
            other => {
                if other.to_string() == text {
                    out.push(Spanned::span(&other));
                }
            }
        }
    }
}

fn check_fixture(path: &Path) -> ErrMode<SpanError> {
    let text = fs::read_to_string(path).unwrap();
    let expected =
        header(&text, "error").unwrap_or_else(|| panic!("{}: missing // error", path.display()));
    let span_marker =
        header(&text, "span").unwrap_or_else(|| panic!("{}: missing // span", path.display()));
    let parser = match header(&text, "parser").as_deref() {
        Some("attrs") => Parser::Attrs,
        Some("deser") => Parser::Deser,
        Some("derive") => Parser::Derive,
        Some("generics") => Parser::Generics,
        Some("type") => Parser::Type,
        Some("expr") => Parser::Expr,
        other => panic!("{}: bad // parser: {other:?}", path.display()),
    };
    let lvl = level(header(&text, "level"));
    let tokens: TokenStream = fixture_source(&text)
        .parse()
        .unwrap_or_else(|e| panic!("{}: invalid fixture source: {e}", path.display()));

    let failure = parse_fixture(parser, tokens.clone(), lvl)
        .expect_err(&format!("{}: fixture unexpectedly parsed", path.display()));
    let err = error::error_of(&failure).expect("failure must carry a SpanError");
    assert_eq!(
        err.expected,
        expected,
        "{}: wrong expected form",
        path.display()
    );

    if span_marker == "call_site" {
        assert!(
            same_span(err.span, Span::call_site()),
            "{}: expected call_site span",
            path.display()
        );
    } else {
        let mut candidates = Vec::new();
        tokens_with_text(&tokens, &span_marker, &mut candidates);
        assert!(
            !candidates.is_empty(),
            "{}: no token {span_marker:?}",
            path.display()
        );
        assert!(
            candidates.iter().any(|s| same_span(err.span, *s)),
            "{}: error span does not point at {span_marker:?}",
            path.display()
        );
    }
    failure
}

fn fixtures() -> Vec<PathBuf> {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/compile_fail");
    let mut files: Vec<_> = fs::read_dir(&dir)
        .unwrap_or_else(|e| panic!("missing corpus at {}: {e}", dir.display()))
        .filter_map(Result::ok)
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|ext| ext == "rs"))
        .collect();
    files.sort();
    files
}

#[test]
fn compile_fail_corpus() {
    let files = fixtures();
    assert!(
        files.len() >= 10,
        "expected a corpus, found {}",
        files.len()
    );
    for file in &files {
        check_fixture(file);
    }
    println!("compile-fail corpus: {} fixtures passed", files.len());
}

#[test]
fn rendering_a_corpus_error_is_spanned() {
    let path = fixtures()
        .into_iter()
        .find(|p| p.file_name().is_some_and(|n| n == "duplicate_flag.rs"))
        .expect("duplicate_flag fixture");
    let failure = check_fixture(&path);
    let rendered = error::render(error::error_of(&failure).unwrap());
    assert_eq!(rendered.expected, "duplicate attribute");
    let emitted = rendered.to_compile_error().to_string();
    assert!(emitted.starts_with("compile_error !"), "{emitted}");
    assert!(emitted.contains("duplicate attribute"), "{emitted}");
}
