//! Tokens as syn's types see them: identifiers that are not keywords, string and integer literals,
//! tuple indices and members.

use proc_macro2::{Ident, Literal, Span, TokenStream, TokenTree};
use quote::{format_ident, ToTokens};
use std::hash::{Hash, Hasher};
use winnow::prelude::*;
use winnow::token::any;
use winnow_syn::{SpanError, Tokens};

pub type Parsed<T> = winnow_syn::Result<T>;

/// An error with the derive's own words, which no other grammar can take back.
pub fn fail<T>(span: Span, message: impl Into<String>) -> Parsed<T> {
    Err(SpanError::new_owned(span, message).cut())
}

pub fn is_punct(token: &TokenTree, c: char) -> bool {
    matches!(token, TokenTree::Punct(p) if p.as_char() == c)
}

/// What `syn::Ident` parses: an identifier that is not a keyword.
pub fn accept_as_ident(repr: &str) -> bool {
    !matches!(
        repr,
        "_" | "abstract"
            | "as"
            | "async"
            | "await"
            | "become"
            | "box"
            | "break"
            | "const"
            | "continue"
            | "crate"
            | "do"
            | "dyn"
            | "else"
            | "enum"
            | "extern"
            | "false"
            | "final"
            | "fn"
            | "for"
            | "if"
            | "impl"
            | "in"
            | "let"
            | "loop"
            | "macro"
            | "match"
            | "mod"
            | "move"
            | "mut"
            | "override"
            | "priv"
            | "pub"
            | "ref"
            | "return"
            | "Self"
            | "self"
            | "static"
            | "struct"
            | "super"
            | "trait"
            | "true"
            | "try"
            | "type"
            | "typeof"
            | "unsafe"
            | "unsized"
            | "use"
            | "virtual"
            | "where"
            | "while"
            | "yield"
    )
}

pub fn is_parens(token: Option<&TokenTree>) -> bool {
    matches!(token, Some(TokenTree::Group(g)) if g.delimiter() == proc_macro2::Delimiter::Parenthesis)
}

pub fn is_ident(token: Option<&TokenTree>) -> bool {
    matches!(token, Some(TokenTree::Ident(ident)) if accept_as_ident(&ident.to_string()))
}

pub fn ident(input: &mut Tokens<'_>) -> Parsed<Ident> {
    match input.first() {
        Some(TokenTree::Ident(word)) if !accept_as_ident(&word.to_string()) => fail(
            word.span(),
            format!("expected identifier, found keyword `{word}`"),
        ),
        _ => any
            .verify_map(|token: &TokenTree| match token {
                TokenTree::Ident(ident) => Some(ident.clone()),
                _ => None,
            })
            .context("identifier")
            .parse_next(input),
    }
}

/// Nothing may be left in a group: syn reports the first token it did not read.
pub fn end(input: &mut Tokens<'_>) -> Parsed<()> {
    match input.first() {
        Some(token) => fail(token.span(), "unexpected token, expected `)`"),
        None => Ok(()),
    }
}

/// A string literal, kept as written until it is replaced.
#[derive(Clone)]
pub struct LitStr {
    token: Literal,
    value: String,
}

impl LitStr {
    pub fn new(value: &str, span: Span) -> LitStr {
        let mut token = Literal::string(value);
        token.set_span(span);
        LitStr {
            token,
            value: value.to_owned(),
        }
    }

    pub fn span(&self) -> Span {
        self.token.span()
    }

    pub fn value(&self) -> &str {
        &self.value
    }
}

impl ToTokens for LitStr {
    fn to_tokens(&self, tokens: &mut TokenStream) {
        tokens.extend([TokenTree::Literal(self.token.clone())]);
    }
}

pub fn is_lit_str(token: Option<&TokenTree>) -> bool {
    match token {
        Some(TokenTree::Literal(lit)) => {
            let repr = lit.to_string();
            repr.starts_with('"') || repr.starts_with("r\"") || repr.starts_with("r#")
        }
        _ => false,
    }
}

pub fn lit_str(input: &mut Tokens<'_>) -> Parsed<LitStr> {
    if !is_lit_str(input.first()) {
        let span = input.first().map_or_else(Span::call_site, TokenTree::span);
        return Err(SpanError::new(span, "string literal"));
    }
    let token = input.first().cloned();
    let value = winnow_syn::attrs::lit_str.parse_next(input)?;
    let Some(TokenTree::Literal(token)) = token else {
        unreachable!("checked above")
    };
    Ok(LitStr {
        token,
        value: value.to_string(),
    })
}

