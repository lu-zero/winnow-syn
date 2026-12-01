//! Native winnow-syn helpers for the from-scratch args derives.
//!
//! No syn-shaped AST, cursor or literal layer is defined here: everything is
//! read from `winnow_syn::{attrs, derive, ty, expr}` and emitted through
//! `winnow_syn::emit`.

use proc_macro2::{Literal, Span, TokenStream as TokenStream2, TokenTree};
use quote::{quote, quote_spanned};
use winnow_syn::attrs::{unquote, unquote_char, Attribute, MetaItem, MetaKind};
use winnow_syn::derive::{DeriveInput, Field, Variant};
use winnow_syn::emit::apply_variant_style;
use winnow_syn::ty::Type;
use winnow_syn::{SharedStr, TokenStream};

pub type Result<T> = std::result::Result<T, Error>;

#[derive(Debug, Clone)]
pub struct Error {
    pub span: Span,
    pub end: Option<Span>,
    pub message: SharedStr,
}

impl Error {
    pub fn new(span: Span, message: impl Into<SharedStr>) -> Self {
        Self {
            span,
            end: None,
            message: message.into(),
        }
    }

    pub fn new_ranged(start: Span, end: Span, message: impl Into<SharedStr>) -> Self {
        Self {
            span: start,
            end: Some(end),
            message: message.into(),
        }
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

/// `#[arg(...)]` and `#[winnow_args(...)]`, qualified or bare.
pub fn ours(attr: &Attribute) -> bool {
    attr.path == "arg" || attr.path == "winnow_args" || attr.path.ends_with("::winnow_args")
}

pub fn ours_attrs<'a>(attrs: &'a [Attribute]) -> impl Iterator<Item = &'a Attribute> {
    attrs.iter().filter(|a| ours(a))
}

pub fn item_name(item: &MetaItem) -> String {
    item.name.to_string()
}

pub fn has_value(item: &MetaItem) -> bool {
    !matches!(item.kind, MetaKind::Flag)
}

/// The tokens after `key =`, or the group of `key(...)`.
pub fn value_tokens(item: &MetaItem) -> TokenStream {
    match &item.kind {
        MetaKind::Flag => TokenStream::new(),
        MetaKind::Value(value) => value.clone(),
        MetaKind::List(group) => quote!(#group),
    }
}

/// The first token's span, for diagnostics that point at a value literal.
pub fn value_span(item: &MetaItem) -> Span {
    value_tokens(item)
        .into_iter()
        .next()
        .map(|tt| tt.span())
        .unwrap_or(item.name.span())
}

/// The last token's span, for ranged diagnostics over a whole meta item.
pub fn item_end_span(item: &MetaItem) -> Span {
    value_tokens(item)
        .into_iter()
        .last()
        .map(|tt| tt.span())
        .unwrap_or(item.name.span())
}

pub fn str_value(item: &MetaItem) -> Option<String> {
    item.unquoted().map(|s| s.to_string())
}

pub fn char_value(item: &MetaItem) -> Option<char> {
    item.as_char()
}

pub fn int_value(item: &MetaItem) -> Option<String> {
    let tokens = value_tokens(item);
    let mut iter = tokens.into_iter();
    match iter.next()? {
        TokenTree::Literal(lit) => {
            let raw = lit.to_string();
            Some(
                raw.chars()
                    .filter(|c| c.is_ascii_alphanumeric() || *c == '_')
                    .collect(),
            )
        }
        _ => None,
    }
}

pub fn bool_value(item: &MetaItem) -> Option<bool> {
    let tokens = value_tokens(item);
    let mut iter = tokens.into_iter();
    match iter.next()? {
        TokenTree::Ident(i) if i == "true" => Some(true),
        TokenTree::Ident(i) if i == "false" => Some(false),
        _ => None,
    }
}

/// String literals from `alias("a", "b")`, or a lone `alias = "a"`.
pub fn str_list(item: &MetaItem) -> Vec<String> {
    if let Some(list) = item.value_str_list() {
        return list.into_iter().map(|s| s.to_string()).collect();
    }
    str_value(item).into_iter().collect()
}

pub fn flag(attrs: &[Attribute], name: &str) -> bool {
    ours_attrs(attrs)
        .flat_map(|a| a.meta.iter())
        .any(|item| item_name(item) == name)
}

pub fn item<'a>(attrs: &'a [Attribute], name: &str) -> Option<&'a MetaItem> {
    ours_attrs(attrs)
        .flat_map(|a| a.meta.iter())
        .find(|item| item_name(item) == name)
}

pub fn items<'a>(attrs: &'a [Attribute], name: &str) -> Vec<&'a MetaItem> {
    ours_attrs(attrs)
        .flat_map(|a| a.meta.iter())
        .filter(|item| item_name(item) == name)
        .collect()
}

/// First paragraph of the doc comments on an item.
pub fn about(attrs: &[Attribute]) -> String {
    let mut out = String::new();
    for attr in attrs.iter().filter(|a| a.is_doc()) {
        if let Some(text) = attr.doc_text() {
            let text = text.trim();
            if out.is_empty() && text.is_empty() {
                continue;
            }
            if !out.is_empty() {
                out.push('\n');
            }
            out.push_str(text);
        }
    }
    out.split("\n\n").next().unwrap_or("").to_string()
}

