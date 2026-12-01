//! Shared helpers for the winnow-syn port of winnow-args-derive.

use proc_macro2::{Literal, Span, TokenStream as TokenStream2, TokenTree};
use quote::{quote, quote_spanned};
use winnow_syn::attrs::{Attribute, MetaItem, MetaKind};
use winnow_syn::derive::DeriveInput;
use winnow_syn::generics::{GenericParam, Generics};
use winnow_syn::{SharedStr, TokenStream};

pub type Result<T> = std::result::Result<T, Error>;

#[derive(Debug, Clone)]
pub struct Error {
    pub span: Span,
    pub message: SharedStr,
    /// When set, `compile_error!` is emitted with this end span so rustc
    /// underlines a whole `key = value` item (syn's error rendering).
    pub end: Option<Span>,
}

impl Error {
    pub fn new(span: Span, message: impl Into<SharedStr>) -> Self {
        Self { span, message: message.into(), end: None }
    }

    pub fn new_ranged(start: Span, end: Span, message: impl Into<SharedStr>) -> Self {
        Self { span: start, message: message.into(), end: Some(end) }
    }
}

pub fn fail<T>(span: Span, message: impl Into<SharedStr>) -> Result<T> {
    Err(Error::new(span, message))
}

pub fn compile_error(err: Error) -> TokenStream2 {
    match err.end {
        Some(end) => winnow_syn::error::compile_error_ranged(err.span, end, err.message, None),
        None => {
            let message = err.message;
            quote_spanned! {err.span=> compile_error! { #message } }
        }
    }
}

pub fn finish(result: Result<TokenStream2>) -> TokenStream2 {
    result.unwrap_or_else(compile_error)
}

pub fn ours(attr: &Attribute) -> bool {
    attr.path == "arg" || attr.path == "winnow_args" || attr.path.ends_with("::winnow_args")
}

pub fn items(attr: &Attribute) -> &[MetaItem] {
    &attr.meta
}

pub fn ours_attrs(input: &DeriveInput) -> impl Iterator<Item = &Attribute> {
    input.attrs.iter().filter(|a| ours(a))
}

pub fn item_name(item: &MetaItem) -> String {
    item.path.to_string()
}

pub fn literal_string(tokens: &TokenStream) -> Option<(String, Span)> {
    let mut iter = tokens.clone().into_iter();
    match iter.next()? {
        TokenTree::Literal(lit) => {
            let s = lit.to_string();
            let span = lit.span();
            if let Some(v) = s.strip_prefix('"').and_then(|v| v.strip_suffix('"')) {
                Some((v.to_string(), span))
            } else if let Some(v) = s.strip_prefix("r\"").and_then(|v| v.strip_suffix('"')) {
                Some((v.to_string(), span))
            } else {
                None
            }
        }
        _ => None,
    }
}

pub fn text(prose: &str) -> TokenStream2 {
    if prose.is_empty() {
        quote!("")
    } else {
        quote!(::winnow_args::__text!(#prose))
    }
}

/// First paragraph of the doc comments on an item.
pub fn about(attrs: &[Attribute]) -> String {
    let mut out = String::new();
    for attr in attrs.iter().filter(|a| a.path == "doc") {
        for item in &attr.meta {
            if let Some((value, _)) = item.value().and_then(literal_string) {
                if out.is_empty() && value.trim().is_empty() {
                    continue;
                }
                if !out.is_empty() {
                    out.push('\n');
                }
                out.push_str(value.trim());
            }
        }
    }
    out.split("\n\n").next().unwrap_or("").to_string()
}

pub fn byte_patterns<'a>(names: impl IntoIterator<Item = &'a str>) -> TokenStream2 {
    let literals: Vec<_> = names
        .into_iter()
        .map(|n| Literal::byte_string(n.as_bytes()))
        .collect();
    quote!(#(#literals)|*)
}

pub fn char_literal(c: char) -> TokenStream2 {
    let lit = Literal::character(c);
    quote!(#lit)
}

pub fn split_for_impl(g: &Generics) -> (TokenStream2, TokenStream2, TokenStream2) {
    winnow_syn::emit::generics_for_impl(g)
}

/// The tokens after `key =`, or the group of `key(...)`.
pub fn argument(item: &MetaItem) -> TokenStream {
    match &item.kind {
        MetaKind::Flag => TokenStream::new(),
        MetaKind::Value(value) => value.clone(),
        MetaKind::List(group) => quote!(#group),
    }
}

/// Every value a field or variant can be named by, from `name`/`alias` and
/// `alias("...", ...)` / `alias_hidden(...)`.
pub fn spellings(attrs: &[Attribute], default: String) -> (Vec<String>, Vec<String>) {
    let mut names = Vec::new();
    let mut hidden = Vec::new();
    let mut explicit = None;
    for attr in attrs.iter().filter(|a| ours(a)) {
        for item in &attr.meta {
            match item_name(item).as_str() {
                "name" => {
                    if let Some((s, _)) = item.value().and_then(literal_string) {
                        explicit = Some(s);
                    }
                }
                "alias" | "alias_hidden" => {
                    let target = if item_name(item) == "alias_hidden" { &mut hidden } else { &mut names };
                    if let Some((s, _)) = item.value().and_then(literal_string) {
                        target.push(s);
                    } else {
                        for tt in argument(item) {
                            if let TokenTree::Group(g) = tt {
                                let mut iter = g.stream().into_iter();
                                while let Some(TokenTree::Literal(lit)) = iter.next() {
                                    let s = lit.to_string();
                                    if let Some(v) = s.strip_prefix('"').and_then(|v| v.strip_suffix('"')) {
                                        target.push(v.to_string());
                                    }
                                }
                            } else if let TokenTree::Literal(lit) = tt {
                                let s = lit.to_string();
                                if let Some(v) = s.strip_prefix('"').and_then(|v| v.strip_suffix('"')) {
                                    target.push(v.to_string());
                                }
                            }
                        }
                    }
                }
                _ => {}
            }
        }
    }
    let mut all = vec![explicit.unwrap_or(default)];
    all.extend(names);
    (all, hidden)
}

pub fn flag(attrs: &[Attribute], name: &str) -> bool {
    attrs.iter().filter(|a| ours(a)).flat_map(|a| a.meta.iter()).any(|item| item_name(item) == name)
}
