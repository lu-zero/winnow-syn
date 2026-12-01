//! Minimal syn-shaped surface over winnow-syn's AST, for the `Args` port.
//!
//! Only what the ported derive uses is here; it is intentionally private to
//! this module tree.

use proc_macro2::{Delimiter, Group, Literal, Span, TokenStream as TokenStream2, TokenTree};
use quote::ToTokens;
use std::marker::PhantomData;
use winnow_syn::TokenStream;

pub use crate::common::Error;
pub type Attribute = winnow_syn::attrs::Attribute;
pub type Field = winnow_syn::derive::Field;
pub use winnow_syn::Ident;

/// A winnow-syn type with `quote::ToTokens`, which the port needs.
#[derive(Debug, Clone)]
pub struct Type(pub winnow_syn::ty::Type);

impl From<winnow_syn::ty::Type> for Type {
    fn from(ty: winnow_syn::ty::Type) -> Self {
        Self(ty)
    }
}

impl std::ops::Deref for Type {
    type Target = winnow_syn::ty::Type;
    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

impl ToTokens for Type {
    fn to_tokens(&self, tokens: &mut TokenStream2) {
        tokens.extend(winnow_syn::emit::type_tokens(&self.0));
    }
}

impl SpanExt for Type {
    fn span(&self) -> Span {
        self.0.span()
    }
}
pub use winnow_syn::attrs::MetaItem;

pub mod parse {
    pub use super::{Parse, ParseStream};
}
pub mod punctuated {
    pub use super::Punctuated;
}
pub mod meta {
    pub type ParseNestedMeta<'a> = super::Meta<'a>;
}

pub type Result<T> = crate::common::Result<T>;

pub fn error(span: Span, message: impl Into<winnow_syn::SharedStr>) -> Error {
    Error::new(span, message)
}

pub fn error_ranged(start: Span, end: Span, message: impl Into<winnow_syn::SharedStr>) -> Error {
    Error::new_ranged(start, end, message)
}

pub trait SpanExt {
    fn span(&self) -> Span;
}

impl SpanExt for TokenStream2 {
    fn span(&self) -> Span {
        self.clone()
            .into_iter()
            .next()
            .map(|tt| tt.span())
            .unwrap_or_else(Span::call_site)
    }
}

impl SpanExt for winnow_syn::ty::Type {
    fn span(&self) -> Span {
        let tokens = winnow_syn::emit::type_tokens(self);
        tokens.span()
    }
}

impl SpanExt for winnow_syn::attrs::Attribute {
    fn span(&self) -> Span {
        self.span
    }
}

/// A string literal, carrying the source span for diagnostics.
#[derive(Clone)]
pub struct LitStr {
    pub text: String,
    pub span: Span,
}

impl LitStr {
    pub fn new(text: &str, span: Span) -> Self {
        Self {
            text: text.to_owned(),
            span,
        }
    }

    pub fn value(&self) -> String {
        self.text.clone()
    }

    pub fn span(&self) -> Span {
        self.span
    }
}

impl ToTokens for LitStr {
    fn to_tokens(&self, tokens: &mut TokenStream2) {
        let mut lit = Literal::string(&self.text);
        lit.set_span(self.span);
        lit.to_tokens(tokens);
    }
}

#[derive(Clone)]
pub struct LitByteStr {
    pub bytes: Vec<u8>,
    pub span: Span,
}

impl LitByteStr {
    pub fn new(bytes: &[u8], span: Span) -> Self {
        Self {
            bytes: bytes.to_vec(),
            span,
        }
    }
}

impl ToTokens for LitByteStr {
    fn to_tokens(&self, tokens: &mut TokenStream2) {
        let mut lit = Literal::byte_string(&self.bytes);
        lit.set_span(self.span);
        lit.to_tokens(tokens);
    }
}

#[derive(Clone)]
pub struct LitChar {
    pub ch: char,
    pub span: Span,
}

impl LitChar {
    pub fn new(ch: char, span: Span) -> Self {
        Self { ch, span }
    }

