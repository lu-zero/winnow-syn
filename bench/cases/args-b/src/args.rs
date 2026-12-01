//! `Args` derive, written against winnow-syn's native AST only.
//!
//! Attribute entries are read as `attrs::MetaItem`s; values are decoded with
//! small helpers local to this module and complex ones are kept as raw token
//! streams.  No syn-shaped AST or parse-stream emulation is used here.

#![allow(dead_code, unused_imports, unused_variables, unreachable_code)]

use proc_macro2::{Delimiter, Ident, Literal, Span, TokenStream as TokenStream2, TokenTree};
use quote::{format_ident, quote, quote_spanned};
use std::collections::HashSet;
use winnow_syn::attrs::{unquote, Attribute, MetaItem};
use winnow_syn::derive::{Data, DeriveInput, Field as SynField, Fields};
use winnow_syn::emit::{self, type_tokens};
use winnow_syn::generics::Generics;
use winnow_syn::ty::Type;
use winnow_syn::TokenStream;

use crate::common::{self, Error, Result};

thread_local! {
    /// Doc comments the derive cannot read, warned about with a deprecated item.
    static DOC_LEFT_OUT: std::cell::RefCell<Vec<Span>> = const { std::cell::RefCell::new(Vec::new()) };
    /// Environment variables read by `env!` inside an option.
    static ENV_READ: std::cell::RefCell<Vec<String>> = const { std::cell::RefCell::new(Vec::new()) };
}

const TEXT_EXPECTED: &str = "expected a string literal or `env!(\"VAR\")`";
const DEFAULT_AND_EXTERNAL: &str =
    "`default_subcommand` takes every word an `external` variant would take";

// ---- native attribute helpers ---------------------------------------------

fn is(item: &MetaItem, name: &str) -> bool {
    common::item_name(item) == name
}

fn tokens(item: &MetaItem) -> TokenStream {
    common::value_tokens(item)
}

/// Whether this item has a top-level parenthesised value (`key(...)`).
fn parenthesized(tokens: &TokenStream) -> bool {
    matches!(
        tokens.clone().into_iter().next(),
        Some(TokenTree::Group(g)) if g.delimiter() == Delimiter::Parenthesis
    )
}

fn group_contents(tokens: &TokenStream) -> Option<TokenStream> {
    let mut iter = tokens.clone().into_iter();
    let group = match iter.next()? {
        TokenTree::Group(g) if g.delimiter() == Delimiter::Parenthesis => g,
        _ => return None,
    };
    iter.next().is_none().then(|| group.stream())
}

/// Tokens after `key =` (the parenthesised group is handled separately).
fn eq_value(item: &MetaItem) -> Option<TokenStream> {
    let value = tokens(item);
    (item.value.is_some() && !parenthesized(&value)).then_some(value)
}

fn first_span(tokens: &TokenStream, fallback: Span) -> Span {
    tokens
        .clone()
        .into_iter()
        .next()
        .map(|tt| tt.span())
        .unwrap_or(fallback)
}

fn end_span(tokens: &TokenStream, fallback: Span) -> Span {
    tokens
        .clone()
        .into_iter()
        .last()
        .map(|tt| tt.span())
        .unwrap_or(fallback)
}

fn ranged(item: &MetaItem, message: impl Into<winnow_syn::SharedStr>) -> Error {
    Error::new_ranged(item.name.span(), common::item_end_span(item), message)
}

fn err(span: Span, message: impl Into<winnow_syn::SharedStr>) -> Error {
    Error::new(span, message)
}