pub fn text(prose: &str) -> TokenStream2 {
    if prose.is_empty() {
        quote!("")
    } else {
        quote!(::winnow_args::__text!(#prose))
    }
}

pub fn byte_patterns<'a>(names: impl IntoIterator<Item = &'a str>) -> TokenStream2 {
    let literals: Vec<_> = names
        .into_iter()
        .map(|n| Literal::byte_string(n.as_bytes()))
        .collect();
    quote!(#(#literals)|*)
}

pub fn char_literal(c: char) -> Literal {
    Literal::character(c)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Case {
    Kebab,
    Lower,
    Upper,
    Snake,
    Verbatim,
}

impl Case {
    pub fn apply(self, name: &str) -> String {
        let ident = name.strip_prefix("r#").unwrap_or(name);
        match self {
            Case::Kebab => apply_variant_style(Some("kebab-case"), ident),
            Case::Lower => ident.to_ascii_lowercase(),
            Case::Upper => ident.to_ascii_uppercase(),
            Case::Snake => apply_variant_style(Some("snake_case"), ident),
            Case::Verbatim => ident.to_string(),
        }
    }
}

pub fn parse_case(item: &MetaItem) -> Result<Case> {
    match str_value(item).as_deref() {
        Some("kebab-case") => Ok(Case::Kebab),
        Some("lowercase") => Ok(Case::Lower),
        Some("UPPERCASE") => Ok(Case::Upper),
        Some("snake_case") => Ok(Case::Snake),
        Some("verbatim") => Ok(Case::Verbatim),
        Some(_) => Err(Error::new(
            value_span(item),
            "expected \"kebab-case\", \"lowercase\", \"UPPERCASE\", \"snake_case\" or \"verbatim\"",
        )),
        None => Err(Error::new(value_span(item), "expected a string")),
    }
}

/// Spellings read from `name`, `alias`, `visible_alias` and `alias_hidden`.
pub struct Names {
    pub all: Vec<String>,
    pub hidden: Vec<String>,
    pub hide: bool,
    pub span: Span,
}

pub fn spellings(attrs: &[Attribute], default: String) -> Names {
    let span = ours_attrs(attrs)
        .next()
        .map(|a| a.span)
        .unwrap_or_else(|| Span::call_site());
    let mut primary = None;
    let mut aliases = Vec::new();
    let mut hidden = Vec::new();
    for attr in ours_attrs(attrs) {
        for meta in &attr.meta {
            match item_name(meta).as_str() {
                "name" => {
                    if let Some(s) = str_value(meta) {
                        primary = Some(s);
                    }
                }
                "alias" | "visible_alias" => aliases.extend(str_list(meta)),
                "alias_hidden" => hidden.extend(str_list(meta)),
                _ => {}
            }
        }
    }
    let mut all = vec![primary.unwrap_or(default)];
    all.extend(aliases);
    Names {
        all,
        hidden,
        hide: flag(attrs, "hide"),
        span,
    }
}

/// The `SPEC` identity when `WINNOW_ARGS_SPEC` is not in play: just the type.
pub fn filed(input: &DeriveInput) -> String {
    match item(&input.attrs, "spec").and_then(str_value) {
        Some(name) => name,
        None => input.ident.to_string(),
    }
}

pub fn split_for_impl(
    g: &winnow_syn::generics::Generics,
) -> (TokenStream2, TokenStream2, TokenStream2) {
    winnow_syn::emit::generics_for_impl(g)
}

// ---- native type inspection ------------------------------------------------

pub fn last_ident(ty: &Type) -> Option<String> {
    match ty {
        Type::Path(path) => path.segments.last().map(|s| s.ident.to_string()),
        _ => None,
    }
}

pub fn generic_args(ty: &Type) -> &[Type] {
    match ty {
        Type::Path(path) => path
            .segments
            .last()
            .map(|s| s.args.as_slice())
            .unwrap_or(&[]),
        _ => &[],
    }
}

pub fn inner_of<'a>(ty: &'a Type, name: &str) -> Option<&'a Type> {
    (last_ident(ty).as_deref() == Some(name))
        .then(|| generic_args(ty).first())
        .flatten()
}

pub fn is_type(ty: &Type, name: &str) -> bool {
    last_ident(ty).as_deref() == Some(name)
}

pub fn is_option(ty: &Type) -> bool {
    is_type(ty, "Option")
}

pub fn is_vec(ty: &Type) -> bool {
    is_type(ty, "Vec")
}

pub fn is_bool(ty: &Type) -> bool {
    is_type(ty, "bool")
}

pub fn type_name(ty: &Type) -> String {
    winnow_syn::emit::type_tokens(ty)
        .to_string()
        .replace(' ', "")
}

pub fn field_name(field: &Field) -> String {
    field
        .ident
        .as_ref()
        .map(ToString::to_string)
        .unwrap_or_default()
}

pub fn variant_span(variant: &Variant) -> Span {
    variant.full_span()
}

pub fn field_span(field: &Field) -> Span {
    field.full_span()
}