    pub fn value(&self) -> char {
        self.ch
    }

    pub fn span(&self) -> Span {
        self.span
    }
}

impl ToTokens for LitChar {
    fn to_tokens(&self, tokens: &mut TokenStream2) {
        let mut lit = Literal::character(self.ch);
        lit.set_span(self.span);
        lit.to_tokens(tokens);
    }
}

#[derive(Clone)]
pub struct LitInt {
    pub text: String,
    pub span: Span,
}

impl LitInt {
    pub fn base10_parse<T: std::str::FromStr>(&self) -> Result<T> {
        self.text
            .parse::<T>()
            .map_err(|_| error(self.span, "expected a number"))
    }
}

#[derive(Clone)]
pub struct LitBool {
    pub value: bool,
    pub span: Span,
}

pub mod token {
    pub struct Eq;
    pub struct Comma;
    pub struct Paren;
    pub struct Bang;
    pub struct Brace;
}

macro_rules! Token {
    (=) => { $crate::args::args_syn::token::Eq };
    (,) => { $crate::args::args_syn::token::Comma };
    (paren) => { $crate::args::args_syn::token::Paren };
    (!) => { $crate::args::args_syn::token::Bang };
    ({}) => { $crate::args::args_syn::token::Brace };
}
pub(crate) use Token;

pub trait PeekMarker {
    fn matches(tt: Option<&TokenTree>) -> bool;
}

impl PeekMarker for token::Eq {
    fn matches(tt: Option<&TokenTree>) -> bool {
        matches!(tt, Some(TokenTree::Punct(p)) if p.as_char() == '=')
    }
}

impl PeekMarker for token::Comma {
    fn matches(tt: Option<&TokenTree>) -> bool {
        matches!(tt, Some(TokenTree::Punct(p)) if p.as_char() == ',')
    }
}

impl PeekMarker for token::Bang {
    fn matches(tt: Option<&TokenTree>) -> bool {
        matches!(tt, Some(TokenTree::Punct(p)) if p.as_char() == '!')
    }
}

impl PeekMarker for token::Paren {
    fn matches(tt: Option<&TokenTree>) -> bool {
        matches!(tt, Some(TokenTree::Group(g)) if g.delimiter() == Delimiter::Parenthesis)
    }
}

impl PeekMarker for token::Brace {
    fn matches(tt: Option<&TokenTree>) -> bool {
        matches!(tt, Some(TokenTree::Group(g)) if g.delimiter() == Delimiter::Brace)
    }
}

impl PeekMarker for Ident {
    fn matches(tt: Option<&TokenTree>) -> bool {
        matches!(tt, Some(TokenTree::Ident(_)))
    }
}

impl PeekMarker for LitStr {
    fn matches(tt: Option<&TokenTree>) -> bool {
        matches!(tt, Some(TokenTree::Literal(lit)) if is_string_lit(&lit.to_string()))
    }
}

impl PeekMarker for LitChar {
    fn matches(tt: Option<&TokenTree>) -> bool {
        matches!(tt, Some(TokenTree::Literal(lit)) if lit.to_string().starts_with('\''))
    }
}

impl PeekMarker for LitInt {
    fn matches(tt: Option<&TokenTree>) -> bool {
        matches!(tt, Some(TokenTree::Literal(lit)) if lit.to_string().chars().next().is_some_and(|c| c.is_ascii_digit()))
    }
}

fn is_string_lit(s: &str) -> bool {
    if let Some(rest) = s.strip_prefix('r') {
        let hashes = rest.chars().take_while(|c| *c == '#').count();
        return rest[hashes..].starts_with('"');
    }
    s.starts_with('"')
}

/// A small token cursor, enough for the meta-value parsing the port needs.
#[derive(Clone)]
pub struct ParseStream<'a> {
    pub tokens: Vec<TokenTree>,
    pub pos: usize,
    pub span: Span,
    _marker: PhantomData<&'a ()>,
}