fn lit_str(text: &str) -> TokenStream2 {
    let literal = Literal::string(text);
    quote!(#literal)
}

fn lit_bytes(text: &str) -> TokenStream2 {
    let literal = Literal::byte_string(text.as_bytes());
    quote!(#literal)
}

fn lit_char(c: char) -> TokenStream2 {
    let literal = common::char_literal(c);
    quote!(#literal)
}

fn byte_patterns(names: &[String]) -> TokenStream2 {
    common::byte_patterns(names.iter().map(String::as_str))
}

fn matches_name(names: &[String]) -> TokenStream2 {
    if names.is_empty() {
        quote!(false)
    } else {
        let names = byte_patterns(names);
        quote!(matches!(__name, #names))
    }
}

/// `env!("VAR")`, read at derive time.  A derive cannot ask rustc to expand it,
/// so the value is baked into a literal and the variable is named in a
/// generated `env!` to keep Cargo's rebuild tracking.
fn env_text(stream: &TokenStream, fallback: Span) -> Result<String> {
    let all: Vec<TokenTree> = stream.clone().into_iter().collect();
    let macro_span = first_span(stream, fallback);
    match &all[..] {
        [TokenTree::Ident(name), TokenTree::Punct(bang), TokenTree::Group(args)]
            if name == "env"
                && bang.as_char() == '!'
                && args.delimiter() == Delimiter::Parenthesis =>
        {
            let parts =
                winnow_syn::split_commas(&args.stream().clone().into_iter().collect::<Vec<_>>());
            let string_of = |part: &[TokenTree]| -> Option<(String, Span)> {
                match part {
                    [TokenTree::Literal(lit)] => {
                        let mut one = TokenStream::new();
                        one.extend(std::iter::once(TokenTree::Literal(lit.clone())));
                        Some((unquote(&one)?.to_string(), lit.span()))
                    }
                    _ => None,
                }
            };
            let (Some(var), message) = (parts.first().and_then(|p| string_of(p)), parts.get(1))
            else {
                return Err(err(macro_span, TEXT_EXPECTED));
            };
            if parts.len() > 2 {
                return Err(err(
                    macro_span,
                    "`env!` takes a variable name and a message",
                ));
            }
            let text = std::env::var(&var.0).map_err(|error| {
                let said = match (error, message.and_then(|p| string_of(p))) {
                    (std::env::VarError::NotPresent, Some(message)) => message.0,
                    (std::env::VarError::NotPresent, None) => {
                        format!(
                            "environment variable `{}` not defined at compile time",
                            var.0
                        )
                    }
                    (std::env::VarError::NotUnicode(_), _) => {
                        format!("environment variable `{}` not valid unicode", var.0)
                    }
                };
                err(var.1, said)
            })?;
            ENV_READ.with_borrow_mut(|read| read.push(var.0.clone()));
            Ok(text)
        }
        _ => Err(err(macro_span, TEXT_EXPECTED)),
    }
}

/// Text only the running program shows: a literal or `env!("VAR")`, whose
/// text the pages can say too, or any other expression they cannot read.
fn const_text(stream: &TokenStream, fallback: Span) -> Result<(TokenStream2, Option<String>)> {
    let all: Vec<TokenTree> = stream.clone().into_iter().collect();
    if let [TokenTree::Literal(lit)] = &all[..] {
        let mut one = TokenStream::new();
        one.extend(std::iter::once(TokenTree::Literal(lit.clone())));
        if let Some(text) = unquote(&one) {
            return Ok((quote!(#lit), Some(text.to_string())));
        }
    }
    if matches!(&all[..], [TokenTree::Ident(name), TokenTree::Punct(bang), ..] if name == "env" && bang.as_char() == '!')
    {
        let text = env_text(stream, fallback)?;
        return Ok((lit_str(&text), Some(text)));
    }
    Ok((stream.clone(), None))
}

/// Help prose: text the pages say too, or a constant only help reads.
#[derive(Clone, Default)]
struct Said {
    text: String,
    constant: Option<TokenStream2>,
}

impl Said {
    fn read(stream: &TokenStream, fallback: Span) -> Result<Self> {
        Ok(match const_text(stream, fallback)? {
            (_, Some(text)) => Said {
                text,
                constant: None,
            },
            (constant, None) => Said {
                text: String::new(),
                constant: Some(constant),
            },
        })
    }

    fn page(&self, fallback: &str) -> String {
        match self.constant {
            Some(_) => fallback.to_owned(),
            None => self.text.clone(),
        }
    }

    fn help(&self) -> TokenStream2 {
        match &self.constant {
            Some(constant) => quote!(::winnow_args::__text!(@expr #constant)),
            None => text(&self.text),
        }
    }
}

fn text(prose: &str) -> TokenStream2 {
    if prose.is_empty() {
        quote!("")
    } else {
        quote!(::winnow_args::__text!(#prose))
    }
}

/// A `#[doc = …]`'s text: a literal or `env!("VAR")`.
fn doc_text(stream: &TokenStream, fallback: Span) -> Result<Option<String>> {
    let all: Vec<TokenTree> = stream.clone().into_iter().collect();
    if let [TokenTree::Literal(lit)] = &all[..] {
        let mut one = TokenStream::new();
        one.extend(std::iter::once(TokenTree::Literal(lit.clone())));
        return Ok(unquote(&one).map(|s| s.to_string()));
    }
    if matches!(&all[..], [TokenTree::Ident(name), TokenTree::Punct(bang), ..] if name == "env" && bang.as_char() == '!')
    {
        return env_text(stream, fallback).map(Some);
    }
    DOC_LEFT_OUT.with_borrow_mut(|spans| spans.push(first_span(stream, fallback)));
    Ok(None)
}

/// Short and long doc comments of an item.
fn docs(attrs: &[Attribute]) -> Result<(String, String)> {
    let verbatim = common::flag(attrs, "verbatim_doc_comment");
    let mut lines = Vec::new();
    for attr in attrs.iter().filter(|a| a.is_doc()) {
        let item = &attr.meta[0];
        lines.extend(doc_text(&tokens(item), item.name.span())?);
    }
    let lines = lines.into_iter().map(|line| {
        line.strip_prefix(' ')
            .unwrap_or(&line)
            .trim_end()
            .to_owned()
    });
    let mut long = String::new();
    let mut joins = false;
    for line in lines {
        let kept = verbatim || line.starts_with([' ', '\t']);
        if joins && !kept && !line.is_empty() {
            long.push(' ');
        } else if !long.is_empty() {
            long.push('\n');
        }
        long.push_str(&line);
        joins = !kept && !line.is_empty();
    }
    let long = long.trim().to_owned();
    let short = long
        .split("\n\n")
        .next()
        .unwrap_or_default()
        .replace('\n', " ");
    Ok((short, long))
}

fn ours(attr: &Attribute) -> bool {
    common::ours(attr)
}

fn field_span(f: &SynField) -> Span {
    f.attrs
        .iter()
        .find(|a| ours(a))
        .map(|a| a.span)
        .unwrap_or(f.span)
}

fn worded(error: TokenStream2, message: Option<&str>) -> TokenStream2 {
    match message {
        Some(message) => {
            let message = lit_str(message);
            quote!(__wa::worded(#error, #message))
        }
        None => error,
    }
}

fn opt_str(s: Option<&str>) -> TokenStream2 {
    match s {
        Some(s) => {
            let s = lit_str(s);
            quote!(::core::option::Option::Some(#s))
        }
        None => quote!(::core::option::Option::None),
    }
}

fn opt_char(c: Option<char>) -> TokenStream2 {
    match c {
        Some(c) => {
            let c = lit_char(c);
            quote!(::core::option::Option::Some(#c))
        }
        None => quote!(::core::option::Option::None),
    }
}

/// `alias = "x"` or `alias("x", "y")`, with `env!` allowed in each name.
fn aliases(item: &MetaItem) -> Result<Vec<String>> {
    let value = tokens(item);
    if let Some(inner) = group_contents(&value) {
        let parts = winnow_syn::split_commas(&inner.clone().into_iter().collect::<Vec<_>>());
        parts
            .iter()
            .filter(|part| !part.is_empty())
            .map(|part| {
                let stream: TokenStream = part.clone().into_iter().collect();
                text_lit(&stream, item.name.span()).map(|(text, _)| text)
            })
            .collect()
    } else {
        Ok(vec![text_lit(&value, item.name.span())?.0])
    }
}

fn char_of(part: &[TokenTree]) -> Option<char> {
    let mut stream = TokenStream::new();
    stream.extend(part.iter().cloned());
    winnow_syn::attrs::unquote_char(&stream)
}

/// Split arguments of a meta group the way a Rust call does: commas inside a
/// leading closure's parameter list stay with the closure.
fn split_args(tokens: &TokenStream) -> Vec<Vec<TokenTree>> {
    let all: Vec<TokenTree> = tokens.clone().into_iter().collect();
    let mut parts = Vec::new();
    let mut input: winnow_syn::Input<'_> = &all;
    while !input.is_empty() {
        let part = winnow_syn::attrs::raw_until_comma_closure(&mut input);
        if !part.is_empty() {
            parts.push(part.into_iter().collect());
        }
        if input
            .first()
            .is_some_and(|tt| matches!(tt, TokenTree::Punct(p) if p.as_char() == ','))
        {
            input = &input[1..];
        } else {
            break;
        }
    }
    parts
}

fn text_lit(stream: &TokenStream, fallback: Span) -> Result<(String, Span)> {
    let all: Vec<TokenTree> = stream.clone().into_iter().collect();
    if let [TokenTree::Literal(lit)] = &all[..] {
        let mut one = TokenStream::new();
        one.extend(std::iter::once(TokenTree::Literal(lit.clone())));
        if let Some(text) = unquote(&one) {
            return Ok((text.to_string(), lit.span()));
        }
    }
    if matches!(&all[..], [TokenTree::Ident(name), TokenTree::Punct(bang), ..] if name == "env" && bang.as_char() == '!')
    {
        let span = first_span(stream, fallback);
        return Ok((env_text(stream, fallback)?, span));
    }
    Err(err(first_span(stream, fallback), TEXT_EXPECTED))
}

/// `short_alias = 'x'` or `short_alias('x', 'y')`.
fn letters(item: &MetaItem) -> Result<Vec<char>> {
    let value = tokens(item);
    if let Some(inner) = group_contents(&value) {
        let parts = winnow_syn::split_commas(&inner.clone().into_iter().collect::<Vec<_>>());
        let result: Vec<char> = parts
            .iter()
            .filter(|part| !part.is_empty())
            .map(|part| {
                char_of(part).ok_or_else(|| {
                    err(
                        first_span(&part.clone().into_iter().collect(), item.name.span()),
                        "expected a character literal",
                    )
                })
            })
            .collect::<Result<_>>()?;
        if result.is_empty() {
            let at = match value.clone().into_iter().next() {
                Some(TokenTree::Group(g)) => g.span_close(),
                _ => item.name.span(),
            };
            return Err(err(at, "`short_alias()` names no letter"));
        }
        Ok(result)
    } else {
        Ok(vec![common::char_value(item).ok_or_else(|| {
            err(
                first_span(&value, item.name.span()),
                "expected a character literal",
            )
        })?])
    }
}

/// `key("a", "b", message = "…")` or `key = "a"`.
fn related(item: &MetaItem) -> Result<Vec<(String, Option<String>)>> {
    let value = tokens(item);
    if let Some(inner) = group_contents(&value) {
        let parts = winnow_syn::split_commas(&inner.clone().into_iter().collect::<Vec<_>>());
        let mut names = Vec::new();
        let mut message = None;
        for part in parts.iter().filter(|part| !part.is_empty()) {
            let is_key = matches!(&part[..], [TokenTree::Ident(_), TokenTree::Punct(p), ..] if p.as_char() == '=');
            if is_key {
                let key = match &part[0] {
                    TokenTree::Ident(key) => key.clone(),
                    _ => unreachable!(),
                };
                if key != "message" {
                    return Err(err(key.span(), "expected a selector or `message`"));
                }
                let rest: TokenStream = part[2..].iter().cloned().collect();
                message = Some(text_lit(&rest, item.name.span())?.0);
            } else {
                let stream: TokenStream = part.clone().into_iter().collect();
                names.push(text_lit(&stream, item.name.span())?.0);
            }
        }
        Ok(names
            .into_iter()
            .map(|name| (name, message.clone()))
            .collect())
    } else {
        Ok(vec![(text_lit(&value, item.name.span())?.0, None)])
    }
}

/// `key("text", name = "…", …)`: the text and what each named option is given.
fn titled<const N: usize>(item: &MetaItem, names: [&str; N]) -> Result<(String, [String; N])> {
    let value = tokens(item);
    let inner = group_contents(&value)
        .ok_or_else(|| err(item.name.span(), "expected a parenthesised value"))?;
    let parts = winnow_syn::split_commas(&inner.clone().into_iter().collect::<Vec<_>>());
    let mut iter = parts.iter().filter(|part| !part.is_empty());
    let first: TokenStream = iter
        .next()
        .map(|p| p.clone().into_iter().collect())
        .unwrap_or_default();
    let text = text_lit(&first, item.name.span())?.0;
    let mut given = [const { String::new() }; N];
    for part in iter {
        let key = match &part[..] {
            [TokenTree::Ident(key), TokenTree::Punct(p), ..] if p.as_char() == '=' => key.clone(),
            _ => {
                return Err(err(
                    first_span(&part.clone().into_iter().collect(), item.name.span()),
                    format!(
                        "expected {}",
                        names
                            .iter()
                            .map(|n| format!("`{n}`"))
                            .collect::<Vec<_>>()
                            .join(" or ")
                    ),
                ))
            }
        };
        let Some(at) = names.iter().position(|name| key == name) else {
            return Err(err(
                key.span(),
                format!(
                    "expected {}",
                    names
                        .iter()
                        .map(|n| format!("`{n}`"))
                        .collect::<Vec<_>>()
                        .join(" or ")
                ),
            ));
        };
        let rest: TokenStream = part[2..].iter().cloned().collect();
        given[at] = text_lit(&rest, item.name.span())?.0;
    }
    Ok((text, given))
}

fn effect_name(item: &MetaItem) -> Result<String> {
    let (name, span) = text_lit(&tokens(item), item.name.span())?;
    match name.as_str() {
        "read" | "write" | "destructive" => Ok(name),
        _ => Err(err(span, "expected \"read\", \"write\" or \"destructive\"")),
    }
}

/// Which label an admonition has.
#[derive(Clone, Copy)]
enum Admonition {
    Note,
    Warning,
}

impl Admonition {
    fn tokens(self) -> TokenStream2 {
        match self {
            Admonition::Note => quote!(::winnow_args::help::AdmonitionKind::Note),
            Admonition::Warning => quote!(::winnow_args::help::AdmonitionKind::Warning),
        }
    }
}

fn choice_help_fn(
    written: &[String],
    declared: Option<&[String]>,
    ty: Option<&Type>,
) -> TokenStream2 {
    let arms = written
        .iter()
        .enumerate()
        .filter(|(_, help)| !help.is_empty())
        .map(|(index, help)| {
            let help = text(help);
            quote!(#index => #help,)
        });
    let default = quote!(match __index { #(#arms)* _ => "" });
    let said = written.iter().any(|help| !help.is_empty());
    let help_text = quote!(::winnow_args::__private::HELP_TEXT);
    let ask = match (ty, declared) {
        (Some(ty), Some(declared)) => {
            let ty = type_tokens(ty);
            let declared = declared.iter().map(|s| lit_str(s));
            quote! {
                let __declared: &[&str] = &[#(#declared),*];
                let __choices = <#ty as ::winnow_args::FromArg>::CHOICES;
                match __choices.iter().position(|c| __declared.get(__index) == Some(c)) {
                    ::core::option::Option::Some(__at) => {
                        <#ty as ::winnow_args::FromArg>::choice_help(__at, #default)
                    }
                    ::core::option::Option::None => #default,
                }
            }
        }
        (Some(ty), None) => {
            let ty = type_tokens(ty);
            quote!(<#ty as ::winnow_args::FromArg>::choice_help(__index, #default))
        }
        (None, _) => default,
    };
    let describes = match ty {
        Some(ty) => {
            let ty = type_tokens(ty);
            quote!(<#ty as ::winnow_args::FromArg>::DESCRIBES_CHOICES)
        }
        None => quote!(false),
    };
    quote! {
        if (#said && #help_text) || #describes {
            ::core::option::Option::Some(|__index: usize| { #ask })
        } else {
            ::core::option::Option::None
        }
    }
}

// ---- type inspection -------------------------------------------------------

#[derive(Clone)]
struct Segment {
    ident: Ident,
    args: Vec<Type>,
}

fn last_segment(ty: &Type) -> Option<Segment> {
    match ty {
        Type::Path(path) => path.segments.last().map(|s| Segment {
            ident: s.ident.clone(),
            args: s.args.clone(),
        }),
        _ => None,
    }
}

fn inner(segment: &Segment) -> Option<Type> {
    segment.args.first().cloned()
}

fn is_bool(ty: &Type) -> bool {
    last_segment(ty).is_some_and(|s| s.ident == "bool" && s.args.is_empty())
}

fn is_bytes(ty: &Type) -> bool {
    last_segment(ty).is_some_and(|s| s.ident == "u8" && s.args.is_empty())
}

/// `T` of a `(bool, T)` tuple.
fn signed(ty: &Type) -> Option<Type> {
    let Type::Tuple(elems) = ty else {
        return None;
    };
    match &elems[..] {
        [sign, value] if is_bool(sign) => Some(value.clone()),
        _ => None,
    }
}

fn kind(ty: &Type) -> Kind {
    if is_bool(ty) {
        return Kind::Switch;
    }
    if let Some(last) = last_segment(ty) {
        if let Some(inner) = inner(&last) {
            if last.ident == "Option" {
                return Kind::Optional(inner);
            }
            if last.ident == "Vec" {
                return Kind::Many(inner);
            }
        }
    }
    Kind::Required(ty.clone())
}

enum Kind {
    Switch,
    Count(Type),
    Optional(Type),
    Required(Type),
    Many(Type),
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Shape {
    Plain,
    MaybeValue,
    OptionalVec,
    Grouped,
    Each,
    Signed,
}

enum Role {
    Flag {
        short: Option<char>,
        long: Option<String>,
        aliases: Vec<String>,
        global: bool,
    },
    Positional {
        name: String,
        double_dash: DoubleDash,
    },
    Subcommand,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum DoubleDash {
    Optional,
    Required,
    Automatic,
    Preserve,
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum OverrideSelf {
    #[default]
    Last,
    First,
    Error,
}

impl OverrideSelf {
    fn parse(item: &MetaItem) -> Result<Self> {
        let (name, span) = text_lit(&tokens(item), item.name.span())?;
        match name.as_str() {
            "last" => Ok(Self::Last),
            "first" => Ok(Self::First),
            "error" => Ok(Self::Error),
            _ => Err(err(span, "expected \"last\", \"first\" or \"error\"")),
        }
    }
}

/// `deprecated`, `deprecated = "…"`, `deprecated_warn_at` and
/// `deprecated_remove_at`.
#[derive(Clone, Default)]
struct DeprecationDoc {
    message: Said,
    warn_at: Option<String>,
    remove_at: Option<String>,
}

impl DeprecationDoc {
    fn option(item: &MetaItem, slot: &mut Option<DeprecationDoc>) -> Result<bool> {
        let key = if is(item, "deprecated") {
            "deprecated"
        } else if is(item, "deprecated_warn_at") {
            "deprecated_warn_at"
        } else if is(item, "deprecated_remove_at") {
            "deprecated_remove_at"
        } else {
            return Ok(false);
        };
        let doc = slot.get_or_insert_with(Self::default);
        match key {
            "deprecated" if eq_value(item).is_some() => {
                doc.message = Said::read(&tokens(item), item.name.span())?;
            }
            "deprecated" => {}
            "deprecated_warn_at" => {
                doc.warn_at = Some(text_lit(&tokens(item), item.name.span())?.0)
            }
            _ => doc.remove_at = Some(text_lit(&tokens(item), item.name.span())?.0),
        }
        Ok(true)
    }

    fn tokens(doc: Option<&Self>) -> TokenStream2 {
        let Some(doc) = doc else {
            return quote!(::core::option::Option::None);
        };
        let message = doc
            .message
            .constant
            .clone()
            .unwrap_or_else(|| lit_str(&doc.message.text));
        let (warn_at, remove_at) = (
            opt_str(doc.warn_at.as_deref()),
            opt_str(doc.remove_at.as_deref()),
        );
        quote!(::core::option::Option::Some({
            const __DEPRECATION: ::winnow_args::warn::Deprecation =
                ::winnow_args::warn::Deprecation::new(#message, #warn_at, #remove_at);
            &__DEPRECATION
        }))
    }

    fn record_argument(doc: Option<&Self>, name: &str) -> TokenStream2 {
        let Some(doc) = doc else {
            return quote!();
        };
        let deprecation = Self::tokens(Some(doc));
        let name = lit_str(name);
        quote! {
            if let ::core::option::Option::Some(__deprecation) = #deprecation {
                __wa::deprecated_argument(#name, __deprecation);
            }
        }
    }
}

/// The value object a field's attributes describe.
struct Field {
    ident: Ident,
    ty: Type,
    ty_tokens: TokenStream2,
    spec: Option<String>,
    kind: Kind,
    role: Role,
    delimiter: Option<u8>,
    choices: Option<Vec<String>>,
    choice_help: Vec<String>,
    hide_choices: bool,
    choices_open: bool,
    help_expr: Option<TokenStream2>,
    long_help_expr: Option<TokenStream2>,
    deprecation: Option<DeprecationDoc>,
    env_fallback: Vec<String>,
    deprecated_env: Vec<String>,
    env: Option<String>,
    defaults: Vec<String>,
    conflicts: Vec<(String, Option<String>)>,
    overrides: Vec<String>,
    override_self: Option<OverrideSelf>,
    requires: Vec<(String, Option<String>)>,
    required: bool,
    required_unless: Vec<String>,
    required_unless_all: Vec<String>,
    required_ifs: Vec<(String, Option<String>)>,
    required_if_all: Vec<(String, Option<String>)>,
    requires_ifs: Vec<(String, String)>,
    exclusive: bool,
    group: Option<String>,
    default_missing: Option<String>,
    help: String,
    long_help: String,
    heading: Option<String>,
    surface: Option<String>,
    available_if: Vec<String>,
    hide: bool,
    value_name: Option<String>,
    hint: Option<String>,
    complete: Option<TokenStream2>,
    admonitions: Vec<(Admonition, Said)>,
    hide_default_value: bool,
    hide_env: bool,
    display_order: Option<usize>,
    from_str: bool,
    parse_with: Option<TokenStream2>,
    effect: Option<String>,
    negative_numbers: bool,
    hyphen_values: bool,
    require_equals: bool,
    keep_equals: bool,
    detached_only: bool,
    negate: Option<String>,
    two_dashes: bool,
    values: usize,
    values_max: Option<usize>,
    value_terminator: Option<String>,
    default_fn: Option<TokenStream2>,
    default_from: Option<(Vec<Ident>, TokenStream2)>,
    default_note: Option<Said>,
    default_ifs: Vec<(String, Option<String>, String)>,
    stop_flags: bool,
    plus: Option<char>,
    tristate: bool,
    shape: Shape,
    bool_value: bool,
    keywords: bool,
    short_aliases: Vec<char>,
    visible_aliases: Vec<String>,
    value_names: Vec<String>,
    prefix: bool,
}

fn value_type(field: &Field) -> Option<Type> {
    if !field.takes_value()
        || field.keywords
        || field.from_str
        || field.parse_with.is_some()
        || matches!(field.role, Role::Subcommand)
    {
        return None;
    }
    match &field.kind {
        Kind::Optional(ty) | Kind::Required(ty) | Kind::Many(ty) => Some(ty.clone()),
        Kind::Switch | Kind::Count(_) => None,
    }
}

fn choices_type(field: &Field) -> Option<Type> {
    value_type(field).filter(|_| field.choices.is_none())
}

impl Field {
    fn short(&self) -> Option<char> {
        match self.role {
            Role::Flag { short, .. } => short,
            _ => None,
        }
    }

    fn shorts(&self) -> Vec<char> {
        self.short()
            .into_iter()
            .chain(self.short_aliases.iter().copied())
            .collect()
    }

    fn short_pattern(&self) -> Option<TokenStream2> {
        let first = self.short()?;
        let letters = std::iter::once(first)
            .chain(self.short_aliases.iter().copied())
            .map(lit_char);
        Some(quote!(#(#letters)|*))
    }

    fn longs(&self) -> Vec<&str> {
        match &self.role {
            Role::Flag { long, aliases, .. } => {
                long.iter().chain(aliases).map(String::as_str).collect()
            }
            _ => Vec::new(),
        }
    }

    fn every_long(&self) -> Vec<&str> {
        let mut names = self.longs();
        names.extend(self.visible_aliases.iter().map(String::as_str));
        names
    }

    fn long_pattern(&self) -> Option<TokenStream2> {
        let longs = self.every_long();
        (!longs.is_empty())
            .then(|| byte_patterns(&longs.iter().map(|s| s.to_string()).collect::<Vec<_>>()))
    }

    fn is_positional(&self) -> bool {
        matches!(self.role, Role::Positional { .. })
    }

    fn is_global(&self) -> bool {
        matches!(self.role, Role::Flag { global: true, .. })
    }

    fn double_dash(&self) -> DoubleDash {
        match self.role {
            Role::Positional { double_dash, .. } => double_dash,
            _ => DoubleDash::Optional,
        }
    }

    fn takes_value(&self) -> bool {
        !self.tristate && !matches!(self.kind, Kind::Switch | Kind::Count(_))
    }

    fn multiple(&self) -> bool {
        matches!(self.kind, Kind::Many(_) | Kind::Count(_))
    }

    fn optional_value(&self) -> bool {
        self.default_missing.is_some()
            || self.bool_value
            || matches!(self.shape, Shape::MaybeValue | Shape::Each)
            || self.require_equals && matches!(self.kind, Kind::Optional(_))
    }

    fn display(&self) -> String {
        match &self.role {
            Role::Flag { long: Some(l), .. } => format!("--{l}"),
            Role::Flag { short: Some(c), .. } => format!("-{c}"),
            Role::Flag { .. } => match self.plus {
                Some(c) => format!("+{c}"),
                None => unreachable!("every flag has a name"),
            },
            Role::Positional { name, .. } => name.clone(),
            Role::Subcommand => "<COMMAND>".to_owned(),
        }
    }

    fn value_options(&self) -> TokenStream2 {
        let (negative_numbers, hyphen_values, require_equals, keep_equals, detached_only) = (
            self.negative_numbers,
            self.hyphen_values,
            self.require_equals,
            self.keep_equals,
            self.detached_only,
        );
        quote! {
            __wa::ValueOptions {
                negative_numbers: #negative_numbers,
                hyphen_values: #hyphen_values,
                require_equals: #require_equals,
                keep_equals: #keep_equals,
                detached_only: #detached_only,
            }
        }
    }

    fn read(&self) -> TokenStream2 {
        let plain = !self.negative_numbers
            && !self.hyphen_values
            && !self.require_equals
            && !self.keep_equals
            && !self.detached_only;
        let options = self.value_options();
        match &self.default_missing {
            None if plain => quote!(__arg.read_value(__input)?),
            None => quote!(__arg.read_value_with(__input, #options)?),
            Some(missing) => {
                let bytes = lit_bytes(missing);
                quote!(__arg.read_value_or_with(__input, #options, __wa::BStr::new(#bytes)))
            }
        }
    }

    fn check(
        &self,
        value: TokenStream2,
        error: impl FnOnce(TokenStream2) -> TokenStream2,
    ) -> TokenStream2 {
        let Some(choices) = self.choices.as_ref().filter(|_| !self.choices_open) else {
            return quote!();
        };
        let pattern = byte_patterns(choices);
        let listed = choices.iter().map(|c| lit_str(c));
        let cause = quote!(::winnow_args::ChoiceError { choices: &[#(#listed),*] });
        let error = error(cause);
        quote! {
            if !matches!(&**#value, #pattern) {
                return ::core::result::Result::Err(#error);
            }
        }
    }

    fn parsed(&self, ty: &Type) -> (TokenStream2, TokenStream2) {
        let ty = type_tokens(ty);
        if self.from_str {
            (quote!(::winnow_args::value::Parsed<#ty>), quote!(.0))
        } else {
            (quote!(#ty), quote!())
        }
    }

    fn parsed_with(
        &self,
        value: &TokenStream2,
        error: impl FnOnce(TokenStream2) -> TokenStream2,
    ) -> Option<TokenStream2> {
        let parse = self.parse_with.as_ref()?;
        let error = error(quote!(__cause));
        Some(quote!(__wa::parse_with(#value, #parse).map_err(|__cause| #error)?))
    }

    fn flag_value(&self, ty: &Type, value: TokenStream2) -> TokenStream2 {
        let error = |cause| quote!(__wa::Error::invalid_value(__arg.offset(), __arg.spelling(), #value, #cause));
        let check = self.check(value.clone(), error);
        if let Some(parsed) = self.parsed_with(&value, error) {
            return quote!({ #check #parsed });
        }
        if self.from_str {
            let ty = type_tokens(ty);
            return quote!({ #check __arg.convert::<::winnow_args::value::Parsed<#ty>>(#value)?.0 });
        }
        let ty = type_tokens(ty);
        quote!({ #check __arg.convert::<#ty>(#value)? })
    }

    fn source_value(&self, ty: &Type, value: TokenStream2, source: &str) -> TokenStream2 {
        let source = lit_str(source);
        let error =
            |cause| quote!(__wa::Error::invalid_value(__input.offset(), #source, #value, #cause));
        let check = self.check(value.clone(), error);
        if let Some(parsed) = self.parsed_with(&value, error) {
            return quote!({ #check #parsed });
        }
        let (ty, unwrap) = self.parsed(ty);
        quote!({
            #check
            <#ty as __wa::FromArg>::from_arg(#value).map_err(|cause| {
                __wa::Error::invalid_value(__input.offset(), #source, #value, cause)
            })? #unwrap
        })
    }

    fn has(&self) -> TokenStream2 {
        let slot = slot(&self.ident);
        if self.keywords {
            return quote!((!#slot.is_empty()));
        }
        match &self.kind {
            Kind::Switch if self.negate.is_some() => {
                quote!((#slot == ::core::option::Option::Some(true)))
            }
            Kind::Switch => quote!(#slot),
            Kind::Count(_) => quote!((#slot != 0)),
            Kind::Optional(_) | Kind::Required(_) => quote!(#slot.is_some()),
            Kind::Many(_) if self.shape == Shape::OptionalVec => quote!(#slot.is_some()),
            Kind::Many(_) => quote!((!#slot.is_empty())),
        }
    }

    fn has_ref(&self) -> TokenStream2 {
        let slot = slot(&self.ident);
        if self.keywords {
            return quote!((!#slot.is_empty()));
        }
        match &self.kind {
            Kind::Switch if self.negate.is_some() => {
                quote!((*#slot == ::core::option::Option::Some(true)))
            }
            Kind::Switch => quote!(*#slot),
            Kind::Count(_) => quote!((*#slot != 0)),
            Kind::Optional(_) | Kind::Required(_) => quote!(#slot.is_some()),
            Kind::Many(_) if self.shape == Shape::OptionalVec => quote!(#slot.is_some()),
            Kind::Many(_) => quote!((!#slot.is_empty())),
        }
    }

    fn assign(&self, value: TokenStream2, source: &str) -> TokenStream2 {
        let slot = slot(&self.ident);
        match &self.kind {
            Kind::Optional(ty) | Kind::Required(ty) => {
                self.set(self.source_value(ty, value, source))
            }
            Kind::Many(ty) if self.shape == Shape::Each => {
                let value = self.source_value(ty, value, source);
                quote!(#slot.push(::core::option::Option::Some(#value));)
            }
            Kind::Many(_) if self.shape == Shape::Signed => {
                self.push_value(&quote!(#slot), value, source, Some(quote!(true)))
            }
            Kind::Many(_) => self.pushing(|into| self.push_value(&into, value, source, None)),
            Kind::Switch | Kind::Count(_) => unreachable!("a switch or a count takes no value"),
        }
    }

    fn push_value(
        &self,
        into: &TokenStream2,
        value: TokenStream2,
        source: &str,
        sign: Option<TokenStream2>,
    ) -> TokenStream2 {
        let Kind::Many(ty) = &self.kind else {
            unreachable!("only a `Many` field pushes");
        };
        let item = |value: TokenStream2| match &sign {
            Some(sign) => quote!((#sign, #value)),
            None => value,
        };
        match self.delimiter {
            None => {
                let value = item(self.source_value(ty, value, source));
                quote!(#into.push(#value);)
            }
            Some(d) => {
                let d = d as u8;
                let piece = item(self.source_value(ty, quote!(__piece), source));
                quote!(for __piece in __wa::split(#value, #d) { #into.push(#piece); })
            }
        }
    }

    fn set(&self, value: TokenStream2) -> TokenStream2 {
        let slot = slot(&self.ident);
        let some = |value| quote!(::core::option::Option::Some(#value));
        match (&self.kind, self.shape) {
            (Kind::Optional(_), Shape::MaybeValue) => {
                let value = some(some(value));
                quote!(#slot = #value;)
            }
            (Kind::Optional(_) | Kind::Required(_), _) | (Kind::Many(_), Shape::OptionalVec) => {
                let value = some(value);
                quote!(#slot = #value;)
            }
            (Kind::Switch, _) if self.negate.is_some() => {
                let value = some(value);
                quote!(#slot = #value;)
            }
            _ => quote!(#slot = #value;),
        }
    }

    fn optional_read(&self, ty: &Type) -> TokenStream2 {
        let value = self.flag_value(ty, quote!(__value));
        let options = self.value_options();
        quote! {
            match __arg.read_value_opt_with(__input, #options) {
                ::core::option::Option::Some(__value) => ::core::option::Option::Some(#value),
                ::core::option::Option::None => ::core::option::Option::None,
            }
        }
    }

    fn shown_default(&self) -> Option<String> {
        if self.hide_default_value {
            return None;
        }
        let stated = (!self.defaults.is_empty())
            .then(|| self.defaults.join(", "))
            .or_else(|| {
                let note = self.default_note.as_ref()?;
                note.constant.is_none().then(|| note.text.clone())
            });
        stated.or_else(|| self.computed_default())
    }

    fn shown_env(&self) -> Option<&str> {
        self.env.as_deref().filter(|_| !self.hide_env)
    }

    fn given_type(&self) -> TokenStream2 {
        let (option, vec) = (quote!(::core::option::Option), quote!(::std::vec::Vec));
        match (&self.kind, self.shape) {
            (Kind::Switch, _) => quote!(bool),
            (Kind::Count(ty) | Kind::Required(ty), _) => {
                let ty = type_tokens(ty);
                quote!(#ty)
            }
            (Kind::Optional(ty), Shape::MaybeValue) => {
                let ty = type_tokens(ty);
                quote!(#option<#option<#ty>>)
            }
            (Kind::Optional(ty), _) => {
                let ty = type_tokens(ty);
                quote!(#option<#ty>)
            }
            (Kind::Many(ty), Shape::OptionalVec) => {
                let ty = type_tokens(ty);
                quote!(#option<#vec<#ty>>)
            }
            (Kind::Many(ty), Shape::Grouped) => {
                let ty = type_tokens(ty);
                quote!(#vec<#vec<#ty>>)
            }
            (Kind::Many(ty), Shape::Each) => {
                let ty = type_tokens(ty);
                quote!(#vec<#option<#ty>>)
            }
            (Kind::Many(ty), Shape::Signed) => {
                let ty = type_tokens(ty);
                quote!(#vec<(bool, #ty)>)
            }
            (Kind::Many(ty), _) => {
                let ty = type_tokens(ty);
                quote!(#vec<#ty>)
            }
        }
    }

    fn made_type(&self) -> TokenStream2 {
        match (&self.kind, self.shape) {
            (Kind::Count(ty) | Kind::Required(ty) | Kind::Optional(ty), _) => {
                let ty = type_tokens(ty);
                quote!(#ty)
            }
            (Kind::Many(ty), Shape::OptionalVec) => {
                let ty = type_tokens(ty);
                quote!(::std::vec::Vec<#ty>)
            }
            _ => self.given_type(),
        }
    }

    fn computed_default(&self) -> Option<String> {
        let (names, _) = self.default_from.as_ref()?;
        let names: Vec<String> = names.iter().map(|n| format!("`{n}`")).collect();
        Some(format!("from {}", names.join(", ")))
    }

    fn pushing(&self, push: impl FnOnce(TokenStream2) -> TokenStream2) -> TokenStream2 {
        let slot = slot(&self.ident);
        match self.shape {
            Shape::Plain => push(quote!(#slot)),
            Shape::OptionalVec => {
                let body = push(quote!(__into));
                quote!({
                    let __into = #slot.get_or_insert_with(::std::vec::Vec::new);
                    #body
                })
            }
            Shape::Grouped => {
                let body = push(quote!(__into));
                quote!({
                    let mut __into = ::std::vec::Vec::new();
                    #body
                    #slot.push(__into);
                })
            }
            Shape::Each | Shape::MaybeValue | Shape::Signed => {
                unreachable!("not a `Vec` of values")
            }
        }
    }

    fn clear(&self) -> TokenStream2 {
        let slot = slot(&self.ident);
        match self.shape {
            Shape::OptionalVec => quote!(#slot = ::core::option::Option::None;),
            _ => quote!(#slot.clear();),
        }
    }

    fn unset(&self, displaced: bool) -> TokenStream2 {
        let slot = slot(&self.ident);
        if self.negate.is_some() {
            return quote!(#slot.is_none());
        }
        let has = self.has();
        let not_displaced = displaced.then(|| {
            let displaced = displaced_flag(&self.ident);
            quote!(&& !#displaced)
        });
        quote!(!#has #not_displaced)
    }

    fn fallback(&self, env: bool, displaced: bool) -> TokenStream2 {
        let slot = slot(&self.ident);
        if self.negate.is_some() {
            return self.negatable_fallback(env);
        }
        let unset = self.unset(displaced);
        let assign = |value: TokenStream2, source: &str| self.assign(value, source);
        if !env {
            if let Some(function) = &self.default_fn {
                let set = self.set(quote!(#function()));
                return quote!(if #unset { #set });
            }
            if self.defaults.is_empty() {
                return quote!();
            }
            let bytes = |value: &String| {
                let literal = lit_bytes(value);
                quote!(__wa::BStr::new(#literal))
            };
            if matches!(self.kind, Kind::Many(_))
                && !matches!(self.shape, Shape::Each | Shape::Signed)
            {
                let display = self.display();
                let assigns = self.pushing(|into| {
                    let pushes = self
                        .defaults
                        .iter()
                        .map(|v| self.push_value(&into, bytes(v), &display, None));
                    quote!(#(#pushes)*)
                });
                return quote!(if #unset { #assigns });
            }
            let assigns = self
                .defaults
                .iter()
                .map(|value| assign(bytes(value), &self.display()));
            return quote!(if #unset { #(#assigns)* });
        }
        self.env
            .as_ref()
            .map(|var| {
                let apply_from = |var: &str| match &self.kind {
                    Kind::Switch => quote!(#slot = __wa::env::truthy(&__raw);),
                    Kind::Count(ty) => {
                        let ty = type_tokens(ty);
                        quote! {
                            if let ::core::option::Option::Some(::core::result::Result::Ok(__n)) =
                                __raw.to_str().map(str::parse::<#ty>)
                            {
                                #slot = __n;
                            }
                        }
                    }
                    _ => {
                        let assign = assign(quote!(__value), &format!("${var}"));
                        quote! {
                            let __value = __wa::BStr::new(__raw.as_encoded_bytes());
                            #assign
                        }
                    }
                };
                let chain = self.env_chain(var, &apply_from);
                quote!(if #unset { #chain })
            })
            .unwrap_or_default()
    }

    fn env_chain(&self, env: &str, apply: &dyn Fn(&str) -> TokenStream2) -> TokenStream2 {
        let current = lit_str(env);
        let names = std::iter::once((env, false))
            .chain(self.env_fallback.iter().map(|name| (name.as_str(), false)))
            .chain(self.deprecated_env.iter().map(|name| (name.as_str(), true)));
        let branches = names.map(|(name, deprecated)| {
            let name_lit = lit_str(name);
            let apply = apply(name);
            let record = deprecated.then(
                || quote!(__wa::deprecated_env(#name_lit, ::core::option::Option::Some(#current));),
            );
            quote! {
                if let ::core::option::Option::Some(__raw) = __wa::env::var(#name_lit) {
                    #record
                    #apply
                }
            }
        });
        let branches: Vec<_> = branches.collect();
        quote!(#(#branches)else*)
    }

    fn negatable_fallback(&self, env: bool) -> TokenStream2 {
        let slot = slot(&self.ident);
        let value = if env {
            let Some(var) = &self.env else {
                return quote!();
            };
            let apply =
                |_: &str| quote!(#slot = ::core::option::Option::Some(__wa::env::truthy(&__raw)););
            self.env_chain(var, &apply)
        } else {
            match (&self.default_fn, self.defaults.first()) {
                (Some(function), _) => quote!(#slot = ::core::option::Option::Some(#function());),
                (None, Some(default)) => {
                    let default = default == "true";
                    quote!(#slot = ::core::option::Option::Some(#default);)
                }
                (None, None) => return quote!(),
            }
        };
        quote!(if #slot.is_none() { #value })
    }

    fn word_value(&self, ty: &Type, word: TokenStream2, display: &TokenStream2) -> TokenStream2 {
        let error =
            |cause| quote!(__wa::Error::invalid_value(#word.offset, #display, #word.value, #cause));
        let check = self.check(quote!(#word.value), error);
        if let Some(parsed) = self.parsed_with(&quote!(#word.value), error) {
            return quote!({ #check #parsed });
        }
        let (ty, unwrap) = self.parsed(ty);
        quote!({ #check #word.convert::<#ty>(#display)? #unwrap })
    }

    fn help_item(&self) -> TokenStream2 {
        let short = opt_char(self.short());
        let long = opt_str(self.longs().first().copied());
        let aliases = self.longs().into_iter().skip(1).map(|s| lit_str(s));
        let visible_aliases = self.visible_aliases.iter().map(|s| lit_str(s));
        let value_names = self.value_names.iter().map(|s| lit_str(s));
        let negate = opt_str(self.negate.as_deref());
        let require_equals = self.require_equals;
        let global = self.is_global();
        let positional = self.is_positional();
        let trailing = self.double_dash() == DoubleDash::Required;
        let stop_flags = self.is_positional()
            && (self.double_dash() == DoubleDash::Automatic || self.stop_flags);
        let display = self.display();
        let value_name = if positional {
            opt_str(Some(&display))
        } else {
            opt_str(self.value_name.as_deref())
        };
        let shown = |expr: &TokenStream2| quote!(::winnow_args::__text!(@expr #expr));
        let (help, long_help) = match (&self.help_expr, &self.long_help_expr) {
            (Some(expr), _) => (shown(expr), shown(expr)),
            (None, Some(expr)) => (text(&self.help), shown(expr)),
            (None, None) => (text(&self.help), text(&self.long_help)),
        };
        let heading = opt_str(self.heading.as_deref());
        let admonitions = self.admonitions.iter().map(|(kind, said)| {
            let kind = kind.tokens();
            let said = said.help();
            quote!(::winnow_args::help::Admonition { kind: #kind, text: #said })
        });
        let hide = self.hide;
        let more_shorts = self.short_aliases.iter().map(|c| lit_char(*c));
        let plus = opt_char(self.plus);
        let optional_value = self.optional_value();
        let values = self.values;
        let more_values = self.values_max.is_some();
        let hint_tokens = match (&self.hint, value_type(self)) {
            (Some(hint), _) => {
                let hint = Ident::new(hint, Span::call_site());
                quote!(::winnow_args::complete::Hint::#hint)
            }
            (None, Some(ty)) => {
                let ty = type_tokens(&ty);
                quote!(<#ty as ::winnow_args::FromArg>::HINT)
            }
            (None, None) => quote!(::winnow_args::complete::Hint::Nothing),
        };
        let complete = match &self.complete {
            Some(function) => quote!(::core::option::Option::Some(#function)),
            None => quote!(::core::option::Option::None),
        };
        let required = matches!(self.kind, Kind::Required(_))
            && self.defaults.is_empty()
            && self.default_fn.is_none()
            && self.env.is_none()
            && self.default_from.is_none()
            && !self.keywords
            || self.required;
        let multiple = self.multiple();
        let note = self
            .default_note
            .as_ref()
            .and_then(|note| note.constant.as_ref());
        let default = match note {
            Some(note) if !self.hide_default_value && self.defaults.is_empty() => {
                quote!(::core::option::Option::Some(#note))
            }
            _ => opt_str(self.shown_default().as_deref()),
        };
        let env = opt_str(self.shown_env());
        let value_ty = value_type(self);
        let choices = match (&self.choices, value_ty.as_ref()) {
            (Some(choices), _) => {
                let choices = choices.iter().map(|c| lit_str(c));
                quote!(&[#(#choices),*])
            }
            (None, Some(ty)) => {
                let ty = type_tokens(ty);
                quote!(<#ty as ::winnow_args::FromArg>::CHOICES)
            }
            (None, None) => quote!(&[]),
        };
        let choice_help = choice_help_fn(
            &self.choice_help,
            self.choices.as_deref(),
            value_ty.as_ref(),
        );
        let hide_choices = self.hide_choices;
        let choices_open = self.choices_open;
        let deprecated = DeprecationDoc::tokens(self.deprecation.as_ref());
        quote! {
            ::winnow_args::help::Item {
                short: #short,
                long: #long,
                aliases: &[#(#aliases),*],
                visible_aliases: &[#(#visible_aliases),*],
                negate: #negate,
                value_name: #value_name,
                value_names: &[#(#value_names),*],
                help: #help,
                long_help: #long_help,
                heading: #heading,
                hide: #hide,
                positional: #positional,
                required: #required,
                multiple: #multiple,
                trailing: #trailing,
                stop_flags: #stop_flags,
                default: #default,
                env: #env,
                choices: #choices,
                choice_help: #choice_help,
                hide_choices: #hide_choices,
                choices_open: #choices_open,
                deprecated: #deprecated,
                require_equals: #require_equals,
                global: #global,
                more_shorts: &[#(#more_shorts),*],
                plus: #plus,
                optional_value: #optional_value,
                values: #values,
                more_values: #more_values,
                hint: #hint_tokens,
                complete: #complete,
                admonitions: &[#(#admonitions),*],
                warning: "",
            }
        }
    }
}

fn seen_flag(ident: &Ident) -> Ident {
    format_ident!("__seen_{}", ident)
}

fn displaced_flag(ident: &Ident) -> Ident {
    format_ident!("__displaced_{}", ident)
}

fn slot(ident: &Ident) -> Ident {
    let name = ident.to_string();
    let name = name.trim_start_matches("r#");
    let bare = name.trim_start_matches('_');
    let underscores = name.len() - bare.len();
    if underscores == 0 {
        format_ident!("__slot_{}", bare)
    } else {
        format_ident!("__slot{}_{}", "u".repeat(underscores), bare)
    }
}

fn index_of(fields: &[Field], f: &Field) -> usize {
    fields
        .iter()
        .position(|g| g.ident == f.ident)
        .expect("a field of this struct")
}

// ---- struct-level options --------------------------------------------------

/// `spec = "Name"` on a type, field or variant.
fn spec_name(attrs: &[Attribute]) -> Result<Option<String>> {
    let Some(item) = common::item(attrs, "spec") else {
        return Ok(None);
    };
    let Some(name) = common::str_value(item) else {
        return Err(err(
            common::value_span(item),
            "expected a string literal or `env!(\"VAR\")`",
        ));
    };
    if name.is_empty() || name.contains(['/', '\\', ':', '.']) {
        return Err(err(
            common::value_span(item),
            "`spec` is a name as a type's is: a file is named after it",
        ));
    }
    Ok(Some(name))
}

fn filed(input: &DeriveInput) -> String {
    common::filed(input)
}

struct Group {
    name: String,
    required: bool,
    multiple: bool,
    message: Option<String>,
}

#[derive(Default)]
struct StructOptions {
    override_self: Option<OverrideSelf>,
    subcommand_negates_reqs: bool,
    args_conflicts_with_subcommands: bool,
    subcommand_precedence_over_arg: bool,
    dont_delimit_trailing_values: bool,
    arg_required_else_help: bool,
    groups: Vec<Group>,
    restart_token: Option<String>,
    default_subcommand: Option<String>,
    default_subcommand_flags: bool,
    default_subcommand_help: bool,
    default_subcommand_on_empty: bool,
    flatten_help: bool,
    next_help_heading: Option<String>,
    headings: Vec<(String, String)>,
    surface: Option<String>,
    available_if: Vec<String>,
    examples: Vec<[String; 3]>,
    effect: Option<String>,
    validate: Option<TokenStream2>,
    name: String,
    version: Option<TokenStream2>,
    version_text: String,
    author: Option<String>,
    about: Option<Said>,
    long_about: Option<Said>,
    after_help: Said,
    after_long_help: Said,
    before_help: Said,
    before_long_help: Said,
    usage: Said,
    long_version: Option<TokenStream2>,
    disable_help_flag: bool,
    disable_help_short: bool,
    brief_help: bool,
    disable_version_flag: bool,
    disable_help_subcommand: bool,
    unknown_flags_value: bool,
    long_only: bool,
    plus_options: bool,
    multicall: bool,
}

fn struct_options(input: &DeriveInput) -> Result<StructOptions> {
    let mut options = StructOptions::default();
    for attr in input.attrs.iter().filter(|a| ours(a)) {
        for item in &attr.meta {
            if is(item, "spec") || is(item, "verbatim_doc_comment") {
                continue;
            }
            if is(item, "restart_token") {
                options.restart_token = Some(text_lit(&tokens(item), item.name.span())?.0);
            } else if is(item, "default_subcommand") {
                options.default_subcommand = Some(text_lit(&tokens(item), item.name.span())?.0);
            } else if is(item, "default_subcommand_flags") {
                options.default_subcommand_flags = true;
            } else if is(item, "default_subcommand_on_empty") {
                options.default_subcommand_on_empty = true;
            } else if is(item, "default_subcommand_help") {
                options.default_subcommand_help = true;
            } else if is(item, "flatten_help") {
                options.flatten_help = true;
            } else if is(item, "next_help_heading") {
                options.next_help_heading = Some(text_lit(&tokens(item), item.name.span())?.0);
            } else if is(item, "heading") {
                let (title, [help]) = titled(item, ["help"])?;
                options.headings.push((title, help));
            } else if is(item, "surface") {
                options.surface = Some(text_lit(&tokens(item), item.name.span())?.0);
            } else if is(item, "available_if") {
                options.available_if.extend(aliases(item)?);
            } else if is(item, "effect") {
                options.effect = Some(effect_name(item)?);
            } else if is(item, "example") {
                let example = if eq_value(item).is_some() {
                    [
                        text_lit(&tokens(item), item.name.span())?.0,
                        String::new(),
                        String::new(),
                    ]
                } else {
                    let (code, [header, help]) = titled(item, ["header", "help"])?;
                    [code, header, help]
                };
                options.examples.push(example);
            } else if is(item, "validate") {
                if options.validate.is_some() {
                    return Err(err(item.span, "`validate` is given twice"));
                }
                options.validate =
                    Some(eq_value(item).ok_or_else(|| err(item.name.span(), "expected a value"))?);
            } else if is(item, "arg_required_else_help") {
                options.arg_required_else_help = true;
            } else if is(item, "override_self") {
                options.override_self = Some(OverrideSelf::parse(item)?);
            } else if is(item, "subcommand_negates_reqs") {
                options.subcommand_negates_reqs = true;
            } else if is(item, "args_conflicts_with_subcommands") {
                options.args_conflicts_with_subcommands = true;
            } else if is(item, "subcommand_precedence_over_arg") {
                options.subcommand_precedence_over_arg = true;
            } else if is(item, "dont_delimit_trailing_values") {
                options.dont_delimit_trailing_values = true;
            } else if is(item, "long_only") {
                options.long_only = true;
            } else if is(item, "plus_options") {
                options.plus_options = true;
            } else if is(item, "multicall") {
                options.multicall = true;
            } else if is(item, "unknown_flags") {
                let (mode, span) = text_lit(&tokens(item), item.name.span())?;
                options.unknown_flags_value = match mode.as_str() {
                    "value" => true,
                    "error" => false,
                    _ => return Err(err(span, "expected \"value\" or \"error\"")),
                };
            } else if is(item, "name") {
                options.name = text_lit(&tokens(item), item.name.span())?.0;
            } else if is(item, "author") {
                options.author = if eq_value(item).is_some() {
                    Some(text_lit(&tokens(item), item.name.span())?.0)
                } else {
                    std::env::var("CARGO_PKG_AUTHORS").ok()
                }
                .filter(|author| !author.is_empty());
            } else if is(item, "version") {
                let (version, text) = if eq_value(item).is_some() {
                    const_text(&tokens(item), item.name.span())?
                } else {
                    let text = std::env::var("CARGO_PKG_VERSION").ok();
                    (quote!(::core::env!("CARGO_PKG_VERSION")), text)
                };
                options.version = Some(version);
                options.version_text = text.unwrap_or_default();
            } else if is(item, "about") {
                options.about = Some(Said::read(&tokens(item), item.name.span())?);
            } else if is(item, "long_about") {
                options.long_about = Some(Said::read(&tokens(item), item.name.span())?);
            } else if is(item, "long_version") {
                options.long_version = Some(const_text(&tokens(item), item.name.span())?.0);
            } else if is(item, "after_help") {
                options.after_help = Said::read(&tokens(item), item.name.span())?;
            } else if is(item, "after_long_help") {
                options.after_long_help = Said::read(&tokens(item), item.name.span())?;
            } else if is(item, "before_help") {
                options.before_help = Said::read(&tokens(item), item.name.span())?;
            } else if is(item, "before_long_help") {
                options.before_long_help = Said::read(&tokens(item), item.name.span())?;
            } else if is(item, "usage") {
                options.usage = Said::read(&tokens(item), item.name.span())?;
            } else if is(item, "disable_help_flag") {
                options.disable_help_flag = true;
            } else if is(item, "disable_help_short") {
                options.disable_help_short = true;
            } else if is(item, "brief_help") {
                options.brief_help = true;
            } else if is(item, "disable_version_flag") {
                options.disable_version_flag = true;
            } else if is(item, "disable_help_subcommand") {
                options.disable_help_subcommand = true;
            } else if is(item, "output") {
                // Only documentation builds read these.  Still check the shape.
                let inner = group_contents(&tokens(item))
                    .ok_or_else(|| err(item.name.span(), "expected `output(\"name\", ...)`"))?;
                let parts =
                    winnow_syn::split_commas(&inner.clone().into_iter().collect::<Vec<_>>());
                let mut iter = parts.iter().filter(|p| !p.is_empty());
                if let Some(first) = iter.next() {
                    let stream: TokenStream = first.clone().into_iter().collect();
                    text_lit(&stream, item.name.span())?;
                }
                for part in iter {
                    let key = match &part[..] {
                        [TokenTree::Ident(key), ..] => key.clone(),
                        _ => {
                            return Err(err(
                                first_span(&part.clone().into_iter().collect(), item.name.span()),
                                "expected `default`, `framing` or `help`",
                            ))
                        }
                    };
                    if key == "default" {
                        continue;
                    }
                    if key != "framing" && key != "help" {
                        return Err(err(key.span(), "expected `default`, `framing` or `help`"));
                    }
                }
            } else if is(item, "exit_code") {
                let inner = group_contents(&tokens(item))
                    .ok_or_else(|| err(item.name.span(), "expected `exit_code(n, \"meaning\")`"))?;
                let parts =
                    winnow_syn::split_commas(&inner.clone().into_iter().collect::<Vec<_>>());
                let code = parts
                    .first()
                    .and_then(|p| parse_usize(&p.clone().into_iter().collect()))
                    .ok_or_else(|| {
                        err(first_span(&inner, item.name.span()), "expected a number")
                    })?;
                let _ = code;
                if let Some(meaning) = parts.get(1) {
                    let stream: TokenStream = meaning.clone().into_iter().collect();
                    text_lit(&stream, item.name.span())?;
                }
            } else if is(item, "group") {
                let inner = group_contents(&tokens(item))
                    .ok_or_else(|| err(item.name.span(), "expected `group(\"name\", ...)`"))?;
                let parts =
                    winnow_syn::split_commas(&inner.clone().into_iter().collect::<Vec<_>>());
                let mut iter = parts.iter().filter(|p| !p.is_empty());
                let first: TokenStream = iter
                    .next()
                    .map(|p| p.clone().into_iter().collect())
                    .unwrap_or_default();
                let name = text_lit(&first, item.name.span())?.0;
                let (mut required, mut multiple, mut message) = (false, false, None);
                for part in iter {
                    let key = match &part[..] {
                        [TokenTree::Ident(key), ..] => key.clone(),
                        _ => {
                            return Err(err(
                                first_span(&part.clone().into_iter().collect(), item.name.span()),
                                "expected `required`, `multiple` or `message`",
                            ))
                        }
                    };
                    match key.to_string().as_str() {
                        "required" => required = true,
                        "multiple" => multiple = true,
                        "message" => {
                            let rest: TokenStream = part[part.len().saturating_sub(1)..]
                                .iter()
                                .cloned()
                                .collect();
                            message = Some(text_lit(&rest, item.name.span())?.0);
                        }
                        _ => {
                            return Err(err(
                                key.span(),
                                "expected `required`, `multiple` or `message`",
                            ))
                        }
                    }
                }
                options.groups.push(Group {
                    name,
                    required,
                    multiple,
                    message,
                });
            } else {
                return Err(err(item.span,
                    "expected `group(\"name\", ...)`, `restart_token`, `default_subcommand`, \
                     `default_subcommand_flags`, `default_subcommand_help`, `default_subcommand_on_empty`, `arg_required_else_help`, `override_self`, `subcommand_negates_reqs`, `args_conflicts_with_subcommands`, `subcommand_precedence_over_arg`, `dont_delimit_trailing_values`, `unknown_flags`, `long_only`, \
                     `plus_options`, `multicall`, `validate`, `name`, `version`, `author`, `about`, `long_about`, `verbatim_doc_comment`, `after_help`, `after_long_help`, `before_help`, `before_long_help`, `usage`, \
                     `long_version`, `brief_help`, `example`, \
                     `heading(\"title\", help = ...)`, `next_help_heading`, `flatten_help`, `surface`, `available_if`, \
                     `effect`, `output(\"name\", ...)`, `exit_code(n, \"meaning\")` or a `disable_*` option"));
            }
        }
    }
    Ok(options)
}

fn parse_usize(stream: &TokenStream) -> Option<usize> {
    let all: Vec<TokenTree> = stream.clone().into_iter().collect();
    match &all[..] {
        [TokenTree::Literal(lit)] => {
            let raw = lit.to_string();
            raw.trim_end_matches(|c: char| c.is_ascii_alphabetic())
                .parse()
                .ok()
        }
        _ => None,
    }
}

fn value_count(stream: &TokenStream, fallback: Span) -> Result<(usize, Option<usize>)> {
    let all: Vec<TokenTree> = stream.clone().into_iter().collect();
    let at = first_span(stream, fallback);
    let dots = all.windows(2).position(|w| {
        matches!(&w[0], TokenTree::Punct(p) if p.as_char() == '.')
            && matches!(&w[1], TokenTree::Punct(p) if p.as_char() == '.')
    });
    let bad = || {
        err(
            at,
            "`values` is at least 1, and a range does not end below its start",
        )
    };
    let number = |part: &[TokenTree]| -> Result<usize> {
        let tokens: TokenStream = part.iter().cloned().collect();
        parse_usize(&tokens).ok_or_else(|| err(first_span(&tokens, at), "expected a number"))
    };
    let (min, max) = match dots {
        Some(pos) => {
            let min = if pos == 0 { 1 } else { number(&all[..pos])? };
            let rest = &all[pos + 2..];
            let (closed, rest) = match rest {
                [TokenTree::Punct(eq), tail @ ..] if eq.as_char() == '=' => (true, tail),
                _ => (false, rest),
            };
            let max = if rest.is_empty() {
                usize::MAX
            } else {
                let end = number(rest)?;
                if closed {
                    end
                } else {
                    end.saturating_sub(1)
                }
            };
            (min, Some(max))
        }
        None => (number(&all)?, None),
    };
    if min == 0 || max.is_some_and(|max| max < min) {
        return Err(bad());
    }
    Ok((min, max))
}

fn is_bool_word(word: &str) -> bool {
    matches!(word, "true" | "false")
}

const UNKNOWN_OPTION: &str = "unknown `arg` option; expected one of `short`, `long`, `alias`, `visible_alias`, `global`, `count`, \
     `positional`, `value_name`, `double_dash`, `subcommand`, `flatten`, `sequence`, `unknown`, `skip`, \
     `delimiter`, `choices`, `choices_strict`, `hide_choices`, `env`, `env_fallback`, `deprecated_env`, `default`, `default_missing`, `allow_negative_numbers`, \
     `allow_hyphen_values`, `require_equals`, `keep_equals`, `detached_only`, `negate`, `bool_value`, `two_dashes`, `prefix`, `values`, `value_names`, \
     `value_terminator`, `default_fn`, `default_from`, `default_note`, `default_if`, `from_str`, `parse_with`, \
     `stop_flags`, `plus`, `keywords`, `conflicts`, `overrides`, `override_self`, `requires`, `required`, `required_unless`, `required_unless_all`, `required_if`, `required_if_all`, `requires_if`, `exclusive`, \
     `group`, `help`, `long_help`, `verbatim_doc_comment`, `help_heading`, `surface`, `available_if`, `note`, `warning`, `effect`, `hide`, `hide_default_value`, `hide_env`, `display_order`, `deprecated`, `deprecated_warn_at`, `deprecated_remove_at`, `hint`, `complete`";

// ---- field options ---------------------------------------------------------

fn parse_choices(item: &MetaItem) -> Result<(Vec<String>, Vec<String>)> {
    let inner = group_contents(&tokens(item))
        .ok_or_else(|| err(item.name.span(), "expected `choices(...)`"))?;
    let parts = winnow_syn::split_commas(&inner.clone().into_iter().collect::<Vec<_>>());
    let mut names = Vec::new();
    let mut helps = Vec::new();
    for part in parts.iter().filter(|p| !p.is_empty()) {
        let eq = part
            .iter()
            .position(|tt| matches!(tt, TokenTree::Punct(p) if p.as_char() == '='));
        let (name_part, help_part) = match eq {
            Some(at) => (&part[..at], Some(&part[at + 1..])),
            None => (&part[..], None),
        };
        let name: TokenStream = name_part.iter().cloned().collect();
        names.push(text_lit(&name, item.name.span())?.0);
        let help = match help_part {
            Some(part) => {
                let stream: TokenStream = part.iter().cloned().collect();
                text_lit(&stream, item.name.span())?.0
            }
            None => String::new(),
        };
        helps.push(help);
    }
    let described = helps.iter().any(|h| !h.is_empty());
    Ok((names, described.then_some(helps).unwrap_or_default()))
}

fn role_alone(f: &SynField) -> Result<()> {
    let role = ["skip", "flatten", "sequence", "unknown"]
        .into_iter()
        .find(|role| common::flag(&f.attrs, role));
    let Some(role) = role else {
        return Ok(());
    };
    for item in common::ours_attrs(&f.attrs).flat_map(|a| a.meta.iter()) {
        let alone = is(item, role) || (role == "sequence" && is(item, "unknown"));
        let named = matches!(role, "flatten" | "sequence") && is(item, "spec");
        if !alone && !named {
            return Err(err(
                item.span,
                format!("a `{role}` field takes no other `arg` options"),
            ));
        }
    }
    Ok(())
}

fn field(f: &SynField) -> Result<Field> {
    let ident = f.ident.clone().expect("named field");
    let bare = ident.to_string().trim_start_matches("r#").to_owned();

    let mut short = None;
    let mut long = None;
    let mut positional = false;
    let mut count = false;
    let mut subcommand = false;
    let mut global = false;
    let mut alias = Vec::new();
    let mut delimiter = None;
    let mut choices = None;
    let mut choice_help = Vec::new();
    let mut hide_choices = false;
    let mut choices_open = false;
    let (mut help_expr, mut long_help_expr) = (None, None);
    let mut deprecation = None;
    let mut env_fallback = Vec::new();
    let mut deprecated_env = Vec::new();
    let mut env = None;
    let mut defaults = Vec::new();
    let mut double_dash = None;
    let mut default_missing = None;
    let mut negative_numbers = false;
    let mut hyphen_values = false;
    let mut require_equals = false;
    let mut keep_equals = false;
    let mut detached_only = false;
    let (mut two_dashes, mut prefix) = (false, false);
    let mut values = 1;
    let (mut values_max, mut value_terminator) = (None, None);
    let (mut default_fn, mut default_note, mut default_ifs) = (None, None, Vec::new());
    let mut default_from = None;
    let mut stop_flags = false;
    let mut plus = None;
    let mut keywords = false;
    let mut short_aliases = Vec::new();
    let mut visible = Vec::new();
    let mut negate: Option<Option<String>> = None;
    let (doc_help, doc_long_help) = docs(&f.attrs)?;
    let (mut help, mut long_help, mut heading, mut hide) = (None, None, None, false);
    let (mut surface, mut available_if) = (None, Vec::new());
    let mut admonitions = Vec::new();
    let (mut hide_default_value, mut hide_env, mut display_order) = (false, false, None);
    let mut from_str = false;
    let mut parse_with = None;
    let mut bool_value = false;
    let mut value_names = Vec::new();
    let mut effect = None;
    let (mut conflicts, mut overrides, mut requires) = (Vec::new(), Vec::new(), Vec::new());
    let mut override_self = None;
    let (mut required, mut required_unless, mut group) = (false, Vec::new(), None);
    let (mut required_unless_all, mut required_ifs) = (Vec::new(), Vec::new());
    let mut required_if_all = Vec::new();
    let (mut requires_ifs, mut exclusive) = (Vec::new(), false);
    let mut value_name = None;
    let (mut hint, mut complete) = (None, None);

    for item in common::ours_attrs(&f.attrs).flat_map(|a| a.meta.iter()) {
        if is(item, "hint") {
            let (name, span) = text_lit(&tokens(item), item.name.span())?;
            hint = Some(
                match name.as_str() {
                    "file" => "Files",
                    "dir" => "Dirs",
                    "command" => "Commands",
                    "none" => "Nothing",
                    _ => {
                        return Err(err(
                            span,
                            "a hint is \"file\", \"dir\", \"command\" or \"none\"",
                        ))
                    }
                }
                .to_owned(),
            );
        } else if is(item, "complete") {
            complete =
                Some(eq_value(item).ok_or_else(|| err(item.name.span(), "expected a value"))?);
        } else if is(item, "short") {
            let c = if eq_value(item).is_some() {
                common::char_value(item)
                    .ok_or_else(|| err(common::value_span(item), "expected a character literal"))?
            } else {
                bare.chars()
                    .next()
                    .ok_or_else(|| err(item.name.span(), "cannot infer a short name"))?
            };
            match short {
                None => short = Some(c),
                Some(_) => short_aliases.push(c),
            }
        } else if is(item, "long") {
            let name = if eq_value(item).is_some() {
                text_lit(&tokens(item), item.name.span())?.0
            } else {
                bare.replace('_', "-")
            };
            match long {
                None => long = Some(name),
                Some(_) => alias.push(name),
            }
        } else if is(item, "positional") {
            positional = true;
        } else if is(item, "count") {
            count = true;
        } else if is(item, "subcommand") {
            subcommand = true;
        } else if is(item, "global") {
            global = true;
        } else if is(item, "alias") {
            alias.extend(aliases(item)?);
        } else if is(item, "visible_alias") {
            visible.extend(aliases(item)?);
        } else if is(item, "help") {
            match const_text(&tokens(item), item.name.span())? {
                (_, Some(text)) => help = Some(text),
                (expr, None) => help_expr = Some(expr),
            }
        } else if is(item, "long_help") {
            match const_text(&tokens(item), item.name.span())? {
                (_, Some(text)) => long_help = Some(text),
                (expr, None) => long_help_expr = Some(expr),
            }
        } else if is(item, "help_heading") {
            heading = Some(text_lit(&tokens(item), item.name.span())?.0);
        } else if is(item, "surface") {
            surface = Some(text_lit(&tokens(item), item.name.span())?.0);
        } else if is(item, "available_if") {
            available_if.extend(aliases(item)?);
        } else if is(item, "hide") {
            hide = true;
        } else if is(item, "hide_choices") {
            hide_choices = true;
        } else if is(item, "choices_strict") {
            let value = eq_value(item).ok_or_else(|| err(item.name.span(), "expected a value"))?;
            let all: Vec<TokenTree> = value.clone().into_iter().collect();
            choices_open = match &all[..] {
                [TokenTree::Ident(i)] if i == "false" => true,
                [TokenTree::Ident(i)] if i == "true" => false,
                _ => {
                    return Err(err(
                        first_span(&value, item.name.span()),
                        "expected `true` or `false`",
                    ))
                }
            };
        } else if DeprecationDoc::option(item, &mut deprecation)? {
        } else if is(item, "env_fallback") {
            env_fallback.extend(aliases(item)?);
        } else if is(item, "deprecated_env") {
            deprecated_env.extend(aliases(item)?);
        } else if is(item, "from_str") {
            from_str = true;
        } else if is(item, "parse_with") {
            parse_with =
                Some(eq_value(item).ok_or_else(|| err(item.name.span(), "expected a value"))?);
        } else if is(item, "hide_default_value") {
            hide_default_value = true;
        } else if is(item, "hide_env") {
            hide_env = true;
        } else if is(item, "display_order") {
            let value = eq_value(item).ok_or_else(|| err(item.name.span(), "expected a value"))?;
            display_order =
                Some(parse_usize(&value).ok_or_else(|| {
                    err(first_span(&value, item.name.span()), "expected a number")
                })?);
        } else if is(item, "note") {
            admonitions.push((
                Admonition::Note,
                Said::read(&tokens(item), item.name.span())?,
            ));
        } else if is(item, "warning") {
            admonitions.push((
                Admonition::Warning,
                Said::read(&tokens(item), item.name.span())?,
            ));
        } else if is(item, "effect") {
            effect = Some(effect_name(item)?);
        } else if is(item, "negate") {
            negate = Some(if eq_value(item).is_some() {
                let name = text_lit(&tokens(item), item.name.span())?.0;
                Some(name.strip_prefix("--").unwrap_or(&name).to_owned())
            } else {
                None
            });
        } else if is(item, "keywords") {
            keywords = true;
        } else if is(item, "spec") || is(item, "verbatim_doc_comment") {
        } else if is(item, "short_alias") {
            short_aliases.extend(letters(item)?);
        } else if is(item, "plus") {
            plus =
                Some(common::char_value(item).ok_or_else(|| {
                    err(common::value_span(item), "expected a character literal")
                })?);
        } else if is(item, "stop_flags") {
            stop_flags = true;
        } else if is(item, "values") {
            let value = eq_value(item).ok_or_else(|| err(item.name.span(), "expected a value"))?;
            (values, values_max) = value_count(&value, item.name.span())?;
        } else if is(item, "value_terminator") {
            value_terminator = Some(text_lit(&tokens(item), item.name.span())?.0);
        } else if is(item, "default_from") {
            let inner = group_contents(&tokens(item)).ok_or_else(|| {
                err(
                    item.name.span(),
                    "expected `default_from(field, …, function)`",
                )
            })?;
            let parts = split_args(&inner);
            let mut list: Vec<TokenStream> = parts
                .iter()
                .filter(|p| !p.is_empty())
                .map(|p| p.clone().into_iter().collect())
                .collect();
            let function = list.pop();
            if list.is_empty() || function.is_none() {
                return Err(err(item.span,
                    "expected `default_from(field, …, function)`: the fields it is made from, then a function or a closure"));
            }
            let names = list
                .iter()
                .map(|part| {
                    let all: Vec<TokenTree> = part.clone().into_iter().collect();
                    match &all[..] {
                        [TokenTree::Ident(name)] => Ok(name.clone()),
                        _ => Err(err(
                            first_span(part, item.name.span()),
                            "expected the name of a field",
                        )),
                    }
                })
                .collect::<Result<Vec<_>>>()?;
            default_from = Some((names, function.expect("checked")));
        } else if is(item, "default_fn") {
            default_fn =
                Some(eq_value(item).ok_or_else(|| err(item.name.span(), "expected a value"))?);
        } else if is(item, "default_note") {
            default_note = Some(Said::read(&tokens(item), item.name.span())?);
        } else if is(item, "default_if") {
            let inner = group_contents(&tokens(item))
                .ok_or_else(|| ranged(item, "expected `default_if(\"--flag\", \"value\")` or `default_if(\"--flag\", \"its value\", \"value\")`"))?;
            let parts = winnow_syn::split_commas(&inner.clone().into_iter().collect::<Vec<_>>());
            let mut words = Vec::new();
            for part in parts.iter().filter(|p| !p.is_empty()) {
                let stream: TokenStream = part.clone().into_iter().collect();
                words.push(text_lit(&stream, item.name.span())?.0);
            }
            default_ifs.push(match &words[..] {
                [selector, value] => (selector.clone(), None, value.clone()),
                [selector, equals, value] => {
                    (selector.clone(), Some(equals.clone()), value.clone())
                }
                _ => {
                    return Err(ranged(
                        item,
                        "expected `default_if(\"--flag\", \"value\")` or \
                     `default_if(\"--flag\", \"its value\", \"value\")`",
                    ))
                }
            });
        } else if is(item, "two_dashes") {
            two_dashes = true;
        } else if is(item, "prefix") {
            prefix = true;
        } else if is(item, "require_equals") {
            require_equals = true;
        } else if is(item, "keep_equals") {
            keep_equals = true;
        } else if is(item, "detached_only") {
            detached_only = true;
        } else if is(item, "allow_hyphen_values") {
            hyphen_values = true;
        } else if is(item, "allow_negative_numbers") {
            negative_numbers = true;
        } else if is(item, "default_missing") {
            default_missing = Some(text_lit(&tokens(item), item.name.span())?.0);
        } else if is(item, "double_dash") {
            let (mode, span) = text_lit(&tokens(item), item.name.span())?;
            double_dash = Some(match mode.as_str() {
                "required" => DoubleDash::Required,
                "automatic" => DoubleDash::Automatic,
                "optional" => DoubleDash::Optional,
                "preserve" => DoubleDash::Preserve,
                _ => {
                    return Err(err(
                        span,
                        "expected \"required\", \"automatic\", \"optional\" or \"preserve\"",
                    ))
                }
            });
        } else if is(item, "conflicts") {
            conflicts.extend(related(item)?);
        } else if is(item, "override_self") {
            override_self = Some(OverrideSelf::parse(item)?);
        } else if is(item, "overrides") {
            overrides.extend(aliases(item)?);
        } else if is(item, "requires") {
            requires.extend(related(item)?);
        } else if is(item, "required_unless") || is(item, "required_unless_all") {
            let others = aliases(item)?;
            if others.is_empty() {
                return Err(ranged(item, "name the fields it depends on"));
            }
            if is(item, "required_unless") {
                required_unless.extend(others);
            } else {
                required_unless_all.extend(others);
            }
        } else if is(item, "required_if") || is(item, "required_if_all") {
            let all = is(item, "required_if_all");
            let inner = group_contents(&tokens(item))
                .ok_or_else(|| err(item.name.span(), "expected a parenthesised value"))?;
            let parts = winnow_syn::split_commas(&inner.clone().into_iter().collect::<Vec<_>>());
            let mut words = Vec::new();
            for part in parts.iter().filter(|p| !p.is_empty()) {
                let stream: TokenStream = part.clone().into_iter().collect();
                words.push(text_lit(&stream, item.name.span())?.0);
            }
            let condition = match &words[..] {
                [selector] => (selector.clone(), None),
                [selector, equals] => (selector.clone(), Some(equals.clone())),
                _ => {
                    let key = if all {
                        "required_if_all"
                    } else {
                        "required_if"
                    };
                    return Err(err(
                        item.span,
                        format!(
                            "expected `{key}(\"--flag\")` or `{key}(\"--flag\", \"its value\")`"
                        ),
                    ));
                }
            };
            if all {
                required_if_all.push(condition);
            } else {
                required_ifs.push(condition);
            }
        } else if is(item, "requires_if") {
            let inner = group_contents(&tokens(item))
                .ok_or_else(|| err(item.name.span(), "expected a parenthesised value"))?;
            let parts = winnow_syn::split_commas(&inner.clone().into_iter().collect::<Vec<_>>());
            let mut words = Vec::new();
            for part in parts.iter().filter(|p| !p.is_empty()) {
                let stream: TokenStream = part.clone().into_iter().collect();
                words.push(text_lit(&stream, item.name.span())?.0);
            }
            requires_ifs.push(match &words[..] {
                [equals, selector] => (equals.clone(), selector.clone()),
                _ => {
                    return Err(err(
                        item.span,
                        "expected `requires_if(\"this field's value\", \"--flag\")`",
                    ))
                }
            });
        } else if is(item, "value_names") {
            value_names.extend(aliases(item)?);
        } else if is(item, "bool_value") {
            bool_value = true;
        } else if is(item, "exclusive") {
            exclusive = true;
        } else if is(item, "required") {
            required = true;
        } else if is(item, "group") {
            group = Some(text_lit(&tokens(item), item.name.span())?.0);
        } else if is(item, "env") {
            env = Some(if eq_value(item).is_some() {
                text_lit(&tokens(item), item.name.span())?.0
            } else {
                bare.to_uppercase()
            });
        } else if is(item, "default") {
            defaults.push(text_lit(&tokens(item), item.name.span())?.0);
        } else if is(item, "choices") {
            let (names, helps) = parse_choices(item)?;
            choices = Some(names);
            if !helps.is_empty() {
                choice_help = helps;
            }
        } else if is(item, "delimiter") {
            let c = common::char_value(item)
                .ok_or_else(|| err(common::value_span(item), "expected a character literal"))?;
            if !c.is_ascii() {
                return Err(err(
                    common::value_span(item),
                    "a delimiter is one ASCII character",
                ));
            }
            delimiter = Some(c as u8);
        } else if is(item, "value_name") {
            value_name = Some(text_lit(&tokens(item), item.name.span())?.0);
        } else {
            return Err(err(item.span, UNKNOWN_OPTION));
        }
    }

    let at = field_span(f);
    let error = |msg: String| -> Result<Field> { Err(err(at, msg)) };
    let kind = if count {
        Kind::Count(f.ty.clone())
    } else {
        kind(&f.ty)
    };
    let wrapped = |ty: &Type, outer: &str| {
        last_segment(ty)
            .filter(|last| last.ident == outer)
            .and_then(|segment| inner(&segment))
            .filter(|value| outer != "Vec" || !is_bytes(value))
    };
    let (kind, shape) = match kind {
        Kind::Optional(ty) => match (wrapped(&ty, "Option"), wrapped(&ty, "Vec")) {
            (Some(value), _) => (Kind::Optional(value), Shape::MaybeValue),
            (None, Some(value)) => (Kind::Many(value), Shape::OptionalVec),
            (None, None) => (Kind::Optional(ty), Shape::Plain),
        },
        Kind::Many(ty) => match (wrapped(&ty, "Vec"), wrapped(&ty, "Option"), signed(&ty)) {
            (Some(value), _, _) => (Kind::Many(value), Shape::Grouped),
            (None, Some(value), _) => (Kind::Many(value), Shape::Each),
            (None, None, Some(value)) => (Kind::Many(value), Shape::Signed),
            (None, None, None) => (Kind::Many(ty), Shape::Plain),
        },
        kind => (kind, Shape::Plain),
    };
    if shape == Shape::Signed
        && (plus.is_none()
            || plus != short
            || positional
            || subcommand
            || values != 1
            || values_max.is_some()
            || keywords)
    {
        return error(
            "a `Vec<(bool, T)>` is a flag with `plus` equal to `short`, one value each time: \
                      not a positional, and not with `values` or `keywords`"
                .into(),
        );
    }
    if delimiter.is_some() && (count || !matches!(kind, Kind::Many(_)) || shape == Shape::Each) {
        return error("`delimiter` needs a `Vec<T>`, `Option<Vec<T>>`, `Vec<Vec<T>>` or `Vec<(bool, T)>` field to put the pieces in".into());
    }
    if matches!(shape, Shape::Grouped | Shape::Each) && (positional || subcommand) {
        return error("`Vec<Vec<T>>` and `Vec<Option<T>>` hold each occurrence of a flag: not a positional or a subcommand".into());
    }
    if shape == Shape::Each
        && (default_missing.is_some() || values != 1 || values_max.is_some() || plus.is_some())
    {
        return error(
            "`Vec<Option<T>>` takes one value or none each time: not with `default_missing`, \
                      `values` or `plus`"
                .into(),
        );
    }
    if shape == Shape::MaybeValue
        && (positional || subcommand || plus.is_some() || default_missing.is_some())
    {
        return error(
            "`Option<Option<T>>` is a flag whose value may be left out: \
                      not a positional or a subcommand, and not with `plus` or `default_missing`"
                .into(),
        );
    }
    if default_missing.is_some()
        && (positional || subcommand || matches!(kind, Kind::Switch | Kind::Count(_)))
    {
        return error("`default_missing` is for flags that take a value".into());
    }
    if (hyphen_values || require_equals)
        && (positional || subcommand || matches!(kind, Kind::Switch | Kind::Count(_)))
    {
        return error(
            "`allow_hyphen_values` and `require_equals` are for flags that take a value".into(),
        );
    }
    if detached_only
        && (require_equals
            || (short.is_none() && plus.is_none())
            || positional
            || subcommand
            || matches!(kind, Kind::Switch | Kind::Count(_)))
    {
        return error("`detached_only` is for a `-x` or `+x` flag that takes a value, not with `require_equals`".into());
    }
    if negative_numbers && (subcommand || matches!(kind, Kind::Switch | Kind::Count(_))) {
        return error("`allow_negative_numbers` is for fields that take a value".into());
    }
    let tristate = plus.is_some()
        && plus == short
        && shape == Shape::Plain
        && matches!(&kind, Kind::Optional(ty) | Kind::Many(ty) if is_bool(ty));
    if plus.is_some()
        && (positional || subcommand || !tristate && matches!(kind, Kind::Switch | Kind::Count(_)))
    {
        return error("`plus` is for a flag taking a value, or an `Option<bool>` or `Vec<bool>` with the same `short` letter".into());
    }
    if tristate
        && (delimiter.is_some() || values != 1 || values_max.is_some() || parse_with.is_some())
    {
        return error(
            "a `+x` tri-state takes no value: not with `delimiter`, `values` or `parse_with`"
                .into(),
        );
    }
    if parse_with.is_some()
        && (subcommand || from_str || keywords || matches!(kind, Kind::Switch | Kind::Count(_)))
    {
        return error("`parse_with` is for a field that takes a value: not a switch, a count or a subcommand, \
                      and not with `from_str` or `keywords`"
            .into());
    }
    if keywords
        && (positional
            || subcommand
            || !matches!(kind, Kind::Required(_))
            || env.is_some()
            || !defaults.is_empty()
            || default_missing.is_some()
            || choices.is_some()
            || delimiter.is_some())
    {
        return error(
            "`keywords` is for a flag whose type derives `Args`, without `env`, `default`, \
                      `default_missing`, `choices` or `delimiter`"
                .into(),
        );
    }
    if stop_flags && !positional {
        return error("`stop_flags` is for positional fields".into());
    }
    if double_dash.is_some() && !positional {
        return error("`double_dash` is for positional fields".into());
    }
    if !value_names.is_empty() {
        if value_names.len() < 2 || value_name.is_some() {
            return error(
                "`value_names` names two values or more, in place of `value_name`".into(),
            );
        }
        if values_max.is_some() || values != 1 && values != value_names.len() {
            return error("`value_names` names each of the `values = N` a flag takes".into());
        }
        values = value_names.len();
    }
    if (values > 1 || values_max.is_some())
        && (positional
            || subcommand
            || !matches!(kind, Kind::Many(_))
            || delimiter.is_some()
            || default_missing.is_some())
    {
        return error(
            "`values` is for a `Vec<T>` flag, without `delimiter` or `default_missing`".into(),
        );
    }
    if values_max.is_some() && require_equals {
        return error("a range of `values` takes detached words: not with `require_equals`".into());
    }
    if value_terminator.is_some() && values_max.is_none() {
        return error("`value_terminator` ends a range of `values` (`values = 1..`)".into());
    }
    let valueless = matches!(kind, Kind::Switch | Kind::Count(_)) && negate.is_none();
    if default_fn.is_some() && (!defaults.is_empty() || subcommand || keywords || valueless) {
        return error(
            "`default_fn` is for a field that takes a value, or `negate`, without `default`".into(),
        );
    }
    if default_from.is_some()
        && (!defaults.is_empty() || default_fn.is_some() || subcommand || keywords || tristate)
    {
        return error("`default_from` is for a field that takes a value, a switch or a count, without `default` or `default_fn`".into());
    }
    if display_order.is_some() && positional {
        return error(
            "`display_order` is for a flag: positionals are listed in the order they are taken"
                .into(),
        );
    }
    if default_note.is_some() && default_fn.is_none() && default_from.is_none() {
        return error("`default_note` describes a `default_fn` or a `default_from`".into());
    }
    if !default_ifs.is_empty() && (subcommand || keywords || matches!(kind, Kind::Count(_))) {
        return error("`default_if` is for a switch or a field that takes a value".into());
    }
    if let (Kind::Switch, Some((.., value))) =
        (&kind, default_ifs.iter().find(|d| !is_bool_word(&d.2)))
    {
        return error(format!(
            "a switch's `default_if` value is `true` or `false`, not `{value}`"
        ));
    }
    if two_dashes
        && (long.is_none() && alias.is_empty() && visible.is_empty() || positional || subcommand)
    {
        return error("`two_dashes` is for flags with a long name".into());
    }
    if prefix
        && (short.is_none_or(|c| !c.is_ascii())
            || positional
            || subcommand
            || matches!(kind, Kind::Switch | Kind::Count(_)))
    {
        return error("`prefix` is for a value-taking flag with an ASCII `short` letter".into());
    }
    let flag_value_name =
        (!positional && !subcommand && !matches!(kind, Kind::Switch | Kind::Count(_)))
            .then(|| value_name.clone().unwrap_or_else(|| bare.to_uppercase()));
    let role = if subcommand {
        if positional
            || count
            || global
            || short.is_some()
            || long.is_some()
            || !alias.is_empty()
            || !visible.is_empty()
        {
            return error("a subcommand field takes no other `arg` options".into());
        }
        if !matches!(kind, Kind::Optional(_) | Kind::Required(_)) {
            return error("a subcommand field is `E` or `Option<E>`".into());
        }
        Role::Subcommand
    } else if positional {
        if short.is_some() || long.is_some() || global || !alias.is_empty() || !visible.is_empty() {
            return error(
                "a positional field has no `short`, `long`, `alias`, `visible_alias` or `global`"
                    .into(),
            );
        }
        if matches!(kind, Kind::Switch | Kind::Count(_)) {
            return error("a positional field cannot be `bool` or `count`".into());
        }
        Role::Positional {
            double_dash: double_dash.unwrap_or(DoubleDash::Optional),
            name: value_name.clone().unwrap_or_else(|| bare.to_uppercase()),
        }
    } else {
        if short.is_none() && long.is_none() && plus.is_none() {
            long = Some(bare.replace('_', "-"));
        }
        let mut seen_longs = Vec::new();
        for l in long.iter().chain(&alias).chain(&visible) {
            if l.is_empty() || l.starts_with('-') || l.contains('=') {
                return error(format!("`{l}` is not a usable long name"));
            }
            if seen_longs.contains(&l.as_str()) {
                return error(format!("`{l}` is already a name of this field"));
            }
            seen_longs.push(l);
        }
        if let Some(c) = short {
            if c == '-' || c == '=' {
                return error(format!("`{c}` is not a usable short name"));
            }
        }
        Role::Flag {
            short,
            long,
            aliases: alias,
            global,
        }
    };

    if choices.is_some()
        && (matches!(kind, Kind::Switch | Kind::Count(_)) || matches!(role, Role::Subcommand))
    {
        return error("`choices` needs a field that takes a value".into());
    }
    if (env.is_some() || !defaults.is_empty()) && matches!(role, Role::Subcommand) {
        return error("a subcommand field takes no `env` or `default`".into());
    }
    let negate = match negate {
        None => None,
        Some(_) if !matches!(kind, Kind::Switch) || !matches!(role, Role::Flag { .. }) => {
            return error("`negate` is for `bool` flags".into());
        }
        Some(Some(name)) => Some(name),
        Some(None) => match &role {
            Role::Flag { long: Some(l), .. } => Some(format!("no-{l}")),
            _ => return error("`negate` without a name needs a `long` to prefix".into()),
        },
    };
    if let Some(no) = &negate {
        if no.is_empty() || no.starts_with('-') || no.contains('=') {
            return error(format!("`{no}` is not a usable long name"));
        }
    }
    if defaults.len() > 1 && !matches!(kind, Kind::Many(_)) {
        return error("`default` is given once, except on a `Vec`".into());
    }
    match (defaults.first(), &negate) {
        (Some(d), Some(_)) if d != "true" && d != "false" => {
            return error("a negatable flag's `default` is \"true\" or \"false\"".into());
        }
        (Some(_), None) if matches!(kind, Kind::Switch | Kind::Count(_)) => {
            return error("`default` needs a field that takes a value, or `negate`".into());
        }
        _ => {}
    }
    if (hint.is_some() || complete.is_some())
        && (matches!(kind, Kind::Switch | Kind::Count(_))
            || !matches!(role, Role::Flag { .. } | Role::Positional { .. }))
    {
        return error("`hint` and `complete` are for a field that takes a value".into());
    }
    if hint.is_some() && complete.is_some() {
        return error("`complete` answers alone: `hint` beside it would never be asked".into());
    }
    if bool_value
        && (!matches!(kind, Kind::Switch)
            || tristate
            || !matches!(&role, Role::Flag { long: Some(_), .. }))
    {
        return error("`bool_value` is for a `bool` flag with a long name".into());
    }
    let (flag_value_name, require_equals, choices) = if bool_value {
        let name = value_name.clone().unwrap_or_else(|| "BOOL".to_owned());
        (
            Some(name),
            true,
            Some(vec!["true".to_owned(), "false".to_owned()]),
        )
    } else {
        (flag_value_name, require_equals, choices)
    };
    if override_self.is_some()
        && (!matches!(role, Role::Flag { .. })
            || keywords
            || tristate
            || !matches!(kind, Kind::Switch | Kind::Optional(_) | Kind::Required(_)))
    {
        return error("`override_self` is for a flag that holds one value, or a switch".into());
    }
    if short.is_none() && !short_aliases.is_empty() {
        return error("`short_alias` is another letter beside a `short`, which this lacks".into());
    }
    let spec = spec_name(&f.attrs)?;
    if spec.is_some() && matches!(kind, Kind::Switch | Kind::Count(_)) {
        return error("`spec` names the type of a field's value, and this field has none".into());
    }
    if help_expr.is_some() && (long_help.is_some() || long_help_expr.is_some()) {
        return error(
            "`help = …` with a constant is the long help too: `long_help` beside it is unused"
                .into(),
        );
    }
    if choices_open && bool_value {
        return error(
            "`choices_strict = false` is not for `bool_value`, whose values are `true` and `false`"
                .into(),
        );
    }
    if choices_open && choices.is_none() {
        return error("`choices_strict = false` is for a value with `choices`".into());
    }
    if hide_choices && choices.is_none() && matches!(kind, Kind::Switch | Kind::Count(_)) {
        return error("`hide_choices` is for a value with choices".into());
    }
    if env.is_none() && !env_fallback.is_empty() {
        env = Some(env_fallback.remove(0));
    }
    if env.is_none() && !deprecated_env.is_empty() {
        return error(
            "`deprecated_env` names the old names of `env`, which this field has none of".into(),
        );
    }
    if deprecation.is_some() && matches!(role, Role::Subcommand) {
        return error("`deprecated` is for a flag, a positional or a subcommand variant".into());
    }
    Ok(Field {
        ident,
        ty: f.ty.clone(),
        ty_tokens: type_tokens(&f.ty),
        spec,
        kind,
        role,
        delimiter,
        choices,
        choice_help,
        hide_choices,
        choices_open,
        help_expr,
        long_help_expr,
        deprecation,
        env_fallback,
        deprecated_env,
        env,
        defaults,
        conflicts,
        overrides,
        override_self,
        requires,
        required,
        required_unless,
        required_unless_all,
        required_ifs,
        required_if_all,
        requires_ifs,
        exclusive,
        group,
        default_missing,
        long_help: long_help.or_else(|| help.clone()).unwrap_or(doc_long_help),
        help: help.unwrap_or(doc_help),
        heading,
        surface,
        available_if,
        hide,
        value_name: if tristate { None } else { flag_value_name },
        hint,
        complete,
        admonitions,
        hide_default_value,
        hide_env,
        display_order,
        from_str,
        parse_with,
        effect,
        negative_numbers,
        hyphen_values,
        require_equals,
        keep_equals,
        detached_only,
        negate,
        two_dashes,
        values,
        values_max,
        value_terminator,
        default_fn,
        default_from,
        default_note,
        default_ifs,
        stop_flags,
        plus,
        tristate,
        shape,
        bool_value,
        keywords,
        short_aliases,
        visible_aliases: visible,
        value_names,
        prefix,
    })
}

// ---- relationships between fields -----------------------------------------

#[derive(Clone)]
enum Cross {
    Long(String),
    Short(char),
}

fn cross(selector: &str) -> Option<Cross> {
    if let Some(long) = selector.strip_prefix("--") {
        (!long.is_empty()).then(|| Cross::Long(long.to_owned()))
    } else {
        let mut short = selector.strip_prefix('-')?.chars();
        match (short.next(), short.next()) {
            (Some(c), None) => Some(Cross::Short(c)),
            _ => None,
        }
    }
}

fn cross_tokens(selector: &Cross) -> (TokenStream2, TokenStream2) {
    match selector {
        Cross::Long(long) => {
            let long = lit_str(long);
            (quote!(::core::option::Option::Some(#long)), quote!(None))
        }
        Cross::Short(short) => {
            let short = lit_char(*short);
            (quote!(None), quote!(::core::option::Option::Some(#short)))
        }
    }
}

fn cross_query(flattens: &[(Ident, Type)]) -> TokenStream2 {
    let children = flattens.iter().map(|(ident, ty)| {
        let slot = format_ident!("__flat_{}", ident);
        quote! {
            let __child = <#ty as __wa::Flatten>::supplied(&#slot, __long, __short);
            if __cross.name.is_empty() {
                __cross.name = __child.name;
            }
            __cross.given |= __child.given;
            __cross.satisfied |= __child.satisfied;
        }
    });
    quote! {
        let mut __cross: __wa::Supplied = ::core::default::Default::default();
        #(#children)*
    }
}

fn flatten_supplied(
    fields: &[Field],
    flattens: &[(Ident, Type)],
    slots_name: &Ident,
    rules: &Rules,
) -> TokenStream2 {
    let names = fields.iter().map(|f| slot(&f.ident));
    let flat_names = flattens
        .iter()
        .map(|(ident, _)| format_ident!("__flat_{}", ident));
    let displaced_names: Vec<_> = fields
        .iter()
        .filter(|f| rules.is_displaced(fields, f))
        .map(|f| displaced_flag(&f.ident))
        .collect();
    let checks = fields
        .iter()
        .filter(|f| matches!(f.role, Role::Flag { .. }))
        .filter_map(|f| {
            let longs: Vec<_> = f.every_long().into_iter().map(|l| lit_str(l)).collect();
            let shorts: Vec<_> = f.shorts().into_iter().map(lit_char).collect();
            let by_long = (!longs.is_empty())
                .then(|| quote!(__long.is_some_and(|l: &str| matches!(l, #(#longs)|*))));
            let by_short = (!shorts.is_empty())
                .then(|| quote!(__short.is_some_and(|c: char| matches!(c, #(#shorts)|*))));
            let matches = match (by_long, by_short) {
                (Some(a), Some(b)) => quote!(#a || #b),
                (Some(a), None) => a,
                (None, Some(b)) => b,
                (None, None) => return None,
            };
            let has = f.has_ref();
            let envs: Vec<_> = f
                .env
                .iter()
                .chain(&f.env_fallback)
                .chain(&f.deprecated_env)
                .map(|name| lit_str(name))
                .collect();
            let from_env = (!envs.is_empty()).then(|| {
                let switch = matches!(f.kind, Kind::Switch);
                let steps = envs.iter().map(|name| {
                    let closure = if switch {
                        quote!(|__value| __wa::env::truthy(&__value))
                    } else {
                        quote!(|_| true)
                    };
                    quote!(.or_else(|| __wa::env::var(#name).map(#closure)))
                });
                let env = quote!(::core::option::Option::<bool>::None #(#steps)* .unwrap_or(false));
                if rules.is_displaced(fields, f) {
                    let displaced = displaced_flag(&f.ident);
                    quote!((#env && !#displaced))
                } else {
                    env
                }
            });
            let given = match from_env {
                Some(env) => quote!((#has) || #env),
                None => quote!(#has),
            };
            let default =
                !f.defaults.is_empty() || f.default_fn.is_some() || f.default_from.is_some();
            let name = lit_str(&f.display());
            Some(quote! {
                if #matches {
                    let __given = #given;
                    return __wa::Supplied {
                        given: __given,
                        satisfied: __given || #default,
                        name: #name,
                    };
                }
            })
        });
    let nested = flattens.iter().map(|(ident, ty)| {
        let slot = format_ident!("__flat_{}", ident);
        quote! {
            let child = <#ty as __wa::Flatten>::supplied(&#slot, __long, __short);
            if child.given || child.satisfied {
                return child;
            }
        }
    });
    quote! {
        fn supplied(
            __slots: &Self::Slots,
            __long: Option<&str>,
            __short: Option<char>,
        ) -> ::winnow_args::__private::Supplied {
            use ::winnow_args::__private as __wa;
            let #slots_name {
                #(#names,)*
                #(#flat_names,)*
                #(#displaced_names,)*
                ..
            } = __slots;
            #(#checks)*
            #(#nested)*
            __wa::Supplied::default()
        }
    }
}

#[derive(Clone)]
enum Need {
    Field(usize),
    Group(usize),
    Flattened(Cross),
}

type Condition = (usize, Option<String>);

struct Rules {
    conflicts: Vec<(usize, usize, Option<String>)>,
    beats: Vec<Vec<usize>>,
    requires: Vec<(usize, Need, Option<String>)>,
    cross_conflicts: Vec<(usize, Cross, Option<String>)>,
    required_unless: Vec<(usize, Vec<usize>)>,
    required_unless_all: Vec<(usize, Vec<usize>)>,
    required_ifs: Vec<(usize, usize, Option<String>)>,
    required_if_all: Vec<(usize, Vec<Condition>)>,
    requires_ifs: Vec<(usize, String, usize)>,
    exclusives: Vec<usize>,
    members: Vec<Vec<usize>>,
    default_ifs: Vec<(usize, usize, Option<String>, String)>,
}

impl Rules {
    fn new(fields: &[Field], groups: &[Group], flattens: &[(Ident, Type)]) -> Result<Self> {
        let resolve = |from: &Field, selector: &str| -> Result<usize> {
            fields
                .iter()
                .position(
                    |f| match (selector.strip_prefix("--"), selector.strip_prefix('-')) {
                        (Some(long), _) => f.every_long().contains(&long),
                        (None, Some(short)) => {
                            let mut chars = short.chars();
                            chars
                                .next()
                                .is_some_and(|c| chars.next().is_none() && f.shorts().contains(&c))
                        }
                        (None, None) => {
                            matches!(&f.role, Role::Positional { name, .. } if name == selector)
                                || f.ident == selector
                        }
                    },
                )
                .ok_or_else(|| {
                    let negated = selector
                        .strip_prefix("--")
                        .and_then(|long| fields.iter().find(|f| f.negate.as_deref() == Some(long)));
                    let message = match negated {
                        Some(f) => format!(
                            "`{selector}` is the negation of `{}`: name that flag instead",
                            f.display()
                        ),
                        None => format!("`{selector}` names no flag or positional of this struct"),
                    };
                    err(from.ident.span(), message)
                })
        };
        let flattened = |selector: &str| -> Option<Cross> {
            if flattens.is_empty() {
                return None;
            }
            if selector
                .strip_prefix("--")
                .is_some_and(|long| fields.iter().any(|f| f.negate.as_deref() == Some(long)))
            {
                return None;
            }
            cross(selector)
        };
        let mut rules = Rules {
            conflicts: Vec::new(),
            beats: vec![Vec::new(); fields.len()],
            requires: Vec::new(),
            cross_conflicts: Vec::new(),
            required_unless: Vec::new(),
            required_unless_all: Vec::new(),
            required_ifs: Vec::new(),
            required_if_all: Vec::new(),
            requires_ifs: Vec::new(),
            exclusives: Vec::new(),
            members: vec![Vec::new(); groups.len()],
            default_ifs: Vec::new(),
        };
        for (i, f) in fields.iter().enumerate() {
            for (selector, message) in &f.conflicts {
                match resolve(f, selector) {
                    Ok(j) => {
                        let same =
                            |&(a, b, _): &(usize, usize, _)| (a, b) == (i, j) || (a, b) == (j, i);
                        match rules.conflicts.iter_mut().find(|pair| same(pair)) {
                            Some(pair) if message.is_some() && pair.2.is_none() => {
                                *pair = (i, j, message.clone());
                            }
                            Some(_) => {}
                            None if message.is_some() => {
                                rules.conflicts.push((i, j, message.clone()))
                            }
                            None => rules.conflicts.push((i.min(j), i.max(j), None)),
                        }
                    }
                    Err(error) => match flattened(selector) {
                        Some(cross) => rules.cross_conflicts.push((i, cross, message.clone())),
                        None => return Err(error),
                    },
                }
            }
            for selector in &f.overrides {
                let j = resolve(f, selector)?;
                if !rules.beats[i].contains(&j) {
                    rules.beats[i].push(j);
                }
                if !rules.beats[j].contains(&i) {
                    rules.beats[j].push(i);
                }
            }
            for (selector, message) in &f.requires {
                let need = match resolve(f, selector) {
                    Ok(j) => Need::Field(j),
                    Err(error) => match groups.iter().position(|g| &g.name == selector) {
                        Some(g) => Need::Group(g),
                        None if !selector.starts_with('-') => {
                            return Err(err(
                                f.ident.span(),
                                format!(
                                "`{selector}` names no field, positional or group of this struct"
                            ),
                            ));
                        }
                        None => match flattened(selector) {
                            Some(cross) => Need::Flattened(cross),
                            None => return Err(error),
                        },
                    },
                };
                rules.requires.push((i, need, message.clone()));
            }
            let other_than_self = |selector: &str| {
                let other = resolve(f, selector)?;
                if other == i {
                    return Err(err(
                        f.ident.span(),
                        format!("`{selector}` is this field: name another one"),
                    ));
                }
                Ok(other)
            };
            let condition = |selector: &str, equals: &Option<String>, instead: &str| {
                let other = other_than_self(selector)?;
                let comparable = match &fields[other].kind {
                    Kind::Count(_) => false,
                    Kind::Switch => equals.as_deref().is_none_or(is_bool_word),
                    _ => !fields[other].keywords,
                };
                if equals.is_some() && !comparable {
                    return Err(err(
                        f.ident.span(),
                        format!("`{selector}` has no value to compare: use `{instead}`"),
                    ));
                }
                Ok(other)
            };
            for (selector, equals, value) in &f.default_ifs {
                let instead = format!("default_if(\"{selector}\", \"…\")");
                let other = condition(selector, equals, &instead)?;
                rules
                    .default_ifs
                    .push((i, other, equals.clone(), value.clone()));
            }
            for (selector, equals) in &f.required_ifs {
                let instead = format!("required_if(\"{selector}\")");
                let other = condition(selector, equals, &instead)?;
                rules.required_ifs.push((i, other, equals.clone()));
            }
            if !f.required_if_all.is_empty() {
                let mut all = Vec::new();
                for (selector, equals) in &f.required_if_all {
                    let instead = format!("required_if_all(\"{selector}\")");
                    all.push((condition(selector, equals, &instead)?, equals.clone()));
                }
                rules.required_if_all.push((i, all));
            }
            for (equals, selector) in &f.requires_ifs {
                let target = other_than_self(selector)?;
                let comparable = match &f.kind {
                    Kind::Count(_) => false,
                    Kind::Switch => is_bool_word(equals),
                    _ => !f.keywords,
                };
                if !comparable {
                    let message = match &f.kind {
                        Kind::Switch => {
                            format!("a switch's value is `true` or `false`, not `{equals}`")
                        }
                        _ => format!(
                            "this field has no value to compare: use `requires = \"{selector}\"`"
                        ),
                    };
                    return Err(err(f.ident.span(), message));
                }
                rules.requires_ifs.push((i, equals.clone(), target));
            }
            if f.exclusive {
                rules.exclusives.push(i);
            }
            if !f.required_unless_all.is_empty() {
                let others = f
                    .required_unless_all
                    .iter()
                    .map(|s| other_than_self(s))
                    .collect::<Result<_>>()?;
                rules.required_unless_all.push((i, others));
            }
            if !f.required_unless.is_empty() {
                let others = f
                    .required_unless
                    .iter()
                    .map(|s| other_than_self(s))
                    .collect::<Result<_>>()?;
                rules.required_unless.push((i, others));
            }
            if let Some(group) = &f.group {
                let g = groups
                    .iter()
                    .position(|g| &g.name == group)
                    .ok_or_else(|| {
                        err(
                            f.ident.span(),
                            format!("no `#[arg(group(\"{group}\"))]` on the struct"),
                        )
                    })?;
                rules.members[g].push(i);
            }
        }
        for (i, need, _) in &rules.requires {
            if let Need::Group(g) = need {
                if rules.members[*g].is_empty() {
                    return Err(err(
                        fields[*i].ident.span(),
                        format!("group `{}` has no member", groups[*g].name),
                    ));
                }
            }
        }
        if let Some((g, _)) = groups
            .iter()
            .zip(&rules.members)
            .find(|(g, members)| g.required && members.is_empty())
        {
            return Err(err(
                Span::call_site(),
                format!("group `{}` is required, but no field is in it", g.name),
            ));
        }
        Ok(rules)
    }

    fn is_displaced(&self, fields: &[Field], f: &Field) -> bool {
        !self.beats[index_of(fields, f)].is_empty()
    }

    fn displaced_slots(&self, fields: &[Field]) -> Vec<TokenStream2> {
        fields
            .iter()
            .enumerate()
            .filter(|(i, _)| !self.beats[*i].is_empty())
            .map(|(_, f)| {
                let displaced = displaced_flag(&f.ident);
                quote!(let mut #displaced = false;)
            })
            .collect()
    }

    fn displace(&self, fields: &[Field], f: &Field) -> TokenStream2 {
        let i = index_of(fields, f);
        if self.beats[i].is_empty() {
            return quote!();
        }
        let standing = displaced_flag(&f.ident);
        let clears = self.beats[i].iter().map(|&j| {
            let other = &fields[j];
            let slot = slot(&other.ident);
            let displaced = displaced_flag(&other.ident);
            let clear = match &other.kind {
                _ if other.keywords => quote!(#slot.clear();),
                Kind::Switch if other.negate.is_some() => {
                    quote!(#slot = ::core::option::Option::None;)
                }
                Kind::Switch => quote!(#slot = false;),
                Kind::Count(_) => quote!(#slot = 0;),
                Kind::Optional(_) | Kind::Required(_) => {
                    quote!(#slot = ::core::option::Option::None;)
                }
                Kind::Many(_) => other.clear(),
            };
            quote!(#clear #displaced = true;)
        });
        quote!(#standing = false; #(#clears)*)
    }

    fn exclusive(
        &self,
        fields: &[Field],
        groups: &[Group],
        flattens: &[(Ident, Type)],
    ) -> TokenStream2 {
        let pairs = self.conflicts.iter().map(|(a, b, message)| {
            let (fa, fb) = (&fields[*a], &fields[*b]);
            let (has_a, has_b) = (fa.has(), fb.has());
            let (name_a, name_b) = (lit_str(&fa.display()), lit_str(&fb.display()));
            let error = worded(
                quote!(__wa::Error::conflict(__input.offset(), #name_a, #name_b)),
                message.as_deref(),
            );
            quote! {
                if #has_a && #has_b {
                    return ::core::result::Result::Err(#error);
                }
            }
        });
        let at_most_one = groups.iter().zip(&self.members).filter(|(g, _)| !g.multiple).map(|(g, members)| {
            let checks = members.iter().map(|&m| {
                let has = fields[m].has();
                let name = lit_str(&fields[m].display());
                let error = worded(
                    quote!(__wa::Error::conflict(__input.offset(), __first, #name)),
                    g.message.as_deref(),
                );
                quote! {
                    if #has {
                        if let ::core::option::Option::Some(__first) = __first {
                            return ::core::result::Result::Err(#error);
                        }
                        __first = ::core::option::Option::Some(#name);
                    }
                }
            });
            quote! {{
                let mut __first: ::core::option::Option<&'static str> = ::core::option::Option::None;
                #(#checks)*
            }}
        });
        let cross = self.cross_conflicts.iter().map(|(i, selector, message)| {
            let f = &fields[*i];
            let has = f.has();
            let name = lit_str(&f.display());
            let (long, short) = cross_tokens(selector);
            let query = cross_query(flattens);
            let error = worded(
                quote!(__wa::Error::conflict(__input.offset(), #name, __cross.name)),
                message.as_deref(),
            );
            quote! {{
                let (__long, __short) = (#long, #short);
                #query
                if #has && __cross.given {
                    return ::core::result::Result::Err(#error);
                }
            }}
        });
        quote!(#(#pairs)* #(#cross)* #(#at_most_one)*)
    }

    fn default_ifs(&self, fields: &[Field]) -> TokenStream2 {
        let (mut conditions, mut fills) = (Vec::new(), Vec::new());
        for (n, (_, other, equals)) in self.required_ifs.iter().enumerate() {
            let holds = format_ident!("__required_if_{n}");
            let condition_tokens = condition(&fields[*other], equals.as_deref());
            conditions.push(quote!(let #holds = #condition_tokens;));
        }
        for (n, (_, all)) in self.required_if_all.iter().enumerate() {
            let holds = format_ident!("__required_if_all_{n}");
            let each = all
                .iter()
                .map(|(other, equals)| condition(&fields[*other], equals.as_deref()));
            conditions.push(quote!(let #holds = #(#each)&&*;));
        }
        for (n, (field, equals, _)) in self.requires_ifs.iter().enumerate() {
            let holds = format_ident!("__requires_if_{n}");
            let condition_tokens = condition(&fields[*field], Some(equals));
            conditions.push(quote!(let #holds = #condition_tokens;));
        }
        for &i in &self.exclusives {
            let (has, name) = (fields[i].has(), lit_str(&fields[i].display()));
            let others = fields
                .iter()
                .enumerate()
                .filter(|&(j, _)| j != i)
                .map(|(_, other)| {
                    let (other_has, other_name) = (other.has(), lit_str(&other.display()));
                    quote! {
                        if #other_has {
                            return ::core::result::Result::Err(
                                __wa::Error::conflict(__input.offset(), #name, #other_name),
                            );
                        }
                    }
                });
            conditions.push(quote!(if #has { #(#others)* }));
        }
        for (n, (field, other, equals, value)) in self.default_ifs.iter().enumerate() {
            let f = &fields[*field];
            let holds = format_ident!("__default_if_{n}");
            let condition_tokens = condition(&fields[*other], equals.as_deref());
            conditions.push(quote!(let #holds = #condition_tokens;));
            let unset = f.unset(self.is_displaced(fields, f));
            let slot = slot(&f.ident);
            let fill = match &f.kind {
                Kind::Switch => {
                    let value = value == "true";
                    match f.negate {
                        Some(_) => quote!(#slot = ::core::option::Option::Some(#value);),
                        None => quote!(#slot = #value;),
                    }
                }
                _ => {
                    let bytes = lit_bytes(value);
                    f.assign(quote!(__wa::BStr::new(#bytes)), &f.display())
                }
            };
            fills.push(quote!(if #holds && #unset { #fill }));
        }
        quote!(#(#conditions)* #(#fills)*)
    }

    fn supplied(&self, fields: &[Field]) -> TokenStream2 {
        let mut seen = Vec::new();
        let snapshots = self.requires.iter().filter_map(|&(i, _, _)| {
            if seen.contains(&i) {
                return None;
            }
            seen.push(i);
            let supplied = format_ident!("__supplied_{}", fields[i].ident);
            let has = fields[i].has();
            Some(quote!(let #supplied = #has;))
        });
        quote!(#(#snapshots)*)
    }

    fn required(
        &self,
        fields: &[Field],
        groups: &[Group],
        flattens: &[(Ident, Type)],
        negated: Option<&TokenStream2>,
    ) -> TokenStream2 {
        let unless_negated = |checks: TokenStream2| match negated {
            Some(negated) => quote!(if #negated { #checks }),
            None => checks,
        };
        let missing = |f: &Field| {
            let name = lit_str(&f.display());
            match f.role {
                Role::Positional { .. } => {
                    quote!(__wa::Error::missing_argument(__input.offset(), #name))
                }
                _ => quote!(__wa::Error::missing_required(__input.offset(), #name)),
            }
        };
        let displaced = |f: &Field| {
            self.is_displaced(fields, f).then(|| {
                let flag = displaced_flag(&f.ident);
                quote!(&& !#flag)
            })
        };
        let conditional = |i: usize| {
            let mut unless = self.required_unless.iter().chain(&self.required_unless_all);
            unless.any(|(j, _)| *j == i)
        };
        let built = |i: usize, f: &Field| {
            matches!(f.kind, Kind::Required(_))
                && !f.keywords
                && !matches!(f.role, Role::Subcommand)
                && !conditional(i)
        };
        let plain = fields
            .iter()
            .enumerate()
            .filter(|&(i, f)| f.required || built(i, f))
            .map(|(_, f)| {
                let (has, displaced) = (f.has(), displaced(f));
                let error = missing(f);
                quote!(if !#has #displaced { __wa::missing(&mut __missing, #error); })
            });
        let unless = self.required_unless.iter().map(|(i, others)| {
            let (has, displaced) = (fields[*i].has(), displaced(&fields[*i]));
            let others = others.iter().map(|&j| fields[j].has());
            let error = missing(&fields[*i]);
            quote! {
                if !#has #displaced #(&& !#others)* {
                    __wa::missing(&mut __missing, #error);
                }
            }
        });
        let one_of = groups
            .iter()
            .zip(&self.members)
            .filter(|(g, _)| g.required)
            .map(|(g, members)| {
                let group = lit_str(&g.name);
                let has = members.iter().map(|&m| fields[m].has());
                let names = members.iter().map(|&m| lit_str(&fields[m].display()));
                let error = worded(
                    quote!(__wa::Error::missing_one_of(__input.offset(), #group, &[#(#names),*])),
                    g.message.as_deref(),
                );
                quote! {
                    if #(!#has)&&* {
                        return ::core::result::Result::Err(#error);
                    }
                }
            });
        let requires = self.requires.iter().map(|(i, need, message)| {
            let supplied = format_ident!("__supplied_{}", fields[*i].ident);
            let by = lit_str(&fields[*i].display());
            match need {
                Need::Field(j) => {
                    let target = lit_str(&fields[*j].display());
                    let error = worded(
                        quote!(__wa::Error::required_by(__input.offset(), #target, #by)),
                        message.as_deref(),
                    );
                    let satisfied = fields[*j].has();
                    quote! {
                        if #supplied && !(#satisfied) {
                            return ::core::result::Result::Err(#error);
                        }
                    }
                }
                Need::Group(g) => {
                    let members = &self.members[*g];
                    let has = members.iter().map(|&m| fields[m].has());
                    let names = members.iter().map(|&m| lit_str(&fields[m].display()));
                    let group = lit_str(&groups[*g].name);
                    let error = worded(
                        quote!(__wa::Error::one_of_required_by(
                            __input.offset(),
                            #group,
                            &[#(#names),*],
                            #by,
                        )),
                        message.as_deref(),
                    );
                    quote! {
                        if #supplied && !(#(#has)||*) {
                            return ::core::result::Result::Err(#error);
                        }
                    }
                }
                Need::Flattened(selector) => {
                    let (long, short) = cross_tokens(selector);
                    let query = cross_query(flattens);
                    let error = worded(
                        quote!(__wa::Error::required_by(__input.offset(), __cross.name, #by)),
                        message.as_deref(),
                    );
                    quote! {{
                        let (__long, __short) = (#long, #short);
                        #query
                        if #supplied && !__cross.satisfied {
                            return ::core::result::Result::Err(#error);
                        }
                    }}
                }
            }
        });
        let unless_all = self.required_unless_all.iter().map(|(i, others)| {
            let (has, displaced) = (fields[*i].has(), displaced(&fields[*i]));
            let others = others.iter().map(|&j| fields[j].has());
            let error = missing(&fields[*i]);
            quote! {
                if !#has #displaced && !(#(#others)&&*) {
                    __wa::missing(&mut __missing, #error);
                }
            }
        });
        let missing: Vec<TokenStream2> = plain.chain(unless).chain(unless_all).collect();
        let missing = (!missing.is_empty()).then(|| {
            unless_negated(quote! {
                let mut __missing = ::core::option::Option::None;
                #(#missing)*
                if let ::core::option::Option::Some(__error) = __missing {
                    return ::core::result::Result::Err(__error);
                }
            })
        });
        let required_ifs = self
            .required_ifs
            .iter()
            .enumerate()
            .map(|(n, (i, j, equals))| {
                let holds = format_ident!("__required_if_{n}");
                let (has, displaced) = (fields[*i].has(), displaced(&fields[*i]));
                let target = lit_str(&fields[*i].display());
                let by = match equals {
                    Some(equals) => format!("{}={equals}", fields[*j].display()),
                    None => fields[*j].display(),
                };
                let by = lit_str(&by);
                quote! {
                    if #holds && !#has #displaced {
                        return ::core::result::Result::Err(
                            __wa::Error::required_by(__input.offset(), #target, #by),
                        );
                    }
                }
            });
        let required_if_all = self
            .required_if_all
            .iter()
            .enumerate()
            .map(|(n, (i, all))| {
                let holds = format_ident!("__required_if_all_{n}");
                let (has, displaced) = (fields[*i].has(), displaced(&fields[*i]));
                let target = lit_str(&fields[*i].display());
                let by: Vec<String> = all
                    .iter()
                    .map(|(j, equals)| match equals {
                        Some(equals) => format!("{}={equals}", fields[*j].display()),
                        None => fields[*j].display(),
                    })
                    .collect();
                let by = lit_str(&by.join(", "));
                quote! {
                    if #holds && !#has #displaced {
                        return ::core::result::Result::Err(
                            __wa::Error::required_by(__input.offset(), #target, #by),
                        );
                    }
                }
            });
        let requires_ifs = self
            .requires_ifs
            .iter()
            .enumerate()
            .map(|(n, (i, equals, j))| {
                let holds = format_ident!("__requires_if_{n}");
                let has = fields[*j].has();
                let target = lit_str(&fields[*j].display());
                let by = lit_str(&format!("{}={equals}", fields[*i].display()));
                quote! {
                    if #holds && !#has {
                        return ::core::result::Result::Err(
                            __wa::Error::required_by(__input.offset(), #target, #by),
                        );
                    }
                }
            });
        let required_ifs = unless_negated(quote!(#(#required_ifs)*));
        let required_if_all = unless_negated(quote!(#(#required_if_all)*));
        let one_of = unless_negated(quote!(#(#one_of)*));
        quote!(#missing #required_ifs #required_if_all #(#requires_ifs)* #one_of #(#requires)*)
    }
}

/// Conditions and computed defaults.
fn condition(other: &Field, equals: Option<&str>) -> TokenStream2 {
    let other_slot = slot(&other.ident);
    let is = |ty: &Type, equals: &str| {
        let literal = lit_bytes(equals);
        if let Some(parse) = &other.parse_with {
            return quote! {
                |__v| __wa::parse_with(__wa::BStr::new(#literal), #parse)
                    .is_ok_and(|__literal| __literal == *__v)
            };
        }
        let (ty, unwrap) = other.parsed(ty);
        quote! {
            |__v| <#ty as ::winnow_args::FromArg>::from_arg(__wa::BStr::new(#literal))
                .is_ok_and(|__literal| __literal #unwrap == *__v)
        }
    };
    match (equals, &other.kind) {
        (None, _) => other.has(),
        (Some(equals), Kind::Switch) => {
            let equals = equals == "true";
            match other.negate {
                Some(_) => quote!((#other_slot == ::core::option::Option::Some(#equals))),
                None => quote!((#other_slot == #equals)),
            }
        }
        (Some(equals), Kind::Optional(ty)) if other.shape == Shape::MaybeValue => {
            let is = is(ty, equals);
            quote!(#other_slot.as_ref().and_then(::core::option::Option::as_ref).is_some_and(#is))
        }
        (Some(equals), Kind::Optional(ty) | Kind::Required(ty)) => {
            let is = is(ty, equals);
            quote!(#other_slot.as_ref().is_some_and(#is))
        }
        (Some(equals), Kind::Many(ty)) if other.shape == Shape::Plain => {
            let is = is(ty, equals);
            quote!(#other_slot.iter().any(#is))
        }
        (Some(equals), Kind::Many(ty)) if other.shape == Shape::Signed => {
            let is = is(ty, equals);
            quote!(#other_slot.iter().map(|(_, __v)| __v).any(#is))
        }
        (Some(equals), Kind::Many(ty)) => {
            let is = is(ty, equals);
            quote!(#other_slot.iter().flatten().any(#is))
        }
        (Some(_), Kind::Count(_)) => unreachable!("refused when the rules were read"),
    }
}

fn default_froms(fields: &[Field], rules: &Rules, generic: bool) -> Result<TokenStream2> {
    let index = |f: &Field, name: &Ident| -> Result<usize> {
        let i = fields
            .iter()
            .position(|other| other.ident == *name)
            .ok_or_else(|| {
                err(
                    name.span(),
                    format!("`{name}` is not a field of this struct"),
                )
            })?;
        let other = &fields[i];
        if other.ident == f.ident {
            return Err(err(
                name.span(),
                "a default cannot be made from its own field",
            ));
        }
        if other.keywords || matches!(other.role, Role::Subcommand) {
            return Err(err(
                name.span(),
                format!("`{name}` is a subcommand or `keywords`: a default is made from values"),
            ));
        }
        Ok(i)
    };
    let mut order: Vec<usize> = Vec::new();
    let mut visiting: Vec<usize> = Vec::new();
    fn visit(
        i: usize,
        fields: &[Field],
        index: &dyn Fn(&Field, &Ident) -> Result<usize>,
        order: &mut Vec<usize>,
        visiting: &mut Vec<usize>,
    ) -> Result<()> {
        let Some((names, _)) = &fields[i].default_from else {
            return Ok(());
        };
        if order.contains(&i) {
            return Ok(());
        }
        if visiting.contains(&i) {
            return Err(err(
                fields[i].ident.span(),
                "these `default_from` fields are made from each other",
            ));
        }
        visiting.push(i);
        for name in names {
            visit(index(&fields[i], name)?, fields, index, order, visiting)?;
        }
        visiting.pop();
        order.push(i);
        Ok(())
    }
    for i in 0..fields.len() {
        visit(i, fields, &index, &mut order, &mut visiting)?;
    }
    let mut out = Vec::new();
    for i in order {
        let f = &fields[i];
        let (names, function) = f.default_from.as_ref().expect("in the order only with one");
        let args: Vec<Ident> = (0..names.len())
            .map(|n| format_ident!("__from_{n}"))
            .collect();
        let value = if generic {
            quote!((#function)(#(#args),*))
        } else {
            let mut taken = Vec::new();
            for name in names {
                taken.push(fields[index(f, name)?].given_type());
            }
            let made = f.made_type();
            quote!({
                fn __typed<__F: ::core::ops::FnOnce(#(&#taken),*) -> #made>(f: __F) -> __F {
                    f
                }
                __typed(#function)(#(#args),*)
            })
        };
        let mut body = f.set(value);
        for (name, arg) in names.iter().zip(&args).rev() {
            let other = &fields[index(f, name)?];
            let source = slot(&other.ident);
            body = match &other.kind {
                Kind::Required(_) => {
                    quote!(if let ::core::option::Option::Some(#arg) = #source.as_ref() { #body })
                }
                Kind::Switch if other.negate.is_some() => {
                    quote!({ let #arg = &#source.unwrap_or(false); #body })
                }
                _ => quote!({ let #arg = &#source; #body }),
            };
        }
        let unset = f.unset(rules.is_displaced(fields, f));
        out.push(quote!(if #unset { #body }));
    }
    Ok(quote!(#(#out)*))
}

fn in_help_order(fields: &[Field]) -> Vec<&Field> {
    let mut ordered: Vec<((usize, bool), &Field)> = fields
        .iter()
        .enumerate()
        .map(|(i, f)| ((f.display_order.unwrap_or(i), f.display_order.is_none()), f))
        .collect();
    ordered.sort_by_key(|&(key, _)| key);
    ordered.into_iter().map(|(_, f)| f).collect()
}

fn vec_field(f: Option<&SynField>, shape: &str) -> Result<Option<(Ident, Type)>> {
    let Some(f) = f else {
        return Ok(None);
    };
    let ty = last_segment(&f.ty)
        .filter(|s| s.ident == "Vec")
        .and_then(|s| inner(&s))
        .ok_or_else(|| err(f.ty.span(), shape.to_owned()))?;
    Ok(Some((f.ident.clone().expect("named field"), ty)))
}

fn subcommand_type(f: &Field) -> Type {
    match &f.kind {
        Kind::Optional(ty) | Kind::Required(ty) => ty.clone(),
        _ => unreachable!("rejected for subcommands in `field`"),
    }
}

fn spellings(f: &Field) -> Vec<&str> {
    let mut longs = f.every_long();
    longs.extend(f.negate.as_deref());
    longs
}

fn check_duplicates(fields: &[Field]) -> Result<()> {
    for (i, a) in fields.iter().enumerate() {
        for b in &fields[..i] {
            let theirs = b.shorts();
            let clash = a
                .shorts()
                .into_iter()
                .find(|c| theirs.contains(c))
                .map(|c| format!("-{c}"))
                .or_else(|| {
                    let longs = spellings(b);
                    spellings(a)
                        .into_iter()
                        .find(|l| longs.contains(l))
                        .map(|l| format!("--{l}"))
                });
            if let Some(name) = clash {
                return Err(err(
                    a.ident.span(),
                    format!("`{name}` is already used by `{}`", b.ident),
                ));
            }
        }
    }
    Ok(())
}

fn check_positional_order(positionals: &[&Field]) -> Result<()> {
    let rank = |f: &Field| match f.kind {
        Kind::Required(_) => 0,
        Kind::Optional(_) => 1,
        Kind::Many(_) | Kind::Switch | Kind::Count(_) => 2,
    };
    for pair in positionals.windows(2) {
        if rank(pair[1]) < rank(pair[0]) || rank(pair[0]) == 2 {
            return Err(err(
                pair[1].ident.span(),
                "positionals must be required, then optional, then one `Vec` last",
            ));
        }
    }
    Ok(())
}

// ---- expansion -------------------------------------------------------------

pub fn expand(input: &DeriveInput) -> Result<TokenStream2> {
    let data = match &input.data {
        Data::Struct(data) => data,
        _ => return Err(err(input.span, "`Args` can only be derived for structs")),
    };
    let no_fields = Vec::new();
    let named: &[SynField] = match data {
        Fields::Named(named) => named,
        Fields::Unit => &no_fields,
        Fields::Unnamed(fields) => {
            let at = fields.first().map(|f| f.tuple_span()).unwrap_or(input.span);
            return Err(err(
                at,
                "`Args` needs a struct with named fields, or a unit struct",
            ));
        }
    };
    for f in named {
        role_alone(f)?;
    }
    let options = struct_options(input)?;
    let mut fields = named
        .iter()
        .filter(|f| {
            !common::flag(&f.attrs, "skip")
                && !common::flag(&f.attrs, "sequence")
                && !common::flag(&f.attrs, "unknown")
                && !common::flag(&f.attrs, "flatten")
        })
        .map(field)
        .collect::<Result<Vec<_>>>()?;
    for field in fields.iter_mut().filter(|field| field.heading.is_none()) {
        field.heading.clone_from(&options.next_help_heading);
    }
    let fields = fields;
    let skipped: Vec<&Ident> = named
        .iter()
        .filter(|f| {
            common::flag(&f.attrs, "skip")
                && !common::flag(&f.attrs, "sequence")
                && !common::flag(&f.attrs, "unknown")
                && !common::flag(&f.attrs, "flatten")
        })
        .filter_map(|f| f.ident.as_ref())
        .collect();
    let sequences: Vec<&SynField> = named
        .iter()
        .filter(|f| common::flag(&f.attrs, "sequence"))
        .collect();
    if let Some(extra) = sequences.get(1) {
        return Err(err(
            field_span(extra),
            "a struct has at most one `sequence` field",
        ));
    }
    let sequence_unknown = sequences
        .first()
        .is_some_and(|f| common::flag(&f.attrs, "unknown"));
    let sequence = vec_field(
        sequences.first().copied(),
        "a `sequence` field is a `Vec<T>` of an `Occurrence` enum",
    )?;
    let sequence_ty = sequence.as_ref().map(|(_, ty)| ty.clone());
    let sequence_tokens = sequence_ty.as_ref().map(type_tokens);
    let unknowns: Vec<&SynField> = named
        .iter()
        .filter(|f| common::flag(&f.attrs, "unknown") && !common::flag(&f.attrs, "sequence"))
        .collect();
    if let Some(extra) = unknowns.get(1) {
        return Err(err(
            field_span(extra),
            "a struct has at most one `unknown` field",
        ));
    }
    let unknown = vec_field(
        unknowns.first().copied(),
        "an `unknown` field is a `Vec<T>`",
    )?;
    let flattens: Vec<(Ident, Type)> = named
        .iter()
        .filter(|f| common::flag(&f.attrs, "flatten"))
        .map(|f| (f.ident.clone().expect("named field"), f.ty.clone()))
        .collect();
    if !flattens.is_empty() && !input.generics.params.is_empty() {
        return Err(err(
            input.ident.span(),
            "`flatten` in a generic struct is not supported yet",
        ));
    }
    check_duplicates(&fields)?;
    let positionals: Vec<&Field> = fields
        .iter()
        .filter(|f| f.is_positional() && f.double_dash() != DoubleDash::Required)
        .collect();
    check_positional_order(&positionals)?;
    let trailing: Vec<&Field> = fields
        .iter()
        .filter(|f| f.double_dash() == DoubleDash::Required)
        .collect();
    if let Some(extra) = trailing.get(1) {
        return Err(err(
            extra.ident.span(),
            "a struct has at most one `double_dash = \"required\"` positional",
        ));
    }
    let trailing = trailing.first().copied();
    let preserving: Vec<usize> = positionals
        .iter()
        .enumerate()
        .filter(|(_, f)| f.double_dash() == DoubleDash::Preserve)
        .map(|(i, _)| i)
        .collect();
    if let (Some(t), false) = (trailing, preserving.is_empty()) {
        return Err(err(
            t.ident.span(),
            "a `double_dash = \"preserve\"` positional keeps the `--` this one waits for",
        ));
    }
    let (doc_about, doc_long_about) = docs(&input.attrs)?;
    let about_text = options
        .about
        .as_ref()
        .map_or_else(|| doc_about.clone(), |s| s.page(&doc_about));
    let long_about_text = options
        .long_about
        .as_ref()
        .map_or_else(|| doc_long_about.clone(), |s| s.page(&doc_long_about));
    let about = options.about.map_or_else(|| text(&doc_about), |s| s.help());
    let long_about = options
        .long_about
        .map_or_else(|| text(&doc_long_about), |s| s.help());
    let (after_text, after_long_text) = (
        options.after_help.page(""),
        options.after_long_help.page(""),
    );
    let (after_help, after_long_help) = (options.after_help.help(), options.after_long_help.help());
    let (before_text, before_long_text) = (
        options.before_help.page(""),
        options.before_long_help.page(""),
    );
    let (before_help, before_long_help) =
        (options.before_help.help(), options.before_long_help.help());
    let usage_text = options.usage.page("");
    let usage = options
        .usage
        .constant
        .unwrap_or_else(|| lit_str(&usage_text));
    let rules = Rules::new(&fields, &options.groups, &flattens)?;
    let mut cross_checks = Vec::new();
    let mut check_cross = |selector: &Cross| {
        let (long, short) = cross_tokens(selector);
        let targets = flattens.iter().map(|(_, ty)| {
            quote!(::winnow_args::__private::has_flag(
                <#ty as ::winnow_args::Args>::HELP.items, #long, #short
            ))
        });
        let selector = match selector {
            Cross::Long(long) => format!("`--{long}`"),
            Cross::Short(short) => format!("`-{short}`"),
        };
        let message = format!(
            "{selector} names no flag of this struct or one it flattens; a negation is named by its flag"
        );
        cross_checks.push(quote! {
            const _: () = assert!((#(#targets)||*), #message);
        });
    };
    for (_, selector, _) in &rules.cross_conflicts {
        check_cross(selector);
    }
    for (_, need, _) in &rules.requires {
        if let Need::Flattened(selector) = need {
            check_cross(selector);
        }
    }
    let validate = options.validate.map(|check| quote!((#check)(&__built)?;));

    let name = &input.ident;
    let (impl_generics, ty_generics, where_clause) = common::split_for_impl(&input.generics);

    let given_once = |f: &Field| {
        !(f.keywords
            || f.tristate
            || !matches!(f.role, Role::Flag { .. })
            || !matches!(f.kind, Kind::Switch | Kind::Optional(_) | Kind::Required(_)))
    };
    let repeat_of = |f: &Field| match f
        .override_self
        .or(options.override_self)
        .unwrap_or_default()
    {
        _ if !given_once(f) => OverrideSelf::Last,
        mode => mode,
    };
    let remembers = |f: &Field| {
        repeat_of(f) != OverrideSelf::Last
            || options.args_conflicts_with_subcommands && given_once(f) && !f.is_global()
    };
    let sub_type = fields
        .iter()
        .find(|f| matches!(f.role, Role::Subcommand))
        .map(subcommand_type);
    let sub_type_tokens = sub_type.as_ref().map(type_tokens);

    let mut slot_parts: Vec<(Ident, TokenStream2, TokenStream2)> = fields
        .iter()
        .map(|f| {
            let none = quote!(::core::option::Option::None);
            let new = quote!(::std::vec::Vec::new());
            let (ty, init) = match &f.kind {
                _ if f.keywords => (quote!(::std::vec::Vec<&__wa::BStr>), new),
                Kind::Switch if f.negate.is_some() => (quote!(::core::option::Option<bool>), none),
                Kind::Switch => (quote!(bool), quote!(false)),
                Kind::Count(ty) => {
                    let ty = type_tokens(ty);
                    (quote!(#ty), quote!(0))
                }
                Kind::Required(ty) => {
                    let ty = type_tokens(ty);
                    (quote!(::core::option::Option<#ty>), none)
                }
                Kind::Optional(_) => (f.given_type(), none),
                Kind::Many(_) if f.shape == Shape::OptionalVec => (f.given_type(), none),
                Kind::Many(_) => (f.given_type(), new),
            };
            (slot(&f.ident), ty, init)
        })
        .collect();
    slot_parts.extend(
        fields
            .iter()
            .filter(|f| remembers(f))
            .map(|f| (seen_flag(&f.ident), quote!(bool), quote!(false))),
    );
    let slots = slot_parts
        .iter()
        .map(|(ident, ty, init)| quote!(let mut #ident: #ty = #init;));

    let guard = |f: &Field, stored: TokenStream2| {
        let ident = slot(&f.ident);
        let seen = seen_flag(&f.ident);
        match repeat_of(f) {
            OverrideSelf::Last if remembers(f) => quote!(#seen = true; #stored),
            OverrideSelf::Last => stored,
            OverrideSelf::Error => quote! {
                if #seen {
                    return ::core::result::Result::Err(
                        __wa::Error::repeated(__arg.offset(), __arg.spelling()),
                    );
                }
                #seen = true;
                #stored
            },
            OverrideSelf::First => quote! {
                let __given = #seen;
                #seen = true;
                let __first = ::core::mem::take(&mut #ident);
                #stored
                if __given {
                    #ident = __first;
                }
            },
        }
    };

    let store = |f: &Field| {
        let ident = slot(&f.ident);
        let displace = rules.displace(&fields, f);
        let stored = match &f.kind {
            _ if f.keywords => {
                let read = f.read();
                quote! {
                    let __value = #read;
                    #ident.push(__value);
                }
            }
            _ if f.bool_value && f.negate.is_some() => quote! {
                #ident = ::core::option::Option::Some(__arg.switch_value()?);
            },
            Kind::Switch if f.bool_value => quote! {
                #ident = __arg.switch_value()?;
            },
            Kind::Many(_) if f.tristate => quote! {
                __arg.check_switch()?;
                #ident.push(true);
            },
            _ if f.tristate || f.negate.is_some() => quote! {
                __arg.check_switch()?;
                #ident = ::core::option::Option::Some(true);
            },
            Kind::Switch => quote! {
                __arg.check_switch()?;
                #ident = true;
            },
            Kind::Count(_) => quote! {
                __arg.check_switch()?;
                #ident = #ident.saturating_add(1);
            },
            Kind::Required(ty) => {
                let value = f.flag_value(ty, quote!(__value));
                let read = f.read();
                quote! {
                    let __value = #read;
                    #ident = ::core::option::Option::Some(#value);
                }
            }
            Kind::Optional(ty) if f.shape == Shape::MaybeValue => {
                let read = f.optional_read(ty);
                quote!(#ident = ::core::option::Option::Some(#read);)
            }
            Kind::Optional(ty) => {
                let value = f.flag_value(ty, quote!(__value));
                match &f.default_missing {
                    Some(_) => {
                        let read = f.read();
                        quote! {
                            let __value = #read;
                            #ident = ::core::option::Option::Some(#value);
                        }
                    }
                    None if f.require_equals => {
                        let value_options = f.value_options();
                        quote! {
                            if let ::core::option::Option::Some(__value) =
                                __arg.read_value_opt_with(__input, #value_options)
                            {
                                #ident = ::core::option::Option::Some(#value);
                            }
                        }
                    }
                    None => {
                        let read = f.read();
                        quote! {
                            let __value = #read;
                            #ident = ::core::option::Option::Some(#value);
                        }
                    }
                }
            }
            Kind::Many(ty) if f.shape == Shape::Each => {
                let read = f.optional_read(ty);
                quote!(#ident.push(#read);)
            }
            Kind::Many(ty) if f.shape == Shape::Signed => {
                let read = f.read();
                let push = match f.delimiter {
                    None => {
                        let value = f.flag_value(ty, quote!(__value));
                        quote! {
                            let __value = #read;
                            #ident.push((!__plus, #value));
                        }
                    }
                    Some(d) => {
                        let value = f.flag_value(ty, quote!(__piece));
                        let d = d as u8;
                        quote! {
                            for __piece in __wa::split(#read, #d) {
                                #ident.push((!__plus, #value));
                            }
                        }
                    }
                };
                quote! {
                    let __plus = matches!(&__arg, __wa::Arg::Short(__flag) if __flag.plus);
                    #push
                }
            }
            Kind::Many(ty) => match f.delimiter {
                None => f.pushing(|ident| {
                    let value = f.flag_value(ty, quote!(__value));
                    let read = f.read();
                    let more = match f.values_max {
                        None => (f.values > 1).then(|| {
                            let more = f.values - 1;
                            quote! {
                                for _ in 0..#more {
                                    let __value = __arg.read_next(__input)?;
                                    #ident.push(#value);
                                }
                            }
                        }),
                        Some(max) => {
                            let (min, value_options) = (f.values, f.value_options());
                            let terminator = match &f.value_terminator {
                                Some(word) => {
                                    let word = lit_bytes(word);
                                    quote!(::core::option::Option::Some(__wa::BStr::new(#word)))
                                }
                                None => quote!(::core::option::Option::None),
                            };
                            let read_more = match sub_type_tokens.as_ref() {
                                Some(ty)
                                    if options.subcommand_precedence_over_arg && !f.is_global() =>
                                {
                                    quote! {
                                        __arg.read_more_unless(
                                            __input,
                                            #value_options,
                                            #terminator,
                                            <#ty as __wa::Subcommand>::has,
                                        )
                                    }
                                }
                                _ => quote!(__arg.read_more(__input, #value_options, #terminator)),
                            };
                            Some(quote! {
                                let mut __taken = 1usize;
                                while __taken < #max {
                                    let ::core::option::Option::Some(__value) = #read_more else {
                                        break;
                                    };
                                    #ident.push(#value);
                                    __taken += 1;
                                }
                                __arg.check_values(__taken, #min)?;
                            })
                        }
                    };
                    quote! {
                        let __value = #read;
                        #ident.push(#value);
                        #more
                    }
                }),
                Some(d) => f.pushing(|ident| {
                    let value = f.flag_value(ty, quote!(__piece));
                    let read = f.read();
                    let d = d as u8;
                    quote! {
                        for __piece in __wa::split(#read, #d) {
                            #ident.push(#value);
                        }
                    }
                }),
            },
        };
        let stored = guard(f, stored);
        quote!(#stored #displace)
    };

    let negated = |f: &Field| {
        let no = lit_bytes(f.negate.as_ref()?);
        let ident = slot(&f.ident);
        let displace = rules.displace(&fields, f);
        let stored = guard(
            f,
            quote! {
                __arg.check_switch()?;
                #ident = ::core::option::Option::Some(false);
            },
        );
        Some((quote!(#no), quote!(#stored #displace)))
    };
    let plus = |f: &Field| {
        let letter = lit_char(f.plus?);
        let body = if f.tristate {
            let ident = slot(&f.ident);
            let displace = rules.displace(&fields, f);
            let set = if matches!(f.kind, Kind::Many(_)) {
                quote!(#ident.push(false);)
            } else {
                quote!(#ident = ::core::option::Option::Some(false);)
            };
            quote!(#set #displace)
        } else {
            store(f)
        };
        Some((quote!(#letter), body))
    };
    type Part<'a> = &'a dyn Fn(&Field) -> Option<(TokenStream2, TokenStream2)>;
    let arms = |keep: &dyn Fn(&Field) -> bool, tail: TokenStream2| {
        let of = |part: Part<'_>| -> Vec<TokenStream2> {
            fields
                .iter()
                .filter(|f| keep(f))
                .filter_map(|f| {
                    let (pattern, body) = part(f)?;
                    let record =
                        DeprecationDoc::record_argument(f.deprecation.as_ref(), &f.display());
                    Some(quote!(#pattern => { #record #body #tail }))
                })
                .collect()
        };
        let mut long = of(&|f| Some((f.long_pattern()?, store(f))));
        long.extend(of(&negated));
        let short = of(&|f| Some((f.short_pattern()?, store(f))));
        (long, short, of(&plus))
    };
    let (long_arms, short_arms, plus_arms) = arms(&|_| true, quote!());

    let unexpected = quote!(return ::core::result::Result::Err(__arg.unexpected()));
    let subcommands: Vec<&Field> = fields
        .iter()
        .filter(|f| matches!(f.role, Role::Subcommand))
        .collect();
    if let Some(extra) = subcommands.get(1) {
        return Err(err(
            extra.ident.span(),
            "a struct has at most one subcommand field",
        ));
    }
    let subcommand = subcommands.first();
    let track_filled = subcommand.is_some() && !positionals.is_empty();
    let filled = track_filled.then(|| quote!(__filled = true;));

    let overflow = match trailing {
        Some(t) => {
            let display = lit_str(&t.display());
            quote! {
                return ::core::result::Result::Err(
                    __wa::Error::requires_double_dash(__word.offset, #display),
                )
            }
        }
        None => unexpected.clone(),
    };
    let overflow = match subcommand {
        Some(f) => {
            let ident = slot(&f.ident);
            let ty = subcommand_type(f);
            let ty = type_tokens(&ty);
            quote! {
                if <#ty as __wa::Subcommand>::EXTERNAL
                    && !__word.after_separator
                    && !__wa::flag_like(&__word.value)
                    && !<#ty as __wa::Subcommand>::has(&**__word.value)
                {
                    #ident = ::core::option::Option::Some(
                        <#ty as ::winnow_args::Subcommand>::parse_subcommand(
                            &**__word.value, __input, &mut (),
                        )?,
                    );
                    break;
                }
                #overflow
            }
        }
        None => overflow,
    };
    let positional_match = if positionals.is_empty() {
        quote!({ #overflow; })
    } else {
        let arms = positionals.iter().enumerate().map(|(i, f)| {
            let ident = slot(&f.ident);
            let display = lit_str(&f.display());
            let record = DeprecationDoc::record_argument(
                f.deprecation.as_ref(),
                &format!("<{}>", f.display()),
            );
            let stop = (f.double_dash() == DoubleDash::Automatic || f.stop_flags)
                .then(|| quote!(__input.stop_flags();));
            let empty = match &f.kind {
                Kind::Many(_) if f.shape == Shape::OptionalVec => quote!(#ident.is_none()),
                Kind::Many(_) => quote!(#ident.is_empty()),
                _ => quote!(true),
            };
            let separator = (f.double_dash() == DoubleDash::Automatic).then(|| {
                quote! {
                    #i if !__word.after_separator && &**__word.value == b"--" && #empty => {
                        __input.separate();
                    }
                }
            });
            let arm = match &f.kind {
                Kind::Optional(ty) | Kind::Required(ty) => {
                    let value = f.word_value(ty, quote!(__word), &display);
                    quote! {
                        #i => {
                            #record
                            #ident = ::core::option::Option::Some(#value);
                            __position += 1;
                            #filled
                            #stop
                        }
                    }
                }
                Kind::Many(ty) => {
                    let delimiter = f.delimiter.filter(|_| {
                        !(options.dont_delimit_trailing_values
                            && f.double_dash() == DoubleDash::Automatic)
                    });
                    let push = match delimiter {
                        None => f.pushing(|ident| {
                            let value = f.word_value(ty, quote!(__word), &display);
                            quote! {
                                if #ident.capacity() == 0 {
                                    #ident.reserve_exact(__input.words_left() + 1);
                                }
                                #ident.push(#value);
                            }
                        }),
                        Some(d) => f.pushing(|ident| {
                            let piece = f.word_value(ty, quote!(__piece), &display);
                            let whole = f.word_value(ty, quote!(__word), &display);
                            let whole = options.dont_delimit_trailing_values.then(|| {
                                quote! {
                                    if __word.after_separator {
                                        #ident.push(#whole);
                                    } else
                                }
                            });
                            let d = d as u8;
                            quote! {
                                #whole {
                                    for __piece in __word.split(#d) {
                                        #ident.push(#piece);
                                    }
                                }
                            }
                        }),
                    };
                    quote! {
                        #i => {
                            #record
                            #push
                            #filled
                            #stop
                        }
                    }
                }
                Kind::Switch | Kind::Count(_) => {
                    unreachable!("rejected for positionals in `field`")
                }
            };
            quote!(#separator #arm)
        });
        quote! {
            match __position {
                #(#arms)*
                _ => { #overflow; }
            }
        }
    };
    let positional_match = match trailing {
        None => positional_match,
        Some(t) => {
            let ident = slot(&t.ident);
            let display = lit_str(&t.display());
            let store = match &t.kind {
                Kind::Many(ty) => match t.delimiter {
                    None => t.pushing(|ident| {
                        let value = t.word_value(ty, quote!(__word), &display);
                        quote!(#ident.push(#value);)
                    }),
                    Some(_) if options.dont_delimit_trailing_values => t.pushing(|ident| {
                        let value = t.word_value(ty, quote!(__word), &display);
                        quote!(#ident.push(#value);)
                    }),
                    Some(d) => t.pushing(|ident| {
                        let value = t.word_value(ty, quote!(__piece), &display);
                        let d = d as u8;
                        quote!(for __piece in __word.split(#d) { #ident.push(#value); })
                    }),
                },
                Kind::Optional(ty) | Kind::Required(ty) => {
                    let value = t.word_value(ty, quote!(__word), &display);
                    quote! {
                        if #ident.is_some() { #unexpected; }
                        #ident = ::core::option::Option::Some(#value);
                    }
                }
                Kind::Switch | Kind::Count(_) => {
                    unreachable!("rejected for positionals in `field`")
                }
            };
            quote! {
                if __word.after_separator {
                    #store
                } else {
                    #positional_match
                }
            }
        }
    };
    let track_number =
        options.default_subcommand.is_some() && positionals.iter().any(|f| f.negative_numbers);
    let negative_lookup =
        subcommand
            .zip(options.default_subcommand.as_ref())
            .map(|(f, default_name)| {
                let ty = subcommand_type(f);
                let ty = type_tokens(&ty);
                let default_name = lit_bytes(default_name);
                quote! {
                    ::winnow_args::__private::negative_first(
                        <#ty as ::winnow_args::Subcommand>::NEGATIVE_FIRST,
                        #default_name,
                    )
                }
            });
    let default_number = negative_lookup.as_ref().map(|lookup| {
        let not_filled = track_filled.then(|| quote!(!__filled &&));
        quote!((#not_filled const { #lookup }))
    });
    let routes = subcommand.map(|f| {
        let ident = slot(&f.ident);
        let ty = subcommand_type(f);
        let ty = type_tokens(&ty);
        let not_filled = track_filled.then(|| quote!(!__filled &&));
        let (global_longs, global_shorts, global_plus) = arms(
            &Field::is_global,
            quote!(return ::core::result::Result::Ok(true);),
        );
        let flat_globals = flattens.iter().map(|(ident, ty)| {
            let ty = type_tokens(ty);
            let slot = format_ident!("__flat_{}", ident);
            quote! {
                if <#ty as __wa::Flatten>::bind_global(&mut #slot, __arg, __input)? {
                    return ::core::result::Result::Ok(true);
                }
            }
        });
        let flat_shorts = flattens.iter().map(|(_, ty)| {
            let ty = type_tokens(ty);
            quote!(.or_else(|| <#ty as __wa::Flatten>::global_short(__c)))
        });
        let (inherit, handler) = if fields.iter().any(Field::is_global) || !flattens.is_empty() {
            let shorts = fields.iter().filter(|f| f.is_global()).flat_map(|f| {
                let takes_value = f.takes_value();
                f.shorts().into_iter().map(move |c| {
                    let c = lit_char(c);
                    quote!((#c, #takes_value))
                })
            });
            let setup = quote! {
                let mut __inherit = __wa::inherit(
                    &[#(#shorts),*],
                    |__c| ::core::option::Option::<bool>::None #(#flat_shorts)*,
                    __globals,
                    |__arg, __input, __parent| {
                    match __arg {
                        __wa::Arg::Long(__flag) => match __flag.name {
                            #(#global_longs)*
                            _ => {}
                        },
                        __wa::Arg::Short(__flag) if __flag.plus => match __flag.letter {
                            #(#global_plus)*
                            _ => {}
                        },
                        __wa::Arg::Short(__flag) => match __flag.letter {
                            #(#global_shorts)*
                            _ => {}
                        },
                        _ => {}
                    }
                    #(#flat_globals)*
                    __parent.bind(__arg, __input)
                });
            };
            (setup, quote!(&mut __inherit))
        } else {
            (quote!(), quote!(&mut *__globals))
        };
        let help_word = (!options.disable_help_subcommand).then(|| {
            quote! {
                if &**__word.value == b"help" {
                    return ::core::result::Result::Err(
                        __wa::help_word(<Self as ::winnow_args::Args>::HELP, __input),
                    );
                }
            }
        });
        let conflicts_with = |token: TokenStream2, offset: TokenStream2| {
            let bound = fields
                .iter()
                .filter(|f| !f.is_global() && !f.keywords)
                .filter(|f| matches!(f.role, Role::Flag { .. } | Role::Positional { .. }))
                .map(|f| {
                    let given = if remembers(f) {
                        let seen = seen_flag(&f.ident);
                        quote!(#seen)
                    } else {
                        f.has()
                    };
                    let flag_name = lit_str(&f.display());
                    quote! {
                        if #given {
                            return ::core::result::Result::Err(
                                __wa::Error::conflict(#offset, #token, #flag_name),
                            );
                        }
                    }
                });
            quote!(#(#bound)*)
        };
        let conflicts = options.args_conflicts_with_subcommands.then(|| {
            conflicts_with(
                quote!(::std::string::ToString::to_string(&__word.value)),
                quote!(__word.offset),
            )
        });
        let default_conflicts = |default_name: &str| {
            options.args_conflicts_with_subcommands
                .then(|| conflicts_with(lit_str(default_name), quote!(__input.offset())))
        };
        let fallback = options.default_subcommand.as_ref().map(|default_name| {
            let name = lit_bytes(default_name);
            let refused = (!input.generics.params.is_empty()).then(|| {
                quote!(const { assert!(!<#ty as __wa::Subcommand>::EXTERNAL, #DEFAULT_AND_EXTERNAL) };)
            });
            quote! {
                #refused
                let __sub = {
                    #inherit
                    *__input = __start;
                    <#ty as __wa::Subcommand>::parse_subcommand(#name, __input, #handler)?
                };
                #ident = ::core::option::Option::Some(__sub);
                break;
            }
        });
        let flag_fallback = fallback
            .as_ref()
            .filter(|_| options.default_subcommand_flags)
            .map(|fallback| {
                let conflicts = options.default_subcommand.as_deref().and_then(default_conflicts);
                match track_filled {
                    true => quote!(if __filled { #unexpected; } #conflicts #fallback),
                    false => quote!(#conflicts #fallback),
                }
            });
        let route_fallback = match &negative_lookup {
            Some(lookup) if track_number => quote! {
                if !__number || const { #lookup } {
                    #fallback
                }
            },
            _ => quote!(#fallback),
        };
        let named = quote! {
            if <#ty as __wa::Subcommand>::has(&**__word.value) {
                #conflicts
                let __sub = {
                    #inherit
                    <#ty as __wa::Subcommand>::parse_subcommand(
                        &**__word.value, __input, #handler,
                    )?
                };
                #ident = ::core::option::Option::Some(__sub);
                break;
            }
        };
        let route = if options.subcommand_precedence_over_arg {
            quote! {
                if !__word.after_separator {
                    #named
                    if #not_filled true {
                        #help_word
                        #route_fallback
                    }
                }
            }
        } else {
            quote! {
                if #not_filled !__word.after_separator {
                    #named
                    #help_word
                    #route_fallback
                }
            }
        };
        let on_empty = options
            .default_subcommand
            .as_ref()
            .filter(|_| options.default_subcommand_on_empty)
            .map(|default_name| {
                let conflicts = default_conflicts(default_name);
                let name = lit_bytes(default_name);
                let no_positional = track_filled.then(|| quote!(&&!__filled));
                quote! {
                    if #ident.is_none()
                        #no_positional
                        && __input.mode() != ::winnow_args::stream::Mode::Stopped
                    {
                        #conflicts
                        let __sub = {
                            #inherit
                            <#ty as __wa::Subcommand>::parse_subcommand(#name, __input, #handler)?
                        };
                        #ident = ::core::option::Option::Some(__sub);
                    }
                }
            });
        (route, flag_fallback, on_empty)
    });
    let (route, flag_fallback, on_empty) = match routes {
        Some((route, flag_fallback, on_empty)) => (Some(route), flag_fallback, on_empty),
        None => (None, None, None),
    };

    let restart = options.restart_token.map(|token| {
        let token = lit_bytes(&token);
        let clears = fields.iter().filter(|f| f.is_positional()).map(|f| {
            let slot = slot(&f.ident);
            match f.kind {
                Kind::Many(_) => f.clear(),
                _ => quote!(#slot = ::core::option::Option::None;),
            }
        });
        let position = (!positionals.is_empty()).then(|| quote!(__position = 0;));
        let filled_flag = track_filled.then(|| quote!(__filled = false;));
        quote! {
            if &**__word.value == #token {
                #(#clears)*
                #position
                #filled_flag
                __input.resume_flags();
                continue;
            }
        }
    });
    let sequence_word = sequence_tokens.as_ref().map(|ty| {
        quote! {
            if let ::core::option::Option::Some(__item) =
                <#ty as ::winnow_args::Occurrence>::from_word(&__word)?
            {
                __sequence.push(__item);
                continue;
            }
        }
    });
    let word_arm = quote! {
        __wa::Arg::Word(__word) => {
            #restart
            #route
            #sequence_word
            #positional_match
        }
    };
    let separator_arm = if preserving.is_empty() {
        quote!(__wa::Arg::Separator { .. } => {})
    } else {
        quote! {
            __wa::Arg::Separator { offset: __offset } => {
                if matches!(__position, #(#preserving)|*) {
                    __input.resume_flags();
                    let __word = __wa::Word {
                        value: __wa::BStr::new(b"--"),
                        offset: __offset,
                        after_separator: false,
                    };
                    #positional_match
                }
            }
        }
    };
    let position = (!positionals.is_empty()).then(|| quote!(let mut __position: usize = 0;));
    let filled_slot = track_filled.then(|| quote!(let mut __filled = false;));

    let opted: Vec<usize> = positionals
        .iter()
        .enumerate()
        .filter(|(_, f)| f.negative_numbers)
        .map(|(i, _)| i)
        .collect();
    let (unknown_slot, unknown_build) = match &unknown {
        Some((ident, ty)) => {
            let ty = type_tokens(ty);
            (
                quote!(let mut __unknown: ::std::vec::Vec<#ty> = ::std::vec::Vec::new();),
                quote!(#ident: __unknown,),
            )
        }
        None => (quote!(), quote!()),
    };
    let (sequence_slot, sequence_arg, sequence_build) =
        match sequence.as_ref().zip(sequence_tokens.as_ref()) {
            Some(((ident, _), ty)) => (
                quote! {
                    let mut __sequence: ::std::vec::Vec<#ty> =
                        ::std::vec::Vec::with_capacity(__input.words_left());
                },
                quote! {
                    if let ::core::option::Option::Some(__item) =
                        <#ty as ::winnow_args::Occurrence>::from_arg(&__arg, __input)?
                    {
                        __sequence.push(__item);
                    } else
                },
                quote!(#ident: __sequence,),
            ),
            None => (quote!(), quote!(), quote!()),
        };
    let bundle_start = sequence_tokens.as_ref().map(|_| {
        quote! {
            let __bundle_word = __input.front();
            let __bundle_start = __input.mode() == ::winnow_args::stream::Mode::Word;
            let __bundle_at = __sequence.len();
        }
    });
    let bundle_end = sequence_tokens.as_ref().map(|ty| {
        quote! {
            if <#ty as ::winnow_args::Occurrence>::BUNDLES
                && __bundle_start
                && matches!(__arg, __wa::Arg::Short(__flag) if !__flag.plus)
                && __input.mode() == ::winnow_args::stream::Mode::Bundle
            {
                let __word = __wa::Word {
                    value: __wa::BStr::new(__bundle_word),
                    offset: __arg.offset(),
                    after_separator: false,
                };
                if let ::core::option::Option::Some(__bundle) =
                    <#ty as ::winnow_args::Occurrence>::from_bundle(&__word)?
                {
                    __sequence.insert(__bundle_at, __bundle);
                }
            }
        }
    });
    let flat_slot = |ident: &Ident| format_ident!("__flat_{}", ident);
    let flatten_slots = flattens.iter().map(|(ident, ty)| {
        let slot = flat_slot(ident);
        quote! {
            let mut #slot = <<#ty as __wa::Flatten>::Slots as ::core::default::Default>::default();
        }
    });
    let flatten_arg: TokenStream2 = flattens
        .iter()
        .map(|(ident, ty)| {
            let slot = flat_slot(ident);
            quote!(if <#ty as __wa::Flatten>::bind(&mut #slot, &__arg, __input)? {} else)
        })
        .collect();
    let flatten_build = flattens.iter().map(|(ident, ty)| {
        let slot = flat_slot(ident);
        quote!(#ident: <#ty as __wa::Flatten>::finish(#slot, __input)?,)
    });
    let flatten_shorts: Vec<TokenStream2> = flattens
        .iter()
        .map(|(_, ty)| {
            quote! {
                __c if <#ty as __wa::Flatten>::short(__c).is_some() => {
                    <#ty as __wa::Flatten>::short(__c)
                }
            }
        })
        .collect();
    let flatten_longs: Vec<TokenStream2> = flattens
        .iter()
        .map(|(_, ty)| quote!(|| <#ty as __wa::Flatten>::is_long(__name)))
        .collect();
    let own_shorts: Vec<TokenStream2> = fields
        .iter()
        .filter_map(|f| {
            let letters = f.short_pattern()?;
            let takes_value = f.takes_value();
            Some(quote!(#letters => ::core::option::Option::Some(#takes_value),))
        })
        .collect();
    let own_longs: Vec<String> = fields
        .iter()
        .filter(|f| !f.two_dashes)
        .flat_map(|f| spellings(f).into_iter().map(str::to_owned))
        .collect();
    let prefixes: Vec<u8> = fields
        .iter()
        .filter(|f| f.prefix)
        .filter_map(|f| f.short().map(|c| c as u8))
        .collect();
    let flatten_prefixes = flattens.iter().map(|(_, ty)| {
        quote!(&& !__name.first().is_some_and(|__c| <#ty as __wa::Flatten>::is_prefix(*__c)))
    });
    let lexer = if options.plus_options {
        quote!(__wa::arg_plus)
    } else {
        quote!(__wa::arg)
    };
    if !options.plus_options {
        if let Some(f) = fields.iter().find(|f| f.plus.is_some()) {
            return Err(err(
                f.ident.span(),
                "`plus` needs `#[arg(plus_options)]` on the struct",
            ));
        }
    }
    let plus_unknown = match &flag_fallback {
        Some(fallback) => quote!(#fallback),
        None => quote!(#unexpected;),
    };
    let plus_match = options.plus_options.then(|| {
        quote! {
            __wa::Arg::Short(__flag) if __flag.plus => match __flag.letter {
                #(#plus_arms)*
                _ => #sequence_arg #flatten_arg if !__globals.bind(&__arg, __input)? { #plus_unknown }
            },
        }
    });
    let own = (!opted.is_empty()).then(|| quote!(matches!(__position, #(#opted)|*)));
    let opts: Vec<TokenStream2> = own.into_iter().chain(default_number).collect();
    let lex = if opts.is_empty() {
        quote!(#lexer(__input)?)
    } else {
        let digits: Vec<TokenStream2> = fields
            .iter()
            .filter_map(|f| f.short().filter(char::is_ascii_digit))
            .map(lit_char)
            .collect();
        let own_digit = (!digits.is_empty()).then(|| quote!(matches!(__digit, #(#digits)|*) ||));
        let flattened = flattens
            .iter()
            .map(|(_, ty)| quote!(<#ty as __wa::Flatten>::short(__digit).is_some() ||));
        let found = track_number.then(|| quote!(__number = true;));
        quote! {
            match (#(#opts)||*)
                && !__wa::digit_short(__input.front()).is_some_and(|__digit| {
                    #own_digit #(#flattened)* __globals.short(__digit).is_some()
                })
            {
                true => match __wa::number(__input) {
                    ::core::result::Result::Ok(__word) => {
                        #found
                        __wa::Arg::Word(__word)
                    }
                    ::core::result::Result::Err(_) => #lexer(__input)?,
                },
                false => #lexer(__input)?,
            }
        }
    };
    let start = options
        .default_subcommand
        .is_some()
        .then(|| quote!(let __start = *__input;));
    let number_slot = track_number.then(|| quote!(let mut __number = false;));
    let help_on_empty = options.arg_required_else_help.then(|| {
        quote! {
            if __input.is_empty() {
                return ::core::result::Result::Err(
                    __wa::Error::bare_help(<Self as ::winnow_args::Args>::HELP),
                );
            }
        }
    });
    if options.default_subcommand.is_some() && subcommand.is_none() {
        return Err(err(
            input.ident.span(),
            "`default_subcommand` needs an `#[arg(subcommand)]` field",
        ));
    }
    if options.default_subcommand_flags && options.default_subcommand.is_none() {
        return Err(err(
            input.ident.span(),
            "`default_subcommand_flags` needs `default_subcommand`",
        ));
    }
    if options.default_subcommand_on_empty && options.default_subcommand.is_none() {
        return Err(err(
            input.ident.span(),
            "`default_subcommand_on_empty` needs `default_subcommand`",
        ));
    }
    if options.default_subcommand_on_empty && options.arg_required_else_help {
        return Err(err(
            input.ident.span(),
            "an empty command line either asks for help or runs the default subcommand, not both",
        ));
    }
    if options.default_subcommand_help && options.default_subcommand.is_none() {
        return Err(err(
            input.ident.span(),
            "`default_subcommand_help` needs `default_subcommand`",
        ));
    }
    if options.flatten_help && subcommand.is_none() {
        return Err(err(
            input.ident.span(),
            "`flatten_help` needs an `#[arg(subcommand)]` field",
        ));
    }
    if options.dont_delimit_trailing_values
        && !fields
            .iter()
            .any(|f| f.is_positional() && f.delimiter.is_some())
    {
        return Err(err(
            input.ident.span(),
            "`dont_delimit_trailing_values` needs a positional with a `delimiter`",
        ));
    }
    for (set, option_name) in [
        (options.subcommand_negates_reqs, "subcommand_negates_reqs"),
        (
            options.args_conflicts_with_subcommands,
            "args_conflicts_with_subcommands",
        ),
        (
            options.subcommand_precedence_over_arg,
            "subcommand_precedence_over_arg",
        ),
    ] {
        if set && subcommand.is_none() {
            return Err(err(
                input.ident.span(),
                format!("`{option_name}` needs an `#[arg(subcommand)]` field"),
            ));
        }
    }
    if options.subcommand_negates_reqs {
        if let Some(f) = fields.iter().find(|f| {
            matches!(f.kind, Kind::Required(_))
                && !matches!(f.role, Role::Subcommand)
                && !f.keywords
                && f.defaults.is_empty()
                && f.default_fn.is_none()
                && f.default_from.is_none()
        }) {
            return Err(err(f.ident.span(),
                "with `subcommand_negates_reqs` a required field is an `Option` marked `required`, so a subcommand can leave it unset"));
        }
    }
    if options.multicall && subcommand.is_none() {
        return Err(err(
            input.ident.span(),
            "`multicall` needs an `#[arg(subcommand)]` field",
        ));
    }
    if options.default_subcommand_flags
        && (options.unknown_flags_value || unknown.is_some() || sequence_unknown)
    {
        return Err(err(
            input.ident.span(),
            "`default_subcommand_flags` hands an unknown flag to the default subcommand: \
             this struct cannot keep unknown flags too",
        ));
    }
    let declares_long =
        |long_name: &str| fields.iter().any(|f| f.every_long().contains(&long_name));
    let declares_short = |c: char| fields.iter().any(|f| f.shorts().contains(&c));
    let help = quote!(<Self as ::winnow_args::Args>::HELP);
    let long_page = !options.brief_help;
    let help_long = (!options.disable_help_flag && !declares_long("help")).then(
        || quote!(b"help" => return ::core::result::Result::Err(__wa::Error::help(#help, #long_page)),),
    );
    let help_short = (!options.disable_help_flag
        && !options.disable_help_short
        && !declares_short('h'))
    .then(|| quote!('h' => return ::core::result::Result::Err(__wa::Error::help(#help, false)),));
    if options.long_version.is_some() && options.version.is_none() {
        return Err(err(input.ident.span(), "`long_version` needs `version`"));
    }
    let with_version = options.version.is_some() && !options.disable_version_flag;
    let version_long = (with_version && !declares_long("version")).then(
        || quote!(b"version" => return ::core::result::Result::Err(__wa::Error::long_version(#help)),),
    );
    let version_short = (with_version && !declares_short('V'))
        .then(|| quote!('V' => return ::core::result::Result::Err(__wa::Error::version(#help)),));
    let help_flag = help_long.is_some();
    let help_short_flag = help_short.is_some();
    let version_short_flag = version_short.is_some();
    let late = !flattens.is_empty() || sequence.is_some();
    let late_if = |on: bool, test: TokenStream2, error_tokens: TokenStream2| {
        (late && on)
            .then(|| quote!(if #test { return ::core::result::Result::Err(#error_tokens); } else))
    };
    let late_long: TokenStream2 = [
        late_if(
            help_long.is_some(),
            quote!(__flag.name == b"help"),
            quote!(__wa::Error::help(#help, true)),
        ),
        late_if(
            version_long.is_some(),
            quote!(__flag.name == b"version"),
            quote!(__wa::Error::long_version(#help)),
        ),
    ]
    .into_iter()
    .flatten()
    .collect();
    let late_short: TokenStream2 = [
        late_if(
            help_short.is_some(),
            quote!(__flag.letter == 'h'),
            quote!(__wa::Error::help(#help, false)),
        ),
        late_if(
            version_short.is_some(),
            quote!(__flag.letter == 'V'),
            quote!(__wa::Error::version(#help)),
        ),
    ]
    .into_iter()
    .flatten()
    .collect();
    let keep = |arm: Option<TokenStream2>| arm.filter(|_| !late);
    let (help_long, help_short) = (keep(help_long), keep(help_short));
    let (version_long, version_short) = (keep(version_long), keep(version_short));

    let (lenient_bundle, save_token, unknown_flag_tokens) = if options.unknown_flags_value
        || unknown.is_some()
        || sequence_unknown
    {
        let next = (!positionals.is_empty() || trailing.is_some()).then(|| quote!(continue;));
        let (sink, sink_next) = match (
            &unknown,
            sequence_tokens.as_ref().filter(|_| sequence_unknown),
        ) {
            (_, Some(ty)) => (
                quote! {
                    match <#ty as ::winnow_args::Occurrence>::from_unknown(&__word)? {
                        ::core::option::Option::Some(__item) => __sequence.push(__item),
                        ::core::option::Option::None => {
                            return ::core::result::Result::Err(__wa::Error::unknown_flag(
                                __word.offset,
                                ::std::string::String::from_utf8_lossy(&__word.value),
                            ));
                        }
                    }
                },
                quote!(continue;),
            ),
            (Some((_, ty)), None) => {
                let ty = type_tokens(ty);
                (
                    quote!(__unknown.push(__word.convert::<#ty>("<UNKNOWN>")?);),
                    quote!(continue;),
                )
            }
            (None, None) => (
                quote! {
                    let __arg = __wa::Arg::Word(__word);
                    #positional_match
                },
                quote!(#next),
            ),
        };
        let theirs = match sequence_tokens.as_ref() {
            Some(ty) => quote! {
                __c => match <#ty as ::winnow_args::Occurrence>::short(__c) {
                    ::core::option::Option::None => __globals.short(__c),
                    __known => __known,
                },
            },
            None => quote!(_ => __globals.short(__c),),
        };
        let builtin = help_short_flag
            .then(|| quote!('h' => ::core::option::Option::Some(false),))
            .into_iter()
            .chain(version_short_flag.then(|| quote!('V' => ::core::option::Option::Some(false),)));
        (
            quote! {
                if let ::core::option::Option::Some(__word) = __wa::unknown_bundle(__input, |__c| match __c {
                    #(#own_shorts)*
                    #(#builtin)*
                    #(#flatten_shorts)*
                    #theirs
                }) {
                    #sink
                    #sink_next
                }
            },
            quote!(let __token = __input.front();),
            quote! {
                let __word = __wa::Word {
                    value: __wa::BStr::new(__token),
                    offset: __flag.offset,
                    after_separator: false,
                };
                #sink
            },
        )
    } else {
        let unknown_flag_tokens = match &flag_fallback {
            Some(fallback) => quote!(#fallback),
            None => quote!(#unexpected;),
        };
        (quote!(), quote!(), unknown_flag_tokens)
    };
    let mut names = Vec::new();
    if options.long_only {
        names.clone_from(&own_longs);
        names.extend(help_long.is_some().then(|| "help".to_owned()));
        names.extend(version_long.is_some().then(|| "version".to_owned()));
    }
    let long_only_lex =
        options.long_only && (!names.is_empty() || sequence_ty.is_some() || !flattens.is_empty());
    let lex = if long_only_lex {
        let own_names = matches_name(&names);
        let (their_names, their_prefixes) = match sequence_tokens.as_ref() {
            Some(ty) => (
                quote!(|| <#ty as ::winnow_args::Occurrence>::is_long(__name)),
                quote! {
                    && !__name.first().is_some_and(|__c| {
                        <#ty as ::winnow_args::Occurrence>::PREFIXES.contains(__c)
                    })
                },
            ),
            None => (quote!(), quote!()),
        };
        let not_prefixed = (!prefixes.is_empty()).then(|| {
            let prefixes = prefixes.iter().copied();
            quote!(!matches!(__name.first(), ::core::option::Option::Some(#(#prefixes)|*)) &&)
        });
        quote! {
            match __wa::long_only(__input, |__name| {
                #not_prefixed (#own_names #their_names #(#flatten_longs)*) #their_prefixes #(#flatten_prefixes)*
            }) {
                ::core::option::Option::Some(__arg) => __arg,
                ::core::option::Option::None => {
                    #lenient_bundle
                    #lex
                }
            }
        }
    } else {
        lex
    };
    let lenient_bundle = if long_only_lex {
        quote!()
    } else {
        lenient_bundle
    };

    let help_version = match &options.version {
        Some(v) if with_version => quote!(::core::option::Option::Some(#v)),
        _ => quote!(::core::option::Option::None),
    };
    let help_long_version = match &options.long_version {
        Some(v) if with_version => quote!(::core::option::Option::Some(#v)),
        _ => quote!(::core::option::Option::None),
    };
    let help_items = in_help_order(&fields)
        .into_iter()
        .filter(|f| !matches!(f.role, Role::Subcommand))
        .map(|f| f.help_item());
    let (help_subcommands, subcommand_required, help_external) = match subcommand {
        Some(f) => {
            let ty = subcommand_type(f);
            let ty = type_tokens(&ty);
            (
                quote!(<#ty as ::winnow_args::Args>::HELP.subcommands),
                matches!(f.kind, Kind::Required(_)),
                quote!(<#ty as ::winnow_args::Args>::HELP.external_subcommands),
            )
        }
        None => (quote!(&[]), false, quote!(false)),
    };
    let displaced = rules.displaced_slots(&fields);
    let env_fallbacks: Vec<TokenStream2> = fields
        .iter()
        .map(|f| f.fallback(true, rules.is_displaced(&fields, f)))
        .collect();
    let default_fallbacks: Vec<TokenStream2> = fields
        .iter()
        .map(|f| f.fallback(false, rules.is_displaced(&fields, f)))
        .collect();
    let exclusive_tokens = rules.exclusive(&fields, &options.groups, &flattens);
    let supplied = rules.supplied(&fields);
    let default_ifs = rules.default_ifs(&fields);
    let default_froms = default_froms(&fields, &rules, !input.generics.params.is_empty())?;
    let negated_reqs = options
        .subcommand_negates_reqs
        .then(|| subcommand.map(|f| slot(&f.ident)))
        .flatten()
        .map(|ident| quote!(#ident.is_none()));
    let required = rules.required(&fields, &options.groups, &flattens, negated_reqs.as_ref());
    let build = fields.iter().map(|f| {
        let ident = &f.ident;
        let slot = slot(ident);
        match &f.kind {
            Kind::Required(ty) if f.keywords => {
                let display = lit_str(&f.display());
                let ty = type_tokens(ty);
                quote!(#ident: __wa::keywords::<#ty>(&#slot, #display, __input.offset())?)
            }
            Kind::Switch if f.negate.is_some() => quote!(#ident: #slot.unwrap_or(false)),
            Kind::Switch | Kind::Count(_) | Kind::Optional(_) | Kind::Many(_) => {
                quote!(#ident: #slot)
            }
            Kind::Required(_) => {
                let display = lit_str(&f.display());
                let error = match f.role {
                    Role::Positional { .. } => {
                        quote!(__wa::Error::missing_argument(__input.offset(), #display))
                    }
                    Role::Flag { .. } => {
                        quote!(__wa::Error::missing_required(__input.offset(), #display))
                    }
                    Role::Subcommand => quote!(__wa::Error::missing_subcommand(__input.offset())),
                };
                quote! {
                    #ident: match #slot {
                        ::core::option::Option::Some(v) => v,
                        ::core::option::Option::None => {
                            return ::core::result::Result::Err(#error);
                        }
                    }
                }
            }
        }
    });
    let build: Vec<TokenStream2> = build.collect();
    let field_reads: Vec<TokenStream2> = fields
        .iter()
        .map(|f| &f.ident)
        .chain(skipped.iter().copied())
        .chain(sequence.iter().chain(&unknown).map(|(ident, _)| ident))
        .chain(flattens.iter().map(|(ident, _)| ident))
        .map(|ident| quote!(let _ = &__built.#ident;))
        .collect();
    let flatten_build: Vec<TokenStream2> = flatten_build.collect();

    let flattenable = positionals.is_empty()
        && trailing.is_none()
        && subcommand.is_none()
        && sequence.is_none()
        && unknown.is_none()
        && !options.unknown_flags_value
        && input.generics.params.is_empty()
        && !fields.iter().any(|f| f.keywords);
    let flatten_impl = flattenable.then(|| {
        let vis = &input.vis;
        let slots_name = format_ident!("__{}WinnowArgsSlots", name);
        let displaced_idents: Vec<Ident> = fields
            .iter()
            .filter(|f| rules.is_displaced(&fields, f))
            .map(|f| displaced_flag(&f.ident))
            .collect();
        let nested: Vec<(Ident, TokenStream2)> = flattens
            .iter()
            .map(|(ident, ty)| (flat_slot(ident), type_tokens(ty)))
            .collect();
        let decls = slot_parts.iter().map(|(ident, ty, _)| quote!(#ident: #ty,));
        let inits = slot_parts.iter().map(|(ident, _, init)| quote!(#ident: #init,));
        let all: Vec<&Ident> = slot_parts
            .iter()
            .map(|(ident, _, _)| ident)
            .chain(&displaced_idents)
            .chain(nested.iter().map(|(n, _)| n))
            .collect();
        let names: Vec<TokenStream2> = all.iter().map(|ident| quote!(#ident,)).collect();
        let mutable: Vec<TokenStream2> = all.iter().map(|ident| quote!(mut #ident,)).collect();
        let displaced_decls = displaced_idents.iter().map(|d| quote!(#d: bool,));
        let displaced_inits = displaced_idents.iter().map(|d| quote!(#d: false,));
        let nested_decls = nested
            .iter()
            .map(|(n, ty)| quote!(#n: <#ty as ::winnow_args::__private::Flatten>::Slots,));
        let nested_inits = nested
            .iter()
            .map(|(n, _)| quote!(#n: ::core::default::Default::default(),));
        let (bind_long, bind_short, bind_plus) = arms(&|_| true, quote!(true));
        let (global_long, global_short, global_plus) = arms(&Field::is_global, quote!(true));
        let global_nested: TokenStream2 = nested
            .iter()
            .map(|(n, ty)| {
                quote!(if <#ty as __wa::Flatten>::bind_global(&mut #n, &__arg, __input)? { true } else)
            })
            .collect();
        let global_letters = fields.iter().filter(|f| f.is_global()).filter_map(|f| {
            let letters = f.short_pattern()?;
            let takes_value = f.takes_value();
            Some(quote!(#letters => ::core::option::Option::Some(#takes_value),))
        });
        let nested_global_letters = nested
            .iter()
            .map(|(_, ty)| quote!(.or_else(|| <#ty as __wa::Flatten>::global_short(__c))));
        let bind_nested: TokenStream2 = nested
            .iter()
            .map(|(n, ty)| {
                quote!(if <#ty as __wa::Flatten>::bind(&mut #n, &__arg, __input)? { true } else)
            })
            .collect();
        let plus = if options.plus_options {
            quote! {
                __wa::Arg::Short(__flag) if __flag.plus => match __flag.letter {
                    #(#bind_plus)*
                    _ => #bind_nested { false }
                },
            }
        } else {
            quote!(__wa::Arg::Short(__flag) if __flag.plus => #bind_nested { false },)
        };
        let own_longs_match = matches_name(&own_longs);
        let own_prefixes = if prefixes.is_empty() {
            quote!(false)
        } else {
            let prefixes = prefixes.iter().copied();
            quote!(matches!(__c, #(#prefixes)|*))
        };
        let nested_prefixes = nested
            .iter()
            .map(|(_, ty)| quote!(|| <#ty as __wa::Flatten>::is_prefix(__c)));
        let supplied_method = flatten_supplied(&fields, &flattens, &slots_name, &rules);
        quote! {
            #[doc(hidden)]
            #[allow(non_camel_case_types)]
            #[allow(clippy::all, clippy::pedantic, clippy::nursery, clippy::restriction)]
            #vis struct #slots_name {
                #(#decls)*
                #(#displaced_decls)*
                #(#nested_decls)*
            }

            #[automatically_derived]
            impl ::core::default::Default for #slots_name {
                fn default() -> Self {
                    Self {
                        #(#inits)*
                        #(#displaced_inits)*
                        #(#nested_inits)*
                    }
                }
            }

            #[allow(
                unused_mut,
                unused_variables,
                unreachable_code,
                clippy::all,
                clippy::pedantic,
                clippy::nursery,
                clippy::restriction
            )]
            #[automatically_derived]
            impl ::winnow_args::__private::Flatten for #name {
                type Slots = #slots_name;

                #supplied_method

                fn bind<'__i>(
                    __slots: &mut #slots_name,
                    __arg: &::winnow_args::Arg<'__i>,
                    __input: &mut ::winnow_args::Argv<'__i>,
                ) -> ::core::result::Result<bool, ::winnow_args::Error> {
                    use ::winnow_args::__private as __wa;
                    let __arg = *__arg;
                    let #slots_name { #(#mutable)* } = ::core::mem::take(__slots);
                    let __bound = match __arg {
                        __wa::Arg::Long(__flag) => match __flag.name {
                            #(#bind_long)*
                            _ => #bind_nested { false }
                        },
                        #plus
                        __wa::Arg::Short(__flag) => match __flag.letter {
                            #(#bind_short)*
                            _ => #bind_nested { false }
                        },
                        _ => false,
                    };
                    *__slots = #slots_name { #(#names)* };
                    ::core::result::Result::Ok(__bound)
                }

                fn short(__c: char) -> ::core::option::Option<bool> {
                    use ::winnow_args::__private as __wa;
                    match __c {
                        #(#own_shorts)*
                        #(#flatten_shorts)*
                        _ => ::core::option::Option::None,
                    }
                }

                fn bind_global<'__i>(
                    __slots: &mut #slots_name,
                    __arg: &::winnow_args::Arg<'__i>,
                    __input: &mut ::winnow_args::Argv<'__i>,
                ) -> ::core::result::Result<bool, ::winnow_args::Error> {
                    use ::winnow_args::__private as __wa;
                    let __arg = *__arg;
                    let #slots_name { #(#mutable)* } = ::core::mem::take(__slots);
                    let __bound = match __arg {
                        __wa::Arg::Long(__flag) => match __flag.name {
                            #(#global_long)*
                            _ => #global_nested { false }
                        },
                        __wa::Arg::Short(__flag) if __flag.plus => match __flag.letter {
                            #(#global_plus)*
                            _ => #global_nested { false }
                        },
                        __wa::Arg::Short(__flag) => match __flag.letter {
                            #(#global_short)*
                            _ => #global_nested { false }
                        },
                        _ => false,
                    };
                    *__slots = #slots_name { #(#names)* };
                    ::core::result::Result::Ok(__bound)
                }

                fn global_short(__c: char) -> ::core::option::Option<bool> {
                    use ::winnow_args::__private as __wa;
                    let __own = match __c {
                        #(#global_letters)*
                        _ => ::core::option::Option::None,
                    };
                    __own #(#nested_global_letters)*
                }

                fn is_prefix(__c: u8) -> bool {
                    use ::winnow_args::__private as __wa;
                    #own_prefixes #(#nested_prefixes)*
                }

                fn is_long(__name: &[u8]) -> bool {
                    use ::winnow_args::__private as __wa;
                    #own_longs_match #(#flatten_longs)*
                }

                fn finish(
                    __slots: #slots_name,
                    __input: &::winnow_args::Argv<'_>,
                ) -> ::core::result::Result<Self, ::winnow_args::Error> {
                    use ::winnow_args::__private as __wa;
                    let #slots_name { #(#mutable)* } = __slots;
                    #(#env_fallbacks)*
                    #exclusive_tokens
                    #supplied
                    #default_ifs
                    #(#default_fallbacks)*
                    #default_froms
                    #required
                    let __built = Self {
                        #(#build,)*
                        #(#skipped: ::core::default::Default::default(),)*
                        #(#flatten_build)*
                    };
                    #(#field_reads)*
                    #validate
                    ::core::result::Result::Ok(__built)
                }
            }
        }
    });
    let own_items = quote!(&[#(#help_items),*]);
    let plus_needed = sequence_tokens.as_ref().filter(|_| !options.plus_options).map(|ty| {
        quote! {
            const _: () = assert!(
                !<#ty as ::winnow_args::Occurrence>::PLUS,
                "the sequence enum has a `plus` variant: `+x` is read only with `#[arg(plus_options)]` on this struct",
            );
        }
    });
    let positional_clash = sequence_tokens
        .as_ref()
        .filter(|_| !positionals.is_empty() || trailing.is_some())
        .map(|ty| {
            quote! {
                const _: () = assert!(
                    !<#ty as ::winnow_args::Occurrence>::POSITIONAL,
                    "the sequence enum has a positional variant, which takes every word: this struct's positionals would never be filled",
                );
            }
        });
    let more: Vec<TokenStream2> = flattens
        .iter()
        .map(|(_, ty)| quote!(<#ty as ::winnow_args::Args>::HELP.items))
        .chain(
            sequence_tokens
                .iter()
                .map(|ty| quote!(<#ty as ::winnow_args::Occurrence>::ITEMS)),
        )
        .collect();
    let items = if more.is_empty() {
        own_items
    } else {
        quote!({
            const __OWN: &[::winnow_args::help::Item] = #own_items;
            const _: () = assert!(
                !::winnow_args::help::items_clash(&[__OWN, #(#more),*]),
                "a flattened struct or the sequence enum declares a flag that this struct, or another of them, also declares",
            );
            #positional_clash
            #plus_needed
            const __N: usize = __OWN.len() #(+ #more.len())*;
            const __ALL: [::winnow_args::help::Item; __N] = ::winnow_args::__private::concat_items::<__N>(
                &[__OWN, #(#more),*],
            );
            &__ALL
        })
    };
    let help_default = opt_str(options.default_subcommand.as_deref());
    let help_examples = options.examples.iter().map(|[code, header, help]| {
        let (header, help) = (text(header), text(help));
        quote!(::winnow_args::help::Example { code: #code, header: #header, help: #help })
    });
    let help_examples: Vec<TokenStream2> = help_examples.collect();
    let own_headings = options.headings.iter().map(|(title, help)| {
        let help = text(help);
        quote!(::winnow_args::help::Heading { title: #title, help: #help })
    });
    let own_headings = quote!(&[#(#own_headings),*]);
    let help_headings = if flattens.is_empty() {
        own_headings
    } else {
        let more: Vec<TokenStream2> = flattens
            .iter()
            .map(|(_, ty)| quote!(<#ty as ::winnow_args::Args>::HELP.headings))
            .collect();
        quote!({
            const __OWN: &[::winnow_args::help::Heading] = #own_headings;
            const __N: usize = __OWN.len() #(+ #more.len())*;
            const __ALL: [::winnow_args::help::Heading; __N] =
                ::winnow_args::__private::concat_headings::<__N>(&[__OWN, #(#more),*]);
            &__ALL
        })
    };
    let mut spec_checks = Vec::new();
    if let Some(f) = subcommand.filter(|_| options.default_subcommand.is_some()) {
        if input.generics.params.is_empty() {
            let ty = subcommand_type(f);
            let ty = type_tokens(&ty);
            spec_checks.push(quote! {
                const _: () = assert!(!<#ty as ::winnow_args::Subcommand>::EXTERNAL, #DEFAULT_AND_EXTERNAL);
            });
        }
    }
    let generic_names: Vec<String> = input
        .generics
        .params
        .iter()
        .filter_map(|p| match p {
            winnow_syn::generics::GenericParam::Type { ident, .. } => Some(ident.to_string()),
            _ => None,
        })
        .collect();
    spec_checks.extend(
        fields
            .iter()
            .filter(|field| field.choices_open)
            .filter_map(|field| {
                let ty = value_type(field)?;
                let text = type_tokens(&ty).to_string();
                if generic_names.iter().any(|name| {
                    text.split(|c: char| !(c.is_alphanumeric() || c == '_')).any(|word| word == name)
                }) {
                    return None;
                }
                Some(quote::quote_spanned! {ty.span()=>
                    const _: () = ::core::assert!(
                        <#ty as ::winnow_args::FromArg>::CHOICES.is_empty(),
                        "`choices_strict = false` is for a type that takes any text: this one has choices of its own",
                    );
                })
            }),
    );
    let own_negative = positionals.first().is_some_and(|f| f.negative_numbers);
    let negative_first = match (own_negative, negative_lookup) {
        (true, _) => Some(quote!(
            const NEGATIVE_FIRST: bool = true;
        )),
        (false, Some(default)) => Some(quote!(const NEGATIVE_FIRST: bool = #default;)),
        (false, None) => None,
    };
    let identity = filed(input);
    let options_name = &options.name;
    let options_default_subcommand_flags = options.default_subcommand_flags;
    let options_default_subcommand_help = options.default_subcommand_help;
    let options_flatten_help = options.flatten_help;
    let options_multicall = options.multicall;
    let options_brief_help = options.brief_help;
    let expanded = quote! {
        #(#spec_checks)*
        #(#cross_checks)*
        #[automatically_derived]
        impl #impl_generics ::winnow_args::Args for #name #ty_generics #where_clause {
            const SPEC: &'static str = #identity;
            #negative_first

            #[inline(never)]
            fn help_data() -> &'static ::winnow_args::help::Command {
                <Self as ::winnow_args::Args>::HELP
            }

            const HELP: &'static ::winnow_args::help::Command = &::winnow_args::help::Command {
                name: #options_name,
                about: #about,
                long_about: #long_about,
                after_help: #after_help,
                after_long_help: #after_long_help,
                before_help: #before_help,
                before_long_help: #before_long_help,
                usage: #usage,
                items: #items,
                subcommands: #help_subcommands,
                subcommand_required: #subcommand_required,
                help_flag: #help_flag,
                help_short: #help_short_flag,
                version: #help_version,
                long_version: #help_long_version,
                default_subcommand: #help_default,
                default_subcommand_flags: #options_default_subcommand_flags,
                default_subcommand_help: #options_default_subcommand_help,
                flatten_help: #options_flatten_help,
                examples: &[#(#help_examples),*],
                headings: #help_headings,
                multicall: #options_multicall,
                external_subcommands: #help_external,
                brief_help: #options_brief_help,
            };

            fn parse_argv_with(
                __input: &mut ::winnow_args::Argv<'_>,
                __globals: &mut dyn ::winnow_args::Globals,
            ) -> ::core::result::Result<Self, ::winnow_args::Error> {
                use ::winnow_args::__private as __wa;
                #(#slots)*
                #sequence_slot
                #unknown_slot
                #(#flatten_slots)*
                #(#displaced)*
                #position
                #filled_slot
                #help_on_empty
                while !__input.is_empty() {
                    #start
                    #lenient_bundle
                    #save_token
                    #bundle_start
                    #number_slot
                    let __arg = #lex;
                    match __arg {
                        __wa::Arg::Long(__flag) => match __flag.name {
                            #(#long_arms)*
                            #help_long
                            #version_long
                            _ => #sequence_arg #flatten_arg #late_long if !__globals.bind(&__arg, __input)? { #unknown_flag_tokens },
                        },
                        #plus_match
                        __wa::Arg::Short(__flag) => match __flag.letter {
                            #(#short_arms)*
                            #help_short
                            #version_short
                            _ => #sequence_arg #flatten_arg #late_short if !__globals.bind(&__arg, __input)? { #unknown_flag_tokens },
                        },
                        #separator_arm
                        #word_arm
                    }
                    #bundle_end
                }
                #on_empty
                #(#env_fallbacks)*
                #exclusive_tokens
                #supplied
                #default_ifs
                #(#default_fallbacks)*
                #default_froms
                #required
                let __built = Self {
                    #(#build,)*
                    #(#skipped: ::core::default::Default::default(),)*
                    #sequence_build
                    #unknown_build
                    #(#flatten_build)*
                };
                #(#field_reads)*
                #validate
                ::core::result::Result::Ok(__built)
            }
        }

        #flatten_impl
    };

    let mut read = ENV_READ.with_borrow_mut(std::mem::take);
    read.sort();
    read.dedup();
    let mut left_out = DOC_LEFT_OUT.with_borrow_mut(std::mem::take);
    let mut seen = HashSet::new();
    left_out.retain(|span| seen.insert(format!("{span:?}")));
    let left_out = left_out.into_iter().map(|span| {
        quote_spanned! {span=>
            const _: () = {
                #[deprecated(note = "help and the pages leave this doc comment out: \
                    they read a string literal or `env!(\"VAR\")`")]
                const DOC_COMMENT_LEFT_OUT: () = ();
                DOC_COMMENT_LEFT_OUT
            };
        }
    });
    Ok(quote! {
        #expanded
        const _: ::core::option::Option<&str> = ::core::option_env!("WINNOW_ARGS_SPEC");
        #(const _: &str = ::core::env!(#read);)*
        #(#left_out)*
    })
}