/// The base 10 digits and the suffix of an integer literal, as `syn::LitInt` reads them.
pub fn int_parts(token: Option<&TokenTree>) -> Option<(String, String)> {
    let Some(TokenTree::Literal(lit)) = token else {
        return None;
    };
    let repr = lit.to_string();
    let (radix, body) = match repr.get(..2) {
        Some("0x") => (16, &repr[2..]),
        Some("0o") => (8, &repr[2..]),
        Some("0b") => (2, &repr[2..]),
        _ if repr.starts_with(|c: char| c.is_ascii_digit()) => (10, &repr[..]),
        _ => return None,
    };
    let len = body
        .find(|c: char| !(c == '_' || c.is_digit(radix)))
        .unwrap_or(body.len());
    let (digits, suffix) = body.split_at(len);
    let float = radix == 10 && suffix.starts_with(['.', 'e', 'E', 'f']);
    let digits: String = digits.chars().filter(|c| *c != '_').collect();
    if float || digits.is_empty() {
        return None;
    }
    let value = u128::from_str_radix(&digits, radix).ok()?;
    Some((value.to_string(), suffix.to_owned()))
}

/// A tuple index, as `syn::Index` parses it from an integer literal.
#[derive(Clone)]
pub struct Index {
    pub index: u32,
    pub span: Span,
}

impl Index {
    pub fn parse(token: &TokenTree) -> Parsed<Index> {
        let Some((digits, suffix)) = int_parts(Some(token)) else {
            return Err(SpanError::new(token.span(), "integer literal"));
        };
        if !suffix.is_empty() {
            return fail(token.span(), "expected unsuffixed integer");
        }
        match digits.parse() {
            Ok(index) => Ok(Index {
                index,
                span: token.span(),
            }),
            Err(_) => fail(token.span(), "number too large to fit in target type"),
        }
    }
}

impl ToTokens for Index {
    fn to_tokens(&self, tokens: &mut TokenStream) {
        let mut lit = Literal::u32_unsuffixed(self.index);
        lit.set_span(self.span);
        tokens.extend([TokenTree::Literal(lit)]);
    }
}

/// What syn's `field.span()` gives: the first token joined with the end of the type, or the first alone.
pub fn field_span(field: &winnow_syn::derive::Field) -> Span {
    let first = match (
        field.attrs.first(),
        field.vis.clone().into_iter().next(),
        &field.ident,
    ) {
        (Some(attr), _, _) => attr.span,
        (None, Some(vis), _) => vis.span(),
        (None, None, Some(ident)) => ident.span(),
        (None, None, None) => field
            .ty_tokens
            .clone()
            .into_iter()
            .next()
            .map_or(field.span, |t| t.span()),
    };
    let last = field
        .ty_tokens
        .clone()
        .into_iter()
        .last()
        .map_or(first, |token| token.span());
    first.join(last).unwrap_or(first)
}

/// A field: its name, or its position.  Two members are equal by name or position alone.
#[derive(Clone)]
pub enum Member {
    Named(Ident),
    Unnamed(Index),
}

impl Member {
    pub fn of(i: usize, field: &winnow_syn::derive::Field) -> Member {
        match &field.ident {
            Some(ident) => Member::Named(ident.clone()),
            None => Member::Unnamed(Index {
                index: i as u32,
                span: field_span(field),
            }),
        }
    }

    /// The name a pattern binds it to: its own, or `_0` for the first of a tuple.
    pub fn binding(&self) -> Ident {
        match self {
            Member::Named(ident) => ident.clone(),
            Member::Unnamed(index) => format_ident!("_{}", index.index, span = index.span),
        }
    }
}

impl PartialEq for Member {
    fn eq(&self, other: &Self) -> bool {
        match (self, other) {
            (Member::Named(a), Member::Named(b)) => a == b,
            (Member::Unnamed(a), Member::Unnamed(b)) => a.index == b.index,
            _ => false,
        }
    }
}

impl Eq for Member {}

impl Hash for Member {
    fn hash<H: Hasher>(&self, hasher: &mut H) {
        match self {
            Member::Named(ident) => ident.to_string().hash(hasher),
            Member::Unnamed(index) => index.index.hash(hasher),
        }
    }
}

impl ToTokens for Member {
    fn to_tokens(&self, tokens: &mut TokenStream) {
        match self {
            Member::Named(ident) => ident.to_tokens(tokens),
            Member::Unnamed(index) => index.to_tokens(tokens),
        }
    }
}