impl<'a> ParseStream<'a> {
    pub fn new(tokens: TokenStream2, span: Span) -> Self {
        Self {
            tokens: tokens.into_iter().collect(),
            pos: 0,
            span,
            _marker: PhantomData,
        }
    }

    pub fn from_tokens(tokens: Vec<TokenTree>, span: Span) -> Self {
        Self {
            tokens,
            pos: 0,
            span,
            _marker: PhantomData,
        }
    }

    pub fn fork(&self) -> Self {
        self.clone()
    }

    pub fn is_empty(&self) -> bool {
        self.pos >= self.tokens.len()
    }

    pub fn first(&self) -> Option<&TokenTree> {
        self.tokens.get(self.pos)
    }

    pub fn peek<T: PeekMarker>(&self, _marker: T) -> bool {
        T::matches(self.first())
    }

    pub fn peek2<T: PeekMarker>(&self, _marker: T) -> bool {
        T::matches(self.tokens.get(self.pos + 1))
    }

    pub fn parse<T: Parse>(&mut self) -> Result<T> {
        T::parse(self)
    }

    pub fn error(&self, message: impl Into<winnow_syn::SharedStr>) -> Error {
        error(
            self.first()
                .map(TokenTree::span)
                .unwrap_or_else(|| self.span),
            message,
        )
    }

    /// The tokens up to the next top-level comma, not including it. A comma
    /// inside a closure's parameter list (`|a, b|`) stays with the expression.
    pub fn until_expr(&mut self) -> TokenStream2 {
        let mut out = TokenStream2::new();
        let mut in_params = false;
        while let Some(tt) = self.first() {
            if let TokenTree::Punct(p) = tt {
                if p.as_char() == '|' {
                    in_params = !in_params;
                } else if p.as_char() == ',' && !in_params {
                    break;
                }
            }
            out.extend(std::iter::once(tt.clone()));
            self.pos += 1;
        }
        out
    }

    /// The tokens up to the next top-level comma, not including it.
    pub fn until_comma(&mut self) -> TokenStream2 {
        let mut out = TokenStream2::new();
        while let Some(tt) = self.first() {
            if matches!(tt, TokenTree::Punct(p) if p.as_char() == ',') {
                break;
            }
            out.extend(std::iter::once(tt.clone()));
            self.pos += 1;
        }
        out
    }

    pub fn rest(&self) -> TokenStream2 {
        let mut out = TokenStream2::new();
        for tt in &self.tokens[self.pos..] {
            out.extend(std::iter::once(tt.clone()));
        }
        out
    }

    pub fn parenthesized(&self) -> Result<ParseStream<'a>> {
        match self.first() {
            Some(TokenTree::Group(g)) if g.delimiter() == Delimiter::Parenthesis => {
                let span = g.span();
                let inner: Vec<TokenTree> = g.stream().into_iter().collect();
                Ok(ParseStream::from_tokens(inner, g.span_close()))
            }
            _ => Err(self.error("expected parentheses")),
        }
    }

    pub fn advance(&mut self) -> Option<TokenTree> {
        let tt = self.first()?.clone();
        self.pos += 1;
        Some(tt)
    }
}

macro_rules! parenthesized {
    ($content:ident in $input:expr) => {
        let mut $content = $input.parenthesized()?;
    };
}
pub(crate) use parenthesized;
pub type ExprLit = Lit;
pub type ExprMacro = Macro;
pub type ExprPath = Path;

pub mod marker {
    pub struct LitStr;
    pub struct LitChar;
    pub struct LitInt;
    pub struct Ident;
}

impl PeekMarker for marker::LitStr {
    fn matches(tt: Option<&TokenTree>) -> bool {
        LitStr::matches(tt)
    }
}
impl PeekMarker for marker::LitChar {
    fn matches(tt: Option<&TokenTree>) -> bool {
        LitChar::matches(tt)
    }
}
impl PeekMarker for marker::LitInt {
    fn matches(tt: Option<&TokenTree>) -> bool {
        LitInt::matches(tt)
    }
}
impl PeekMarker for marker::Ident {
    fn matches(tt: Option<&TokenTree>) -> bool {
        Ident::matches(tt)
    }
}

impl Parse for token::Eq {
    fn parse(input: &mut ParseStream<'_>) -> Result<Self> {
        if input.peek(token::Eq) {
            input.pos += 1;
            Ok(Self)
        } else {
            Err(input.error("expected `=`"))
        }
    }
}

impl Parse for token::Comma {
    fn parse(input: &mut ParseStream<'_>) -> Result<Self> {
        if input.peek(token::Comma) {
            input.pos += 1;
            Ok(Self)
        } else {
            Err(input.error("expected `,`"))
        }
    }
}

pub trait Parse: Sized {
    fn parse(input: &mut ParseStream<'_>) -> Result<Self>;
}

impl Parse for Ident {
    fn parse(input: &mut ParseStream<'_>) -> Result<Self> {
        match input.advance() {
            Some(TokenTree::Ident(i)) => Ok(i),
            _ => Err(input.error("expected an identifier")),
        }
    }
}

impl Parse for TokenStream2 {
    fn parse(input: &mut ParseStream<'_>) -> Result<Self> {
        Ok(input.until_comma())
    }
}

impl Parse for LitStr {
    fn parse(input: &mut ParseStream<'_>) -> Result<Self> {
        let span = input.first().map(TokenTree::span).unwrap_or(input.span);
        match input.advance() {
            Some(TokenTree::Literal(lit)) => {
                let raw = lit.to_string();
                let text = match winnow_syn::attrs::unquote(&raw.parse().unwrap_or_default()) {
                    Some(text) => text.to_string(),
                    None => raw
                        .strip_prefix('"')
                        .and_then(|s| s.strip_suffix('"'))
                        .unwrap_or(&raw)
                        .to_owned(),
                };
                Ok(LitStr { text, span })
            }
            _ => Err(input.error("expected a string literal")),
        }
    }
}

impl Parse for LitChar {
    fn parse(input: &mut ParseStream<'_>) -> Result<Self> {
        let span = input.first().map(TokenTree::span).unwrap_or(input.span);
        match input.advance() {
            Some(TokenTree::Literal(lit)) => {
                let raw = lit.to_string();
                let inner = raw
                    .strip_prefix('\'')
                    .and_then(|s| s.strip_suffix('\''))
                    .ok_or_else(|| error(span, "expected a character literal"))?;
                let ch = match inner {
                    "\\n" => '\n',
                    "\\r" => '\r',
                    "\\t" => '\t',
                    "\\\\" => '\\',
                    "\\'" => '\'',
                    "\\0" => '\0',
                    _ => inner.chars().next().ok_or_else(|| error(span, "expected a character"))?,
                };
                Ok(LitChar { ch, span })
            }
            _ => Err(input.error("expected a character literal")),
        }
    }
}

impl Parse for LitInt {
    fn parse(input: &mut ParseStream<'_>) -> Result<Self> {
        let span = input.first().map(TokenTree::span).unwrap_or(input.span);
        match input.advance() {
            Some(TokenTree::Literal(lit)) => {
                let raw = lit.to_string();
                let digits: String = raw.chars().filter(|c| c.is_ascii_alphanumeric() || *c == '_').collect();
                Ok(LitInt {
                    text: digits.replace('_', ""),
                    span,
                })
            }
            _ => Err(input.error("expected an integer literal")),
        }
    }
}

impl Parse for LitBool {
    fn parse(input: &mut ParseStream<'_>) -> Result<Self> {
        let span = input.first().map(TokenTree::span).unwrap_or(input.span);
        match input.advance() {
            Some(TokenTree::Ident(i)) if i == "true" => Ok(LitBool { value: true, span }),
            Some(TokenTree::Ident(i)) if i == "false" => Ok(LitBool { value: false, span }),
            _ => Err(input.error("expected `true` or `false`")),
        }
    }
}

/// An expression, kept as tokens with only the shapes the derive inspects.
#[derive(Clone)]
pub enum Expr {
    Path(Path),
    Lit(Lit),
    Range(Range),
    Macro(Macro),
    Other(TokenStream2),
}

#[derive(Clone)]
pub enum Lit {
    Str(LitStr),
    Int(LitInt),
    Char(LitChar),
    Bool(LitBool),
    Other,
}

#[derive(Clone)]
pub struct Range {
    pub start: Option<Box<Expr>>,
    pub end: Option<Box<Expr>>,
    pub limits: RangeLimits,
    pub tokens: TokenStream2,
}

#[derive(Clone, Copy, PartialEq)]
pub enum RangeLimits {
    HalfOpen,
    Closed,
}

#[derive(Clone)]
pub struct Macro {
    pub path: Path,
    pub args: TokenStream2,
    pub span: Span,
}

impl Macro {
    pub fn span(&self) -> Span {
        self.span
    }

    pub fn parse_body_with<T>(&self, parser: fn(&ParseStream<'_>) -> Result<T>) -> Result<T> {
        let input = ParseStream::new(self.args.clone(), self.span);
        parser(&input)
    }
}

#[derive(Clone)]
pub struct Path {
    pub tokens: TokenStream2,
    pub span: Span,
}

impl Path {
    pub fn is_ident(&self, name: &str) -> bool {
        self.tokens.to_string() == name
    }

    pub fn get_ident(&self) -> Option<Ident> {
        let mut iter = self.tokens.clone().into_iter();
        match (iter.next(), iter.next()) {
            (Some(TokenTree::Ident(i)), None) => Some(i),
            _ => None,
        }
    }
}

impl ToTokens for Path {
    fn to_tokens(&self, tokens: &mut TokenStream2) {
        tokens.extend(self.tokens.clone());
    }
}

impl ToTokens for Expr {
    fn to_tokens(&self, tokens: &mut TokenStream2) {
        match self {
            Expr::Path(p) => p.to_tokens(tokens),
            Expr::Lit(Lit::Str(l)) => l.to_tokens(tokens),
            Expr::Lit(Lit::Char(l)) => l.to_tokens(tokens),
            Expr::Lit(Lit::Int(l)) => {
                let mut lit = Literal::usize_unsuffixed(l.text.parse().unwrap_or(0));
                lit.set_span(l.span);
                lit.to_tokens(tokens);
            }
            Expr::Lit(Lit::Bool(b)) => {
                let lit = Ident::new(if b.value { "true" } else { "false" }, b.span);
                lit.to_tokens(tokens);
            }
            Expr::Range(r) => tokens.extend(r.tokens.clone()),
            Expr::Macro(m) => {
                let path = &m.path;
                let args = &m.args;
                tokens.extend(quote::quote!(#path ! (#args)));
            }
            Expr::Other(t) => tokens.extend(t.clone()),
            Expr::Lit(Lit::Other) => {}
        }
    }
}

impl Expr {
    pub fn span(&self) -> Span {
        match self {
            Expr::Path(p) => p.span,
            Expr::Lit(Lit::Str(l)) => l.span,
            Expr::Lit(Lit::Char(l)) => l.span,
            Expr::Lit(Lit::Int(l)) => l.span,
            Expr::Lit(Lit::Bool(b)) => b.span,
            Expr::Range(r) => r.tokens.span(),
            Expr::Macro(m) => m.span,
            Expr::Other(t) => t.span(),
            Expr::Lit(Lit::Other) => Span::call_site(),
        }
    }
}

impl Parse for Macro {
    fn parse(input: &mut ParseStream<'_>) -> Result<Self> {
        let span = input.first().map(TokenTree::span).unwrap_or(input.span);
        let path = input.parse::<Path>()?;
        if !input.peek(token::Bang) {
            return Err(input.error("expected `!`"));
        }
        input.pos += 1;
        let args = match input.advance() {
            Some(TokenTree::Group(g)) => g.stream(),
            _ => return Err(input.error("expected a macro body")),
        };
        Ok(Macro { path, args, span })
    }
}

impl PeekMarker for Macro {
    fn matches(tt: Option<&TokenTree>) -> bool {
        matches!(tt, Some(TokenTree::Ident(_)))
    }
}

impl Parse for Path {
    fn parse(input: &mut ParseStream<'_>) -> Result<Self> {
        let span = input.first().map(TokenTree::span).unwrap_or(input.span);
        let mut out = TokenStream2::new();
        let mut expect_ident = true;
        while let Some(tt) = input.first() {
            match tt {
                TokenTree::Ident(_) if expect_ident => {
                    out.extend(std::iter::once(tt.clone()));
                    input.pos += 1;
                    expect_ident = false;
                }
                TokenTree::Punct(p) if p.as_char() == ':' => {
                    // A single `:` ends a path (`x: Ty`), a `::` continues it.
                    if matches!(input.tokens.get(input.pos + 1), Some(TokenTree::Punct(q)) if q.as_char() == ':')
                    {
                        out.extend(std::iter::once(tt.clone()));
                        out.extend(std::iter::once(input.tokens[input.pos + 1].clone()));
                        input.pos += 2;
                        expect_ident = true;
                    } else {
                        break;
                    }
                }
                _ => break,
            }
        }
        if out.is_empty() {
            return Err(input.error("expected a path"));
        }
        Ok(Path { tokens: out, span })
    }
}

impl Parse for Expr {
    fn parse(input: &mut ParseStream<'_>) -> Result<Self> {
        let start = input.pos;
        let span = input.first().map(TokenTree::span).unwrap_or(input.span);
        // `env!("VAR")` and other macros.
        if matches!((input.first(), input.tokens.get(input.pos + 1)),
                    (Some(TokenTree::Ident(_)), Some(TokenTree::Punct(p))) if p.as_char() == '!')
        {
            let path = input.parse::<Path>()?;
            input.pos += 1; // the `!`
            let args = match input.advance() {
                Some(TokenTree::Group(g)) => g.stream(),
                _ => return Err(input.error("expected a macro body")),
            };
            return Ok(Expr::Macro(Macro {
                path,
                args,
                span,
            }));
        }
        // A range: optional start, `..` or `..=`, optional end.
        let at = start;
        let mut dots_at = None;
        let mut i = at;
        while i < input.tokens.len() {
            match &input.tokens[i] {
                TokenTree::Group(_) => i += 1,
                TokenTree::Punct(p) if p.as_char() == ',' => break,
                TokenTree::Punct(p) if p.as_char() == '.' => {
                    if matches!(input.tokens.get(i + 1), Some(TokenTree::Punct(q)) if q.as_char() == '.')
                    {
                        dots_at = Some(i);
                    }
                    break;
                }
                _ => i += 1,
            }
        }
        let Some(dots) = dots_at else {
            let tokens = input.until_expr();
            return Ok(parse_simple_expr(tokens.clone(), span).unwrap_or(Expr::Other(tokens)));
        };
        let closed = matches!(
            input.tokens.get(dots + 2),
            Some(TokenTree::Punct(q)) if q.as_char() == '='
        );
        let end_at = dots + 2 + usize::from(closed);
        let limit = input.tokens[end_at..]
            .iter()
            .position(|tt| matches!(tt, TokenTree::Punct(p) if p.as_char() == ','))
            .map_or(input.tokens.len(), |offset| end_at + offset);
        let start_tokens: TokenStream2 = input.tokens[at..dots].iter().cloned().collect();
        let end_tokens: TokenStream2 = input.tokens[end_at..limit].iter().cloned().collect();
        let start_expr = if start_tokens.is_empty() {
            None
        } else {
            Some(Box::new(
                parse_simple_expr(start_tokens.clone(), span).unwrap_or(Expr::Other(start_tokens)),
            ))
        };
        let end = if end_tokens.is_empty() {
            None
        } else {
            Some(Box::new(
                parse_simple_expr(end_tokens.clone(), span).unwrap_or(Expr::Other(end_tokens)),
            ))
        };
        let tokens: TokenStream2 = input.tokens[at..limit].iter().cloned().collect();
        input.pos = limit;
        Ok(Expr::Range(Range {
            start: start_expr,
            end,
            limits: if closed {
                RangeLimits::Closed
            } else {
                RangeLimits::HalfOpen
            },
            tokens,
        }))
    }
}

fn parse_simple_expr(tokens: TokenStream2, span: Span) -> Option<Expr> {
    let vec: Vec<TokenTree> = tokens.clone().into_iter().collect();
    match vec.as_slice() {
        [TokenTree::Literal(lit)] => {
            let raw = lit.to_string();
            if is_string_lit(&raw) {
                let mut sub = ParseStream::new(tokens.clone(), span);
                return sub.parse::<LitStr>().ok().map(|lit| Expr::Lit(Lit::Str(lit)));
            }
            if raw.starts_with('\'') {
                let mut sub = ParseStream::new(tokens.clone(), span);
                return sub.parse::<LitChar>().ok().map(|lit| Expr::Lit(Lit::Char(lit)));
            }
            let mut sub = ParseStream::new(tokens.clone(), span);
            return sub.parse::<LitInt>().ok().map(|lit| Expr::Lit(Lit::Int(lit)));
        }
        [TokenTree::Ident(i)] if i == "true" || i == "false" => {
            Some(Expr::Lit(Lit::Bool(LitBool {
                value: i == "true",
                span,
            })))
        }
        _ => {
            let mut sub = ParseStream::new(tokens.clone(), span);
            if let Ok(path) = sub.parse::<Path>() {
                if sub.is_empty() {
                    return Some(Expr::Path(path));
                }
            }
            None
        }
    }
}

/// A comma-separated list from inside a nested meta group.
pub struct Punctuated<T, P> {
    pub list: Vec<T>,
    _marker: PhantomData<P>,
}

impl<T, P> Default for Punctuated<T, P> {
    fn default() -> Self {
        Self::new()
    }
}

impl<T, P> Punctuated<T, P> {
    pub fn new() -> Self {
        Self {
            list: Vec::new(),
            _marker: PhantomData,
        }
    }

    pub fn iter(&self) -> std::slice::Iter<'_, T> {
        self.list.iter()
    }

    pub fn into_iter(self) -> std::vec::IntoIter<T> {
        self.list.into_iter()
    }

    pub fn first(&self) -> Option<&T> {
        self.list.first()
    }

    pub fn get(&self, at: usize) -> Option<&T> {
        self.list.get(at)
    }

    pub fn len(&self) -> usize {
        self.list.len()
    }

    pub fn is_empty(&self) -> bool {
        self.list.is_empty()
    }
}

impl<T: Parse> Punctuated<T, token::Comma> {
    pub fn parse_terminated(input: &ParseStream<'_>) -> Result<Self> {
        Self::parse_terminated_with(input, T::parse)
    }

    pub fn parse_terminated_with(
        input: &ParseStream<'_>,
        parse: fn(&mut ParseStream<'_>) -> Result<T>,
    ) -> Result<Self> {
        let mut list = Vec::new();
        let mut input = input.clone();
        while !input.is_empty() {
            list.push(parse(&mut input)?);
            if input.peek(token::Comma) {
                input.pos += 1;
            } else if !input.is_empty() {
                return Err(input.error("expected `,`"));
            }
        }
        Ok(Self {
            list,
            _marker: PhantomData,
        })
    }
}

/// The nested-meta view of one `#[arg(...)]` entry.
#[derive(Clone)]
pub struct Meta<'a> {
    /// The tokens after the key: either `= value` or a parenthesized group.
    pub input: ParseStream<'a>,
    pub path: MetaPath,
    value: Option<TokenStream2>,
    full_span: Span,
    end_span: Span,
}

impl<'a> Meta<'a> {
    pub fn new(item: &winnow_syn::attrs::MetaItem) -> Self {
        let value = item.value.clone();
        let mut input_tokens = TokenStream2::new();
        if let Some(tokens) = &value {
            let is_group = matches!(
                tokens.clone().into_iter().next(),
                Some(TokenTree::Group(g)) if g.delimiter() == Delimiter::Parenthesis
            );
            if !is_group {
                input_tokens.extend(std::iter::once(TokenTree::Punct(proc_macro2::Punct::new(
                    '=',
                    proc_macro2::Spacing::Alone,
                ))));
            }
            input_tokens.extend(tokens.clone());
        }
        let end_span = value
            .as_ref()
            .and_then(|tokens| tokens.clone().into_iter().last())
            .map(|tt| tt.span())
            .unwrap_or(item.name.span());
        let input = ParseStream::new(input_tokens, item.name.span());
        Self {
            input,
            path: MetaPath {
                ident: item.name.clone(),
            },
            value,
            full_span: item.span,
            end_span,
        }
    }

    pub fn is(&self, name: &str) -> bool {
        self.path.is_ident(name)
    }

    pub fn value(&self) -> Result<ParseStream<'a>> {
        match &self.value {
            Some(tokens)
                if !matches!(
                    tokens.clone().into_iter().next(),
                    Some(TokenTree::Group(g)) if g.delimiter() == Delimiter::Parenthesis
                ) =>
            {
                Ok(ParseStream::new(tokens.clone(), self.path.ident.span()))
            }
            _ => Err(error(self.path.ident.span(), "expected a value")),
        }
    }

    pub fn span(&self) -> Span {
        self.path.ident.span()
    }

    pub fn full_span(&self) -> Span {
        self.full_span
    }

    pub fn end_span(&self) -> Span {
        self.end_span
    }

    pub fn error(&self, message: impl Into<winnow_syn::SharedStr>) -> Error {
        error(self.full_span, message)
    }

    pub fn error_ranged(&self, message: impl Into<winnow_syn::SharedStr>) -> Error {
        error_ranged(self.path.ident.span(), self.end_span(), message)
    }

    /// Advance past a leading `=` if one is present.
    pub fn take_eq(&mut self) -> bool {
        if self.input.peek(token::Eq) {
            self.input.pos += 1;
            true
        } else {
            false
        }
    }
}

#[derive(Clone)]
pub struct MetaPath {
    ident: Ident,
}

impl MetaPath {
    pub fn is_ident(&self, name: &str) -> bool {
        self.ident == name
    }
}

pub trait MetaExt {
    fn parse_nested_meta<F>(&self, f: F) -> Result<()>
    where
        F: FnMut(Meta<'_>) -> Result<()>;
}

impl MetaExt for winnow_syn::attrs::Attribute {
    fn parse_nested_meta<F>(&self, mut f: F) -> Result<()>
    where
        F: FnMut(Meta<'_>) -> Result<()>,
    {
        for item in &self.meta {
            f(Meta::new(item))?;
        }
        Ok(())
    }
}

/// Read a comma-separated list of string literals from a meta value.
pub fn string_list(tokens: &TokenStream2, span: Span) -> Result<Vec<LitStr>> {
    let input = ParseStream::new(tokens.clone(), span);
    let list = Punctuated::<LitStr, token::Comma>::parse_terminated(&input)?;
    Ok(list.list)
}
