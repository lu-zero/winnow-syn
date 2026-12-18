//! Feature `meta`: first-class nested meta and the full attribute surface.
//!
//! `attrs.rs` keeps the small, frozen API the rest of the crate uses.  This
//! module adds the richer forms without changing it: qualified attribute
//! paths, doc comments, `cfg_attr`, tool/inner attributes, derive helper
//! attributes and a nested-meta AST with expression values.  Every node keeps
//! its original tokens so codegen can emit them verbatim.

pub use crate::attrs::{attr_path, AttrPath};
use crate::attrs::{
    consumed_span, raw_until_comma_closure, string_list_tokens, unquote, unquote_char,
};
use crate::*;
use proc_macro2::{Punct, Spacing};
use quote::ToTokens;

#[cfg(feature = "meta-derive")]
mod config;

/// The `meta-derive` configuration layer.
#[cfg(feature = "meta-derive")]
pub use config::*;

/// `#` vs `#!`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AttrStyle {
    Outer,
    Inner,
}

/// What kind of value a `key = value` entry carries.
#[derive(Debug, Clone)]
pub enum MetaValueKind {
    /// A string literal, already unquoted (raw strings and escapes handled).
    Str(SharedStr),
    /// Another literal, kept as source text.
    Lit(String),
    /// A delimited group (`(...)`, `[...]`, `{...}`), tokens kept verbatim.
    Group(Delimiter),
    /// A parsed expression (only with feature `expr`).
    #[cfg(feature = "expr")]
    Expr(Box<crate::expr::Expr>),
    /// Anything outside the subset, kept verbatim.
    Opaque,
}

/// A `key = value` value: parsed view plus the untouched original tokens.
#[derive(Debug, Clone)]
pub struct MetaValue {
    /// The exact source tokens, for `quote!` emission.
    pub tokens: TokenStream,
    pub kind: MetaValueKind,
}

impl MetaValue {
    pub fn as_str(&self) -> Option<&str> {
        match &self.kind {
            MetaValueKind::Str(s) => Some(s),
            _ => None,
        }
    }

    /// Decode a character literal such as `short = 'o'`.
    pub fn as_char(&self) -> Option<char> {
        unquote_char(&self.tokens)
    }

    /// Decode a parenthesised, comma-separated list of string literals such as
    /// `alias("a", "b")`.  Every element must be a string literal.
    pub fn as_str_list(&self) -> Option<Vec<SharedStr>> {
        string_list_tokens(&self.tokens)
    }

    /// Parse the value into typed atoms (strings, chars, ints, bools, paths and
    /// expression tokens), accepting a trailing comma.
    pub fn atoms(&self) -> Result<Vec<MetaAtom>> {
        MetaValueCursor::from_value(self).parse_terminated(MetaValueCursor::next_atom)
    }

    /// Like [`MetaValue::atoms`], but returns `None` instead of a parse error.
    pub fn as_atoms(&self) -> Option<Vec<MetaAtom>> {
        self.atoms().ok()
    }

    #[cfg(feature = "expr")]
    pub fn as_expr(&self) -> Option<&crate::expr::Expr> {
        match &self.kind {
            MetaValueKind::Expr(e) => Some(e),
            _ => None,
        }
    }

    /// The value as one typed literal, when it is exactly one.
    pub fn lit(&self) -> Option<crate::grammar::Lit> {
        let tokens = token_vec(self.tokens.clone());
        let mut input = crate::Tokens::new(&tokens);
        let lit = crate::grammar::lit(&mut input).ok()?;
        input.is_empty().then_some(lit)
    }

    /// Reads the value as `T`, when it has that shape.
    pub fn from_meta<T: FromMeta>(&self) -> Option<T> {
        T::from_meta(self)
    }

    pub fn span(&self) -> Span {
        self.tokens
            .clone()
            .into_iter()
            .next()
            .map(|tt: TokenTree| tt.span())
            .unwrap_or_else(Span::call_site)
    }

    /// Span covering every token of the value, not just the first one.
    pub fn full_span(&self) -> Span {
        crate::attrs::span_over(&token_vec(self.tokens.clone()))
    }
}

/// A type that can be read from a [`MetaValue`] or a [`NestedMeta`].
///
/// The base method converts a bare value, and defaults to `None` for a type
/// that only reads words or lists.  With `meta-derive`, the trait also has
/// [`from_nested_meta`](FromMeta::from_nested_meta), which dispatches on a whole
/// entry, and [`from_none`](FromMeta::from_none), [`from_word`](FromMeta::from_word),
/// [`from_list`](FromMeta::from_list) and [`from_value`](FromMeta::from_value) to override.
pub trait FromMeta: Sized {
    /// The value, when it has the right shape.
    ///
    /// The default is `None`, for types that only read words or lists.
    fn from_meta(_value: &MetaValue) -> Option<Self> {
        None
    }

    /// The fallback for an absent entry (darling's `from_none`).
    #[cfg(feature = "meta-derive")]
    fn from_none() -> Option<Self> {
        None
    }

    /// Parses one whole nested meta entry (`flag`, `key = value` or
    /// `key(...)`), dispatching on its kind and attaching its span to errors.
    #[cfg(feature = "meta-derive")]
    fn from_nested_meta(meta: &NestedMeta) -> std::result::Result<Self, ConfigError> {
        let result = match &meta.kind {
            NestedMetaKind::Flag => Self::from_word(),
            NestedMetaKind::Value(value) => Self::from_value(value),
            NestedMetaKind::List(items) => Self::from_list(items),
            NestedMetaKind::WherePredicates(_) | NestedMetaKind::Opaque(_) => {
                Err(ConfigError::unsupported_format("meta"))
            }
        };
        result.map_err(|error| error.with_span_span(meta.full_span))
    }

    /// Parses a bare word such as `into` in `#[builder(into)]`.
    #[cfg(feature = "meta-derive")]
    fn from_word() -> std::result::Result<Self, ConfigError> {
        Err(ConfigError::unsupported_format("word"))
    }

    /// Parses the entries of `key(...)`.
    #[cfg(feature = "meta-derive")]
    fn from_list(items: &[NestedMeta]) -> std::result::Result<Self, ConfigError> {
        let _ = items;
        Err(ConfigError::unsupported_format("list"))
    }

    /// Parses `key = value`.
    #[cfg(feature = "meta-derive")]
    fn from_value(value: &MetaValue) -> std::result::Result<Self, ConfigError> {
        let _ = value;
        Err(ConfigError::unexpected_type("value"))
    }
}

impl FromMeta for crate::grammar::Lit {
    fn from_meta(value: &MetaValue) -> Option<Self> {
        value.lit()
    }
}

impl FromMeta for Ident {
    fn from_meta(value: &MetaValue) -> Option<Self> {
        match token_vec(value.tokens.clone()).as_slice() {
            [TokenTree::Ident(ident)] => Some(ident.clone()),
            _ => None,
        }
    }

    #[cfg(feature = "meta-derive")]
    fn from_value(value: &MetaValue) -> std::result::Result<Self, crate::meta::ConfigError> {
        if let Some(text) = value.as_str() {
            let not_an_ident = || {
                crate::meta::ConfigError::custom(format!("`{text}` is not an identifier"))
                    .with_span_span(value.span())
            };
            let tokens = text.parse::<TokenStream>().map_err(|_| not_an_ident())?;
            let mut tokens = tokens.into_iter();
            return match (tokens.next(), tokens.next()) {
                (Some(TokenTree::Ident(mut ident)), None) => {
                    ident.set_span(value.span());
                    Ok(ident)
                }
                _ => Err(not_an_ident()),
            };
        }
        <Self as FromMeta>::from_meta(value).ok_or_else(|| {
            crate::meta::ConfigError::unexpected_type("identifier").with_span_span(value.span())
        })
    }
}

#[cfg(feature = "derive")]
impl FromMeta for crate::derive::Visibility {
    fn from_meta(value: &MetaValue) -> Option<Self> {
        Self::try_from(value.tokens.clone()).ok()
    }

    #[cfg(feature = "meta-derive")]
    fn from_value(value: &MetaValue) -> std::result::Result<Self, crate::meta::ConfigError> {
        let tokens = match value.as_str() {
            Some(text) => text.parse::<TokenStream>().map_err(|_| {
                crate::meta::ConfigError::custom(format!("`{text}` is not a visibility"))
                    .with_span_span(value.span())
            })?,
            None => value.tokens.clone(),
        };
        Self::try_from(tokens).map_err(crate::meta::ConfigError::from)
    }
}

#[cfg(feature = "expr")]
impl FromMeta for crate::expr::Expr {
    fn from_meta(value: &MetaValue) -> Option<Self> {
        value
            .as_expr()
            .cloned()
            .or_else(|| crate::expr::parse_expr(value.tokens.clone()).ok())
    }

    #[cfg(feature = "meta-derive")]
    fn from_value(value: &MetaValue) -> std::result::Result<Self, crate::meta::ConfigError> {
        <Self as FromMeta>::from_meta(value).ok_or_else(|| {
            crate::meta::ConfigError::unexpected_type("expression").with_span_span(value.span())
        })
    }
}

/// A typed, token-preserving atom parsed from a meta value.
///
/// Expression-shaped values (closures, macros, compound expressions) are kept
/// as raw tokens so a derive can still emit them verbatim.
#[derive(Debug, Clone)]
pub enum MetaAtom {
    /// A string literal, decoded (raw strings and escapes included).
    Str(SharedStr),
    /// A character literal, decoded.
    Char(char),
    /// An integer literal, kept as source text (suffix included).
    Int(String),
    /// `true` or `false`.
    Bool(bool),
    /// A `::`-separated path, kept as source text.
    Path(String),
    /// A closure, macro call or other expression, kept verbatim.
    Expr(TokenStream),
}

impl MetaAtom {
    pub fn as_str(&self) -> Option<&str> {
        match self {
            MetaAtom::Str(s) => Some(s),
            _ => None,
        }
    }

    pub fn as_char(&self) -> Option<char> {
        match self {
            MetaAtom::Char(c) => Some(*c),
            _ => None,
        }
    }

    pub fn as_int(&self) -> Option<&str> {
        match self {
            MetaAtom::Int(text) => Some(text),
            _ => None,
        }
    }

    pub fn as_bool(&self) -> Option<bool> {
        match self {
            MetaAtom::Bool(value) => Some(*value),
            _ => None,
        }
    }

    pub fn as_path(&self) -> Option<&str> {
        match self {
            MetaAtom::Path(path) => Some(path),
            _ => None,
        }
    }

    pub fn as_expr(&self) -> Option<&TokenStream> {
        match self {
            MetaAtom::Expr(tokens) => Some(tokens),
            _ => None,
        }
    }
}

/// An incremental cursor over one meta value's tokens.
///
/// Each `next_*` call parses exactly one element and advances only on success;
/// `parse_terminated` consumes a comma-separated list (a trailing comma is
/// allowed).  Commas inside `|a, b|` closure parameters and angle-bracketed
/// generic arguments do not terminate an element.
#[derive(Debug, Clone)]
pub struct MetaValueCursor {
    tokens: Vec<TokenTree>,
    pos: usize,
}

impl MetaValueCursor {
    pub fn new(tokens: TokenStream) -> Self {
        Self {
            tokens: token_vec(tokens),
            pos: 0,
        }
    }

    pub fn from_value(value: &MetaValue) -> Self {
        Self::new(value.tokens.clone())
    }

    pub fn is_empty(&self) -> bool {
        self.pos >= self.tokens.len()
    }

    pub fn position(&self) -> usize {
        self.pos
    }

    pub fn remaining(&self) -> &[TokenTree] {
        &self.tokens[self.pos..]
    }

    pub fn peek(&self) -> Option<&TokenTree> {
        self.tokens.get(self.pos)
    }

    /// Parse one atom without consuming it.
    pub fn peek_atom(&self) -> Option<MetaAtom> {
        self.try_atom().ok().map(|(atom, _)| atom)
    }

    pub fn next_atom(&mut self) -> Result<MetaAtom> {
        let (atom, used) = self.try_atom()?;
        self.pos += used;
        Ok(atom)
    }

    pub fn next_str(&mut self) -> Result<SharedStr> {
        let (atom, used) = self.try_atom()?;
        match atom {
            MetaAtom::Str(s) => {
                self.pos += used;
                Ok(s)
            }
            _ => Err(value_error(self.remaining(), "string literal")),
        }
    }

    pub fn next_char(&mut self) -> Result<char> {
        let (atom, used) = self.try_atom()?;
        match atom {
            MetaAtom::Char(c) => {
                self.pos += used;
                Ok(c)
            }
            _ => Err(value_error(self.remaining(), "character literal")),
        }
    }

    pub fn next_int(&mut self) -> Result<String> {
        let (atom, used) = self.try_atom()?;
        match atom {
            MetaAtom::Int(text) => {
                self.pos += used;
                Ok(text)
            }
            _ => Err(value_error(self.remaining(), "integer literal")),
        }
    }

    pub fn next_bool(&mut self) -> Result<bool> {
        let (atom, used) = self.try_atom()?;
        match atom {
            MetaAtom::Bool(value) => {
                self.pos += used;
                Ok(value)
            }
            _ => Err(value_error(self.remaining(), "`true` or `false`")),
        }
    }

    pub fn next_path(&mut self) -> Result<String> {
        let (atom, used) = self.try_atom()?;
        match atom {
            MetaAtom::Path(path) => {
                self.pos += used;
                Ok(path)
            }
            _ => Err(value_error(self.remaining(), "path")),
        }
    }

    pub fn next_expr(&mut self) -> Result<TokenStream> {
        let (atom, used) = self.try_atom()?;
        match atom {
            MetaAtom::Expr(tokens) => {
                self.pos += used;
                Ok(tokens)
            }
            _ => Err(value_error(self.remaining(), "expression")),
        }
    }

    /// Parse one element and consume its trailing comma, when present.
    pub fn next_terminated<T>(
        &mut self,
        mut parse: impl FnMut(&mut Self) -> Result<T>,
    ) -> Result<T> {
        let value = parse(self)?;
        if self.peek().is_some_and(|tt| is_punct(tt, ',')) {
            self.pos += 1;
        }
        Ok(value)
    }

    /// Parse a comma-terminated list.  A lone parenthesised or bracketed group
    /// is unwrapped, so `alias("a", "b")` yields two atoms.
    pub fn parse_terminated<T>(
        &mut self,
        mut parse: impl FnMut(&mut Self) -> Result<T>,
    ) -> Result<Vec<T>> {
        let mut out = Vec::new();
        for mut element in self.take_elements() {
            if !element.is_empty() {
                out.push(parse(&mut element)?);
            }
        }
        Ok(out)
    }

    fn try_atom(&self) -> Result<(MetaAtom, usize)> {
        parse_meta_atom(self.remaining())
    }

    /// Split the remaining tokens into comma-terminated elements.  This is
    /// deliberately non-generic so it can unwrap nested groups without
    /// recursively instantiating the generic `parse_terminated`.
    fn take_elements(&mut self) -> Vec<MetaValueCursor> {
        if self.tokens.len() - self.pos == 1 {
            let only = self.tokens[self.pos].clone();
            if let TokenTree::Group(g) = only {
                if matches!(g.delimiter(), Delimiter::Parenthesis | Delimiter::Bracket) {
                    let mut sub = MetaValueCursor {
                        tokens: token_vec(g.stream()),
                        pos: 0,
                    };
                    self.pos += 1;
                    return sub.take_elements();
                }
            }
        }
        let mut parts = Vec::new();
        while !self.is_empty() {
            let (_, used) = take_value_tokens(self.remaining());
            if used == 0 {
                break;
            }
            parts.push(MetaValueCursor {
                tokens: self.tokens[self.pos..self.pos + used].to_vec(),
                pos: 0,
            });
            self.pos += used;
            if self.peek().is_some_and(|tt| is_punct(tt, ',')) {
                self.pos += 1;
            }
        }
        parts
    }
}

fn value_error(input: &[TokenTree], expected: &'static str) -> SpanError {
    SpanError::at(&input, expected)
}

/// Consume one value's tokens up to a top-level comma.  Closure parameter
/// commas (`|a, b|`) and commas inside angle brackets are not separators.
fn take_value_tokens(input: &[TokenTree]) -> (TokenStream, usize) {
    let before = input.len();
    let mut sub = input;
    let tokens = raw_until_comma_closure(&mut sub);
    (tokens, before - sub.len())
}

/// Render a pure `::`-separated path, or `None` when tokens are something else.
fn path_text(tokens: &[TokenTree]) -> Option<String> {
    let mut out = String::new();
    let mut i = 0;
    if tokens.len() >= 2 && is_punct(&tokens[0], ':') && is_punct(&tokens[1], ':') {
        out.push_str("::");
        i = 2;
    }
    loop {
        let TokenTree::Ident(id) = tokens.get(i)? else {
            return None;
        };
        out.push_str(&id.to_string());
        i += 1;
        if i + 1 < tokens.len() && is_punct(&tokens[i], ':') && is_punct(&tokens[i + 1], ':') {
            out.push_str("::");
            i += 2;
            continue;
        }
        break;
    }
    (i == tokens.len()).then_some(out)
}

/// Parse one typed atom from the start of `input`, returning it and the number
/// of tokens consumed.
fn parse_meta_atom(input: &[TokenTree]) -> Result<(MetaAtom, usize)> {
    if input.is_empty() {
        return Err(value_error(input, "value"));
    }
    let (value, used) = take_value_tokens(input);
    let flat = &input[..used];
    let atom = if let [TokenTree::Literal(lit)] = flat {
        let text = lit.to_string();
        if is_string_text(&text) {
            MetaAtom::Str(unquote(&value).unwrap_or_else(|| SharedStr::Owned(text)))
        } else if text.starts_with('\'') {
            let ch = unquote_char(&value).ok_or_else(|| value_error(input, "character literal"))?;
            MetaAtom::Char(ch)
        } else if text.chars().next().is_some_and(|c| c.is_ascii_digit()) {
            MetaAtom::Int(text)
        } else {
            MetaAtom::Expr(value)
        }
    } else if let Some(path) = path_text(flat) {
        match path.as_str() {
            "true" if used == 1 => MetaAtom::Bool(true),
            "false" if used == 1 => MetaAtom::Bool(false),
            _ => MetaAtom::Path(path),
        }
    } else {
        MetaAtom::Expr(value)
    };
    Ok((atom, used))
}

/// A single nested meta entry: `flag`, `key = value` or `key(...)`.
#[derive(Debug, Clone)]
pub struct NestedMeta {
    /// The (possibly qualified) key, e.g. `serde::rename`.
    pub path: AttrPath,
    pub kind: NestedMetaKind,
    /// The exact source tokens of this entry, for `quote!` emission.
    pub raw: TokenStream,
    /// Span of the key, kept for compatibility.
    pub span: Span,
    /// Span covering the whole entry (`flag`, `key = value` or `key(...)`).
    pub full_span: Span,
}

/// The nested form of a meta item.
///
/// The tokens are always kept; when the nested grammar cannot read them, the
/// kind is [`NestedMetaKind::Opaque`] instead of the original one.
impl From<crate::attrs::MetaItem> for NestedMeta {
    fn from(item: crate::attrs::MetaItem) -> Self {
        let raw = item.to_token_stream();
        let all = token_vec(raw.clone());
        let mut input = Tokens::new(&all);
        if let Ok(meta) = nested_meta_tokens(&mut input) {
            if input.is_empty() {
                return meta;
            }
        }
        NestedMeta {
            path: item.path,
            kind: NestedMetaKind::Opaque(raw.clone()),
            raw,
            span: item.span,
            full_span: item.span,
        }
    }
}

/// The meta item form of a nested entry, when its tokens are one.
///
/// This is the lossy direction: a [`NestedMetaKind::WherePredicates`] becomes a
/// plain list (its typed predicates are gone), and a [`NestedMetaKind::Opaque`]
/// entry that is not a meta item is an error.
impl TryFrom<NestedMeta> for crate::attrs::MetaItem {
    type Error = SpanError;

    fn try_from(meta: NestedMeta) -> std::result::Result<Self, SpanError> {
        let all = token_vec(meta.raw);
        let mut input = Tokens::new(&all);
        let item = crate::attrs::entry(&mut input)?;
        if !input.is_empty() {
            let rest = input.peek_finish();
            return Err(SpanError::at(&rest, "end of meta item").cut());
        }
        Ok(item)
    }
}

#[derive(Debug, Clone)]
pub enum NestedMetaKind {
    Flag,
    Value(MetaValue),
    /// `key(a, b = c, d(...))`, parsed recursively.
    List(Vec<NestedMeta>),
    /// A bound-style list such as `bound(T: Clone, U: Send)`, parsed with the
    /// shared where-predicate grammar.  Only available with `generics`; the
    /// original tokens remain available in the enclosing [`NestedMeta::raw`].
    #[cfg(feature = "generics")]
    WherePredicates(Vec<crate::generics::WherePredicate>),
    /// An entry that is not a meta item, e.g. a `bound(T: Clone)` predicate.
    /// Its tokens remain available in `raw`.
    Opaque(TokenStream),
}

impl NestedMeta {
    /// The key, if it is not qualified.
    pub fn ident(&self) -> Option<&Ident> {
        self.path.ident()
    }

    /// The where predicates inside a `bound(...)`-style entry, when the
    /// `generics` feature is on.  The raw tokens of the entry are always kept
    /// in [`NestedMeta::raw`] for verbatim code generation.
    #[cfg(feature = "generics")]
    pub fn where_predicates(&self) -> Option<&[crate::generics::WherePredicate]> {
        match &self.kind {
            NestedMetaKind::WherePredicates(predicates) => Some(predicates),
            _ => None,
        }
    }

    /// Parse the parenthesised contents of any `key(...)` entry as where
    /// predicates, even when the entry was parsed as a generic [`NestedMetaKind::List`].
    /// Returns `None` when the contents are not a where-predicate list.
    #[cfg(feature = "generics")]
    pub fn as_where_predicates(&self) -> Option<Vec<crate::generics::WherePredicate>> {
        if let Some(predicates) = self.where_predicates() {
            return Some(predicates.to_vec());
        }
        let mut paren = None;
        for tt in self.raw.clone() {
            if let TokenTree::Group(g) = tt {
                if g.delimiter() == Delimiter::Parenthesis {
                    paren = Some(g);
                    break;
                }
            }
        }
        let group = paren?;
        let inner = token_vec(group.stream());
        let mut input = Tokens::new(&inner);
        let predicates = crate::generics::where_predicates_tokens(&mut input).ok()?;
        input.is_empty().then_some(predicates)
    }

    pub fn is(&self, name: &str) -> bool {
        self.path.is(name)
    }

    pub fn is_flag(&self) -> bool {
        matches!(self.kind, NestedMetaKind::Flag)
    }

    pub fn value(&self) -> Option<&MetaValue> {
        match &self.kind {
            NestedMetaKind::Value(v) => Some(v),
            _ => None,
        }
    }

    pub fn items(&self) -> Option<&[NestedMeta]> {
        match &self.kind {
            NestedMetaKind::List(items) => Some(items),
            _ => None,
        }
    }

    /// The value as one typed literal, when it is exactly one.
    pub fn lit(&self) -> Option<crate::grammar::Lit> {
        self.value().and_then(MetaValue::lit)
    }

    /// Reads the value as `T`, when it has that shape.
    pub fn from_meta<T: FromMeta>(&self) -> Option<T> {
        self.value().and_then(T::from_meta)
    }

    /// The meta item form of this entry, when it is one.
    pub fn as_meta_item(&self) -> Result<crate::attrs::MetaItem> {
        self.clone().try_into()
    }

    pub fn value_str(&self) -> Option<&str> {
        self.value().and_then(MetaValue::as_str)
    }

    /// Decode a character literal value such as `short = 'o'`.
    pub fn as_char(&self) -> Option<char> {
        self.value().and_then(MetaValue::as_char)
    }

    /// Decode a parenthesised string-literal list such as `alias("a", "b")`.
    pub fn as_str_list(&self) -> Option<Vec<SharedStr>> {
        self.value().and_then(MetaValue::as_str_list)
    }

    /// Span covering all tokens of this entry, not just the key.
    pub fn full_span(&self) -> Span {
        self.full_span
    }

    #[cfg(feature = "expr")]
    pub fn as_expr(&self) -> Option<&crate::expr::Expr> {
        self.value().and_then(MetaValue::as_expr)
    }

    /// Every identifier appearing in this entry, including nested groups.
    pub fn idents(&self) -> Vec<Ident> {
        let mut out = Vec::new();
        push_idents(&self.raw, &mut out);
        out
    }

    pub fn span(&self) -> Span {
        self.span
    }
}

/// Parse one nested meta entry.
pub fn nested_meta(input: &mut Input<'_>) -> Result<NestedMeta> {
    crate::tokens::borrowed(input, nested_meta_tokens)
}

pub(crate) fn nested_meta_tokens(input: &mut Tokens<'_>) -> Result<NestedMeta> {
    let start = input.peek_finish();
    let span = span_of(input);
    let path = crate::grammar::name(input)?;
    let kind = if first_is(input, '=') {
        input.next_token();
        NestedMetaKind::Value(meta_value_tokens(input)?)
    } else if matches!(
        input.first(),
        Some(TokenTree::Group(g)) if g.delimiter() == Delimiter::Parenthesis
    ) {
        let TokenTree::Group(group) = input.first().unwrap() else {
            unreachable!()
        };
        let group = group.clone();
        input.next_token();
        let inner = token_vec(group.stream());
        // The cascade: a bound predicate wins over a meta list, and a meta
        // list that is not consumed fully falls back to an opaque group.
        #[cfg(feature = "generics")]
        let bound_predicates =
            if path.is("bound") || path.is("serialize_bound") || path.is("deserialize_bound") {
                let mut sub = Tokens::new(&inner);
                crate::generics::where_predicates_tokens(&mut sub)
                    .ok()
                    .filter(|predicates| sub.is_empty() && !predicates.is_empty())
            } else {
                None
            };
        #[cfg(feature = "generics")]
        let kind = match bound_predicates {
            Some(predicates) => NestedMetaKind::WherePredicates(predicates),
            None => nested_meta_list_kind(&Tokens::new(&inner), &group),
        };
        #[cfg(not(feature = "generics"))]
        let kind = nested_meta_list_kind(&Tokens::new(&inner), &group);
        kind
    } else {
        // A flag, or a where-predicate-like entry (`T: Clone`) that is not a
        // meta item at all.  Keep the leftover tokens rather than rejecting.
        let rest = crate::tokens::raw_until_comma(input)?;
        if rest.is_empty() {
            NestedMetaKind::Flag
        } else {
            NestedMetaKind::Opaque(rest)
        }
    };
    let raw = consumed_tokens(start, input.peek_finish());
    let full_span = consumed_span(start, input.peek_finish());
    Ok(NestedMeta {
        path,
        kind,
        raw,
        span,
        full_span,
    })
}

/// Classify the contents of a `key(...)` entry.  Meta-list syntax wins; when
/// the contents are not meta items (e.g. `alias("a", "b")`) the group is kept
/// verbatim as a `MetaValueKind::Group` value so typed accessors can read it.
fn nested_meta_list_kind(inner: &Tokens<'_>, group: &Group) -> NestedMetaKind {
    let mut sub = inner.clone();
    match nested_meta_list_tokens(&mut sub) {
        Ok(items) if sub.is_empty() => NestedMetaKind::List(items),
        _ => {
            let mut tokens = TokenStream::new();
            tokens.extend(std::iter::once(TokenTree::Group(group.clone())));
            NestedMetaKind::Value(MetaValue {
                tokens,
                kind: MetaValueKind::Group(group.delimiter()),
            })
        }
    }
}

/// Parse a comma-separated nested meta list (trailing comma allowed).
pub fn nested_meta_list(input: &mut Input<'_>) -> Result<Vec<NestedMeta>> {
    crate::tokens::borrowed(input, nested_meta_list_tokens)
}

pub(crate) fn nested_meta_list_tokens(input: &mut Tokens<'_>) -> Result<Vec<NestedMeta>> {
    let mut out = Vec::new();
    while !input.is_empty() {
        out.push(nested_meta_tokens(input)?);
        if first_is(input, ',') {
            input.next_token();
        } else if !input.is_empty() {
            return Err(SpanError::at(input, "`,`"));
        }
    }
    Ok(out)
}

/// Parse a standalone nested meta list from a token stream.
pub fn parse_nested_meta(tokens: TokenStream) -> Result<Vec<NestedMeta>> {
    crate::parse_stream_tokens(tokens, nested_meta_list_tokens)
}

/// What a recovering meta parse read, and what it skipped.
#[derive(Debug, Clone, Default)]
pub struct RecoveredMeta {
    /// The entries that parsed.
    pub entries: Vec<NestedMeta>,
    /// The errors of the entries that were skipped, with their spans.
    pub errors: Vec<SpanError>,
}

/// Parse a nested meta list, skipping entries that do not parse instead of
/// failing.  For IDE completion; [`parse_nested_meta`] stays strict.
pub fn nested_meta_list_recovering(input: &mut Input<'_>) -> RecoveredMeta {
    let mut tokens = Tokens::new(input);
    let out = nested_meta_list_recovering_tokens(&mut tokens);
    *input = tokens.peek_finish();
    out
}

fn nested_meta_list_recovering_tokens(input: &mut Tokens<'_>) -> RecoveredMeta {
    let mut out = RecoveredMeta::default();
    while !input.is_empty() {
        if first_is(input, ',') {
            input.next_token();
            continue;
        }
        let start = input.clone();
        match nested_meta_tokens(input) {
            Ok(entry) => out.entries.push(entry),
            Err(error) => {
                out.errors.push(error);
                *input = start;
                let _ = crate::tokens::raw_until_comma(input);
                if first_is(input, ',') {
                    input.next_token();
                }
            }
        }
    }
    out
}

/// [`nested_meta_list_recovering`] on a whole token stream.
pub fn parse_nested_meta_recovering(tokens: TokenStream) -> RecoveredMeta {
    let tokens = crate::flatten_invisible_groups(tokens);
    let all = token_vec(tokens);
    nested_meta_list_recovering_tokens(&mut Tokens::new(&all))
}

/// Parse a value up to the next top-level comma, deriving a typed view from
/// the original tokens.  An `expr` failure is never fatal: the raw tokens are
/// kept as `Opaque` so codegen can still emit them.
pub(crate) fn meta_value_tokens(input: &mut Tokens<'_>) -> Result<MetaValue> {
    let start = input.peek_finish();
    let tokens = crate::attrs::raw_until_comma_closure_tokens(input);
    let flat = &start[..start.len() - input.len()];
    let kind = if let [TokenTree::Literal(lit)] = flat {
        let text = lit.to_string();
        if is_string_text(&text) {
            MetaValueKind::Str(unquote(&tokens).unwrap_or_else(|| SharedStr::Owned(text)))
        } else {
            MetaValueKind::Lit(text)
        }
    } else if let [TokenTree::Group(g)] = flat {
        MetaValueKind::Group(g.delimiter())
    } else if flat.is_empty() {
        MetaValueKind::Opaque
    } else {
        #[cfg(feature = "expr")]
        {
            let mut sub = Tokens::new(flat);
            match crate::expr::expr_tokens(&mut sub) {
                Ok(e) if sub.is_empty() => MetaValueKind::Expr(Box::new(e)),
                _ => MetaValueKind::Opaque,
            }
        }
        #[cfg(not(feature = "expr"))]
        {
            MetaValueKind::Opaque
        }
    };
    Ok(MetaValue { tokens, kind })
}

/// Tool attributes namespaced by an external tool, e.g. `#[rustfmt::skip]`.
pub const TOOL_NAMES: &[&str] = &["rustfmt", "clippy"];
/// Inner attributes that configure lint levels or features.
pub const INNER_TOOL_NAMES: &[&str] = &["feature", "allow", "warn", "deny", "forbid"];
/// Helper attribute names commonly declared by deser-style derives.
pub const DEFAULT_HELPERS: &[&str] = &["deser", "serde"];

/// What a parsed attribute was recognised as.
#[derive(Debug, Clone)]
pub enum AttrForm {
    Normal,
    /// `#[doc = "..."]` (including `///` comments, which lex to this form).
    Doc(String),
    /// `#[cfg_attr(pred, attr, attr)]`, with nested attributes parsed.
    CfgAttr(CfgAttr),
    /// A tool attribute (`#[rustfmt::skip]`, `#![feature(...)]`, lint inner attrs).
    Tool,
    /// An attribute whose first path segment was declared as a derive helper.
    DeriveHelper,
}

/// A parsed `cfg_attr(...)` predicate and its nested attributes.
#[derive(Debug, Clone)]
pub struct CfgAttr {
    /// The raw predicate tokens, e.g. `all(unix, feature = "x")`.
    pub predicate: TokenStream,
    pub attrs: Vec<Attr>,
    pub span: Span,
}

impl CfgAttr {
    /// Typed view of [`CfgAttr::predicate`].  The raw tokens stay untouched;
    /// predicates outside the cfg grammar produce [`CfgPredicateKind::Opaque`].
    pub fn typed_predicate(&self) -> CfgPredicate {
        parse_cfg_predicate(self.predicate.clone())
    }
}

/// A configuration predicate, parsed from the first argument of `cfg_attr`
/// (or from a `cfg(...)` list).
///
/// Every node keeps its exact source tokens in `raw`, so a caller can still
/// emit the predicate verbatim while inspecting its structure.
#[derive(Debug, Clone)]
pub struct CfgPredicate {
    pub kind: CfgPredicateKind,
    pub raw: TokenStream,
    pub span: Span,
}

#[derive(Debug, Clone)]
pub enum CfgPredicateKind {
    /// A bare flag: `unix`, `windows`, `test`.
    Flag(Ident),
    /// `feature = "std"`, `target_arch = "aarch64"`, etc.  The value keeps
    /// its raw tokens and its typed [`MetaValueKind`] view.
    Eq {
        key: Ident,
        eq: Span,
        value: MetaValue,
    },
    /// `all(a, b, ...)`.
    All(Vec<CfgPredicate>),
    /// `any(a, b, ...)`.
    Any(Vec<CfgPredicate>),
    /// `not(a)`.
    Not(Box<CfgPredicate>),
    /// Predicate syntax outside the recognised grammar; raw tokens preserved.
    Opaque,
}

impl CfgPredicate {
    pub fn span(&self) -> Span {
        self.span
    }

    /// Every identifier in the predicate, including nested ones.
    pub fn idents(&self) -> Vec<Ident> {
        let mut out = Vec::new();
        self.collect_idents(&mut out);
        out
    }

    fn collect_idents(&self, out: &mut Vec<Ident>) {
        match &self.kind {
            CfgPredicateKind::Flag(i) | CfgPredicateKind::Eq { key: i, .. } => out.push(i.clone()),
            CfgPredicateKind::All(preds) | CfgPredicateKind::Any(preds) => {
                for p in preds {
                    p.collect_idents(out);
                }
            }
            CfgPredicateKind::Not(p) => p.collect_idents(out),
            CfgPredicateKind::Opaque => push_idents(&self.raw, out),
        }
    }

    /// The unquoted value of a `key = "value"` predicate.
    pub fn value_str(&self) -> Option<&str> {
        match &self.kind {
            CfgPredicateKind::Eq { value, .. } => value.as_str(),
            _ => None,
        }
    }

    /// The sub-predicates of `all(...)` / `any(...)`, or the single child of `not(...)`.
    pub fn children(&self) -> &[CfgPredicate] {
        match &self.kind {
            CfgPredicateKind::All(preds) | CfgPredicateKind::Any(preds) => preds,
            CfgPredicateKind::Not(p) => std::slice::from_ref(p),
            _ => &[],
        }
    }
}

/// Parse one configuration predicate.
///
/// Grammar: `ident`, `ident = value`, `all(pred, ...)`, `any(pred, ...)` and
/// `not(pred)`.  Unknown forms are returned as [`CfgPredicateKind::Opaque`]
/// with their tokens intact rather than rejected, matching the crate's
/// subset philosophy.
pub fn cfg_predicate(input: &mut Input<'_>) -> Result<CfgPredicate> {
    crate::tokens::borrowed(input, cfg_predicate_tokens)
}

pub(crate) fn cfg_predicate_tokens(input: &mut Tokens<'_>) -> Result<CfgPredicate> {
    let start = input.peek_finish();
    let span = span_of(input);
    if let Some(TokenTree::Ident(i)) = input.first() {
        let keyword = i.to_string();
        if matches!(keyword.as_str(), "all" | "any" | "not")
            && matches!(input.get(1), Some(TokenTree::Group(g)) if g.delimiter() == Delimiter::Parenthesis)
        {
            let Some(TokenTree::Group(group)) = input.get(1) else {
                unreachable!()
            };
            let inner = token_vec(group.stream());
            let mut sub = Tokens::new(&inner);
            let predicates = cfg_predicate_list_tokens(&mut sub)?;
            if keyword == "not" && predicates.len() != 1 {
                return Err(SpanError::at(&inner, "one predicate in `not(...)`"));
            }
            input.next_token();
            input.next_token();
            let kind = match keyword.as_str() {
                "all" => CfgPredicateKind::All(predicates),
                "any" => CfgPredicateKind::Any(predicates),
                _ => CfgPredicateKind::Not(Box::new(
                    predicates.into_iter().next().expect("one predicate"),
                )),
            };
            return Ok(CfgPredicate {
                kind,
                raw: consumed_tokens(start, input.peek_finish()),
                span,
            });
        }
        let key = i.clone();
        let mut probe = input.clone();
        probe.next_token();
        if first_is(&probe, '=') {
            let eq = probe[0].span();
            probe.next_token();
            let value = meta_value_tokens(&mut probe)?;
            *input = probe;
            return Ok(CfgPredicate {
                kind: CfgPredicateKind::Eq { key, eq, value },
                raw: consumed_tokens(start, input.peek_finish()),
                span,
            });
        }
        input.next_token();
        return Ok(CfgPredicate {
            kind: CfgPredicateKind::Flag(key),
            raw: consumed_tokens(start, input.peek_finish()),
            span,
        });
    }
    // Anything else is kept verbatim; consume up to a list separator so a
    // caller can keep parsing sibling predicates.
    let raw = crate::tokens::raw_until_comma(input)?;
    Ok(CfgPredicate {
        kind: CfgPredicateKind::Opaque,
        raw,
        span,
    })
}

/// The predicates of an `all(...)` / `any(...)` / `not(...)`, separated by
/// commas; empty entries are skipped as the old split left them.
fn cfg_predicate_list_tokens(input: &mut Tokens<'_>) -> Result<Vec<CfgPredicate>> {
    let mut predicates = Vec::new();
    loop {
        while matches!(input.first(), Some(tt) if is_punct(tt, ',')) {
            input.next_token();
        }
        if input.is_empty() {
            break;
        }
        predicates.push(cfg_predicate_tokens(input)?);
        if input.is_empty() {
            break;
        }
        if matches!(input.first(), Some(tt) if is_punct(tt, ',')) {
            input.next_token();
        } else {
            return Err(SpanError::at(input, "end of cfg predicate"));
        }
    }
    Ok(predicates)
}

/// Parse a standalone predicate token stream, falling back to `Opaque` rather
/// than returning an error for syntax outside the cfg grammar.
pub fn parse_cfg_predicate(tokens: TokenStream) -> CfgPredicate {
    let all = token_vec(crate::flatten_invisible_groups(tokens.clone()));
    let mut input = Tokens::new(&all);
    match cfg_predicate_tokens(&mut input) {
        Ok(pred) if input.is_empty() => pred,
        _ => CfgPredicate {
            kind: CfgPredicateKind::Opaque,
            raw: tokens,
            span: all
                .first()
                .map(TokenTree::span)
                .unwrap_or_else(Span::call_site),
        },
    }
}

/// A full attribute: style, path, nested meta, recognised form and raw tokens.
#[derive(Debug, Clone)]
pub struct Attr {
    pub style: AttrStyle,
    pub path: AttrPath,
    pub meta: Vec<NestedMeta>,
    pub form: AttrForm,
    /// The exact `#`/`#!` `[...]` tokens, for `quote!` emission.
    pub raw: TokenStream,
    pub span: Span,
}

impl Attr {
    pub fn is(&self, name: &str) -> bool {
        self.path.is(name)
    }

    pub fn is_inner(&self) -> bool {
        self.style == AttrStyle::Inner
    }

    pub fn doc_text(&self) -> Option<&str> {
        match &self.form {
            AttrForm::Doc(s) => Some(s),
            _ => None,
        }
    }

    pub fn cfg_attr(&self) -> Option<&CfgAttr> {
        match &self.form {
            AttrForm::CfgAttr(c) => Some(c),
            _ => None,
        }
    }

    /// Typed view of this attribute's `cfg_attr` predicate, if it has one.
    pub fn cfg_predicate(&self) -> Option<CfgPredicate> {
        self.cfg_attr().map(CfgAttr::typed_predicate)
    }

    /// True when the first path segment is one of the declared helper names.
    pub fn is_helper(&self, declared: &[&str]) -> bool {
        self.path
            .first()
            .is_some_and(|i| declared.iter().any(|d| i == d))
    }

    pub fn idents(&self) -> Vec<Ident> {
        let mut out = self.path.idents();
        for item in &self.meta {
            out.extend(item.idents());
        }
        if let Some(cfg) = self.cfg_attr() {
            push_idents(&cfg.predicate, &mut out);
            for attr in &cfg.attrs {
                out.extend(attr.idents());
            }
        }
        out
    }

    pub fn span(&self) -> Span {
        self.span
    }
}

/// Parse one attribute, marking first path segments in `helpers` as derive
/// helper attributes.
pub fn attr_with_helpers(input: &mut Input<'_>, helpers: &[&str]) -> Result<Attr> {
    let mut tokens = Tokens::new(input);
    let out = attr_with_helpers_tokens(&mut tokens, helpers);
    *input = tokens.peek_finish();
    out
}

pub(crate) fn attr_with_helpers_tokens(input: &mut Tokens<'_>, helpers: &[&str]) -> Result<Attr> {
    let start = input.peek_finish();
    let Some(TokenTree::Punct(hash)) = input.first() else {
        return Err(SpanError::at(input, "`#[...]`"));
    };
    if hash.as_char() != '#' {
        return Err(SpanError::at(input, "`#[...]`"));
    }
    let span = hash.span();
    input.next_token();
    let style = if first_is(input, '!') {
        input.next_token();
        AttrStyle::Inner
    } else {
        AttrStyle::Outer
    };
    let group: Group = match input.first() {
        Some(TokenTree::Group(group)) if group.delimiter() == Delimiter::Bracket => {
            let group = group.clone();
            input.next_token();
            group
        }
        _ => return Err(SpanError::at(input, "token")),
    };
    let inner = token_vec(group.stream());
    let mut sub = Tokens::new(&inner);
    let path = crate::grammar::name(&mut sub)?;

    let mut meta = Vec::new();
    let mut form = AttrForm::Normal;

    if path.is("cfg_attr") {
        // `cfg_attr(pred, attr, ...)` is one parenthesised group; split the
        // group's *contents* on top-level commas.
        let TokenTree::Group(args) = sub
            .first()
            .ok_or_else(|| SpanError::at(&sub, "`cfg_attr(...)`"))?
        else {
            return Err(SpanError::at(&sub, "`cfg_attr(...)`"));
        };
        let args = token_vec(args.stream());
        let parts = comma_ranges(&args);
        let Some((predicate, nested)) = parts.split_first() else {
            return Err(SpanError::at(&args, "`cfg_attr` predicate"));
        };
        sub.next_slice(sub.len());
        let predicate: TokenStream = args[predicate.clone()].iter().cloned().collect();
        let mut attrs = Vec::new();
        for range in nested {
            let part = &args[range.clone()];
            if part.is_empty() {
                continue; // trailing comma
            }
            let mut wrapped = TokenStream::new();
            wrapped.extend([
                TokenTree::Punct(Punct::new('#', Spacing::Alone)),
                TokenTree::Group(Group::new(
                    Delimiter::Bracket,
                    part.iter().cloned().collect(),
                )),
            ]);
            let wrapped = token_vec(wrapped);
            attrs.push(attr_with_helpers_tokens(
                &mut Tokens::new(&wrapped),
                helpers,
            )?);
        }
        form = AttrForm::CfgAttr(CfgAttr {
            predicate,
            attrs,
            span,
        });
    } else if first_is(&sub, '=') {
        // `#[doc = "..."]` and `#[serde::rename = "..."]`.
        let name = path
            .segments
            .last()
            .cloned()
            .ok_or_else(|| SpanError::at(input, "attribute name"))?;
        sub.next_token();
        let value = meta_value_tokens(&mut sub)?;
        meta.push(NestedMeta {
            path: name.into(),
            kind: NestedMetaKind::Value(value),
            raw: consumed_tokens(&inner, sub.peek_finish()),
            span,
            full_span: consumed_span(&inner, sub.peek_finish()),
        });
    } else if matches!(
        sub.first(),
        Some(TokenTree::Group(g)) if g.delimiter() == Delimiter::Parenthesis
    ) {
        let TokenTree::Group(g) = sub.first().unwrap() else {
            unreachable!()
        };
        let g = g.clone();
        sub.next_token();
        let inner2 = token_vec(g.stream());
        let mut sub2 = Tokens::new(&inner2);
        meta = nested_meta_list_tokens(&mut sub2)?;
        if !sub2.is_empty() {
            return Err(SpanError::at(&sub2, "end of attribute"));
        }
    } else if !sub.is_empty() {
        meta = nested_meta_list_tokens(&mut sub)?;
    }

    if !sub.is_empty() {
        return Err(SpanError::at(&sub, "end of attribute"));
    }

    if matches!(form, AttrForm::Normal) {
        form = recognise(&path, &meta, style, helpers);
    }
    let raw = consumed_tokens(start, input.peek_finish());
    Ok(Attr {
        style,
        path,
        meta,
        form,
        raw,
        span,
    })
}

/// Parse one attribute without a declared helper list.
pub fn attr(input: &mut Input<'_>) -> Result<Attr> {
    attr_with_helpers(input, &[])
}

/// Parse all leading attributes, threading a declared helper-name list through
/// nested `cfg_attr` attributes as well.
pub fn attrs_with_helpers(input: &mut Input<'_>, helpers: &[&str]) -> Result<Vec<Attr>> {
    let mut tokens = Tokens::new(input);
    let out = attrs_with_helpers_tokens(&mut tokens, helpers);
    *input = tokens.peek_finish();
    out
}

fn attrs_with_helpers_tokens(input: &mut Tokens<'_>, helpers: &[&str]) -> Result<Vec<Attr>> {
    let mut out = Vec::new();
    while matches!(input.first(), Some(TokenTree::Punct(p)) if p.as_char() == '#') {
        out.push(attr_with_helpers_tokens(input, helpers)?);
    }
    Ok(out)
}

/// Parse all leading attributes.
pub fn attrs(input: &mut Input<'_>) -> Result<Vec<Attr>> {
    attrs_with_helpers(input, &[])
}

/// Parse a standalone attribute token stream.
pub fn parse_attr(tokens: TokenStream) -> Result<Attr> {
    crate::parse_stream_tokens(tokens, |input: &mut Tokens<'_>| {
        attr_with_helpers_tokens(input, &[])
    })
}

/// Parse a standalone list of attributes.
pub fn parse_attrs(tokens: TokenStream) -> Result<Vec<Attr>> {
    crate::parse_stream_tokens(tokens, |input: &mut Tokens<'_>| {
        attrs_with_helpers_tokens(input, &[])
    })
}

fn recognise(path: &AttrPath, meta: &[NestedMeta], style: AttrStyle, helpers: &[&str]) -> AttrForm {
    if path.is("doc") {
        if let Some(text) = meta.first().and_then(NestedMeta::value_str) {
            return AttrForm::Doc(text.to_string());
        }
    }
    let first = path.first().map(Ident::to_string).unwrap_or_default();
    if TOOL_NAMES.contains(&first.as_str())
        || (style == AttrStyle::Inner && INNER_TOOL_NAMES.contains(&first.as_str()))
    {
        return AttrForm::Tool;
    }
    if helpers.iter().any(|h| first == *h) {
        return AttrForm::DeriveHelper;
    }
    AttrForm::Normal
}

fn first_is(input: &[TokenTree], c: char) -> bool {
    input.first().is_some_and(|tt| is_punct(tt, c))
}

fn is_punct(tt: &TokenTree, c: char) -> bool {
    matches!(tt, TokenTree::Punct(p) if p.as_char() == c)
}

fn span_of(input: &[TokenTree]) -> Span {
    input
        .first()
        .map(|tt: &TokenTree| tt.span())
        .unwrap_or_else(Span::call_site)
}

fn consumed_tokens(start: &[TokenTree], rest: &[TokenTree]) -> TokenStream {
    start[..start.len() - rest.len()].iter().cloned().collect()
}

fn is_string_text(text: &str) -> bool {
    text.starts_with('"') || text.starts_with("r\"") || text.starts_with("r#")
}

fn push_idents(tokens: &TokenStream, out: &mut Vec<Ident>) {
    for tt in tokens.clone() {
        match tt {
            TokenTree::Ident(i) => out.push(i),
            TokenTree::Group(g) => push_idents(&g.stream(), out),
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn list(src: &str) -> Vec<NestedMeta> {
        parse_nested_meta(src.parse().unwrap()).unwrap()
    }

    /// Parse leading attributes even when an item follows them.
    fn leading(src: &str, helpers: &[&str]) -> Vec<Attr> {
        let tokens: TokenStream = src.parse().unwrap();
        let all = token_vec(tokens);
        let mut input: Input<'_> = &all;
        attrs_with_helpers(&mut input, helpers).unwrap()
    }

    #[test]
    fn flags_values_and_lists() {
        let items =
            list("rename = \"x\", skip, bound(T: Clone, skip), default = concat!(\"a\", \"b\"),");
        assert_eq!(items.len(), 4);
        assert!(items[0].is("rename"));
        assert_eq!(items[0].value_str(), Some("x"));
        assert!(items[1].is_flag());
        let group = items[2].items().expect("nested list");
        assert_eq!(group.len(), 2);
        assert_eq!(group[0].ident().unwrap().to_string(), "T");
        assert!(group[1].is_flag());
        assert_eq!(
            items[3].value().unwrap().tokens.to_string(),
            "concat ! (\"a\" , \"b\")"
        );
        assert_eq!(items[0].raw.to_string(), "rename = \"x\"");
    }

    #[test]
    fn values_have_typed_views() {
        use crate::grammar::Lit;
        let items = list("s = \"x\", c = 'y', i = 1u8, b = true, p = path, e = 1 + 2");
        assert!(matches!(items[0].lit(), Some(Lit::Str { .. })));
        assert!(matches!(items[1].lit(), Some(Lit::Char { .. })));
        assert!(matches!(items[2].lit(), Some(Lit::Int(_))));
        assert!(matches!(
            items[3].lit(),
            Some(Lit::Bool { value: true, .. })
        ));
        assert!(items[4].lit().is_none());
        assert!(items[5].lit().is_none());

        let ident: Ident = items[4].from_meta().unwrap();
        assert_eq!(ident.to_string(), "path");
        let lit: Lit = items[2].from_meta().unwrap();
        assert!(matches!(lit, Lit::Int(_)));

        #[cfg(feature = "expr")]
        {
            let expr: crate::expr::Expr = items[5].from_meta().unwrap();
            assert!(matches!(expr, crate::expr::Expr::Binary { .. }), "{expr:?}");
        }

        #[cfg(feature = "derive")]
        {
            let items = list("v = pub(crate)");
            let vis: crate::derive::Visibility = items[0].from_meta().unwrap();
            assert!(vis.is_restricted());
            assert_eq!(vis.path.unwrap().idents()[0].to_string(), "crate");
        }
    }

    #[cfg(feature = "meta-derive")]
    #[test]
    fn a_string_value_must_lex_as_the_type_it_claims() {
        let items = list("name = \"3x\", vis = \"\\\\\"");
        assert!(<Ident as FromMeta>::from_nested_meta(&items[0]).is_err());
        #[cfg(feature = "derive")]
        assert!(<crate::derive::Visibility as FromMeta>::from_nested_meta(&items[1]).is_err());
    }

    #[test]
    fn recovering_keeps_valid_entries() {
        let source = "a, = 3, b(c), d = 1, [what]";
        assert!(parse_nested_meta(source.parse().unwrap()).is_err());
        let recovered = parse_nested_meta_recovering(source.parse().unwrap());
        let names: Vec<String> = recovered
            .entries
            .iter()
            .map(|entry| entry.path.to_string())
            .collect();
        assert_eq!(names, ["a", "b", "d"]);
        assert_eq!(recovered.errors.len(), 2);
    }

    #[test]
    fn meta_items_and_nested_meta_convert() {
        use crate::attrs::{attributes, MetaItem, MetaKind};
        let all = token_vec("#[a(b = 1, c)]".parse().unwrap());
        let attrs = attributes(&mut all.as_slice()).unwrap();
        let item = attrs[0].meta_item().unwrap();
        let nested: NestedMeta = item.clone().into();
        assert_eq!(nested.path.to_string(), "a");
        let NestedMetaKind::List(entries) = &nested.kind else {
            panic!("{:?}", nested.kind)
        };
        assert_eq!(entries.len(), 2);
        assert_eq!(entries[0].path.to_string(), "b");
        assert!(matches!(entries[1].kind, NestedMetaKind::Flag));

        let back: MetaItem = nested.as_meta_item().unwrap();
        assert_eq!(
            back.to_token_stream().to_string(),
            item.to_token_stream().to_string()
        );
        assert!(matches!(back.kind, MetaKind::List(_)));

        let bound = list("bound(T: Clone)").remove(0);
        let item = bound.as_meta_item().unwrap();
        assert!(matches!(item.kind, MetaKind::List(_)));

        let opaque = list("T: Clone").remove(0);
        assert!(matches!(opaque.kind, NestedMetaKind::Opaque(_)));
        assert!(opaque.as_meta_item().is_err());

        let value: NestedMeta = list("x = 3").remove(0);
        let item: MetaItem = value.try_into().unwrap();
        assert!(matches!(item.kind, MetaKind::Value(_)));
    }

    #[test]
    fn qualified_meta_paths() {
        let items = list("serde::rename = \"x\", ::a::b::flag");
        assert_eq!(items[0].path.to_string(), "serde::rename");
        assert!(items[0].ident().is_none());
        assert_eq!(items[0].value_str(), Some("x"));
        assert_eq!(items[1].path.to_string(), "::a::b::flag");
        assert!(items[1].is_flag());
    }

    #[cfg(feature = "expr")]
    #[test]
    fn expression_values() {
        let items = list("default = -1, other = MY_CONST, macro = concat!(\"a\", \"b\")");
        assert!(matches!(
            items[0].as_expr(),
            Some(crate::expr::Expr::Unary { op: '-', .. })
        ));
        assert!(matches!(
            items[1].as_expr(),
            Some(crate::expr::Expr::Path(_))
        ));
        // Raw tokens survive for every value, whatever the expr subset does.
        assert_eq!(items[0].value().unwrap().tokens.to_string(), "- 1");
        assert_eq!(
            items[2].value().unwrap().tokens.to_string(),
            "concat ! (\"a\" , \"b\")"
        );
    }

    #[test]
    fn attr_styles_doc_and_tool_forms() {
        let attrs = leading(
            "#![allow(dead_code)] #[doc = \" hello \\n world \"] #[rustfmt::skip] struct X;",
            &[],
        );
        assert_eq!(attrs.len(), 3);
        assert!(attrs[0].is_inner());
        assert!(matches!(attrs[0].form, AttrForm::Tool));
        assert_eq!(attrs[1].doc_text(), Some(" hello \n world "));
        assert_eq!(attrs[2].path.to_string(), "rustfmt::skip");
        assert!(!attrs[2].is("skip"));
        assert!(matches!(attrs[2].form, AttrForm::Tool));
        assert!(attrs[1].raw.to_string().starts_with("# [doc"));
    }

    #[test]
    fn cfg_attr_nested_attributes() {
        let attrs = leading(
            "#[cfg_attr(all(unix, feature = \"x\"), serde(rename = \"y\"), doc = \"z\")] struct X;",
            &[],
        );
        assert_eq!(attrs.len(), 1);
        let cfg = attrs[0].cfg_attr().expect("cfg_attr form");
        assert_eq!(cfg.predicate.to_string(), "all (unix , feature = \"x\")");
        assert_eq!(cfg.attrs.len(), 2);
        assert_eq!(cfg.attrs[0].path.to_string(), "serde");
        assert_eq!(cfg.attrs[0].meta[0].value_str(), Some("y"));
        assert_eq!(cfg.attrs[1].doc_text(), Some("z"));
    }

    #[test]
    fn typed_cfg_predicates() {
        let attrs = leading(
            "#[cfg_attr(all(unix, feature = \"x\", not(windows)), serde(rename = \"y\"))] struct X;",
            &[],
        );
        let cfg = attrs[0].cfg_attr().expect("cfg_attr form");
        let pred = cfg.typed_predicate();
        match &pred.kind {
            CfgPredicateKind::All(parts) => {
                assert_eq!(parts.len(), 3);
                assert!(matches!(&parts[0].kind, CfgPredicateKind::Flag(i) if i == "unix"));
                match &parts[1].kind {
                    CfgPredicateKind::Eq { key, value, .. } => {
                        assert_eq!(key, "feature");
                        assert_eq!(value.as_str(), Some("x"));
                    }
                    other => panic!("expected = predicate, got {other:?}"),
                }
                assert!(matches!(
                    &parts[2].kind,
                    CfgPredicateKind::Not(child)
                        if matches!(&child.kind, CfgPredicateKind::Flag(i) if i == "windows")
                ));
            }
            other => panic!("expected all(...), got {other:?}"),
        }
        // Raw tokens survive alongside the typed view.
        assert_eq!(
            cfg.predicate.to_string(),
            "all (unix , feature = \"x\" , not (windows))"
        );
        assert_eq!(pred.raw.to_string(), cfg.predicate.to_string());
        let names: Vec<String> = pred.idents().into_iter().map(|i| i.to_string()).collect();
        // Combinators `all`/`not` are not identifiers in the typed view.
        assert_eq!(names, ["unix", "feature", "windows"]);
        assert!(attrs[0].cfg_predicate().is_some());
    }

    #[test]
    fn cfg_predicate_any_and_opaque_fallback() {
        let pred = parse_cfg_predicate("any(target_os = \"linux\", test)".parse().unwrap());
        match &pred.kind {
            CfgPredicateKind::Any(parts) => {
                assert_eq!(parts.len(), 2);
                assert_eq!(parts[0].value_str(), Some("linux"));
                assert!(matches!(&parts[1].kind, CfgPredicateKind::Flag(i) if i == "test"));
            }
            other => panic!("expected any(...), got {other:?}"),
        }
        assert_eq!(pred.children().len(), 2);

        let weird = "my_tool(1 + 2)";
        let opaque = parse_cfg_predicate(weird.parse().unwrap());
        assert!(matches!(opaque.kind, CfgPredicateKind::Opaque));
        // `TokenStream::to_string` spaces out punctuation.
        assert_eq!(opaque.raw.to_string(), "my_tool (1 + 2)");
        assert_eq!(
            opaque.idents(),
            vec![Ident::new("my_tool", Span::call_site())]
        );
    }

    #[cfg(feature = "generics")]
    #[test]
    fn typed_bound_predicates() {
        let items = list("bound(T: Clone, U: Send), serialize_bound(V: 'static), other(a, b)");
        let first = &items[0];
        let predicates = first.where_predicates().expect("typed bound");
        assert_eq!(predicates.len(), 2);
        assert_eq!(predicates[0].bounded.idents()[0].to_string(), "T");
        assert_eq!(predicates[1].bounded.idents()[0].to_string(), "U");
        // The raw form is still available for codegen.
        assert_eq!(first.raw.to_string(), "bound (T : Clone , U : Send)");
        assert!(items[1].where_predicates().is_some());
        // A list that is not a where list keeps the generic nested-meta form,
        // but is still inspectable on demand.
        assert!(items[2].where_predicates().is_none());
        assert!(items[2].as_where_predicates().is_none());
        // A `bound` path that is not a where list falls through to the meta list.
        let bound_list = list("bound(a, b)").remove(0);
        assert!(bound_list.where_predicates().is_none());
        assert!(matches!(bound_list.kind, NestedMetaKind::List(_)));
    }

    #[test]
    fn inner_cfg_attr_and_group_values() {
        let attrs = leading(
            "#![cfg_attr(unix, feature = \"x\",)] #[foo(bar = [1, 2])] struct X;",
            &[],
        );
        assert_eq!(attrs.len(), 2);
        let cfg = attrs[0].cfg_attr().expect("inner cfg_attr");
        assert!(attrs[0].is_inner());
        assert_eq!(cfg.predicate.to_string(), "unix");
        assert_eq!(cfg.attrs.len(), 1);
        assert_eq!(cfg.attrs[0].path.to_string(), "feature");
        assert_eq!(cfg.attrs[0].meta[0].value_str(), Some("x"));
        assert!(matches!(
            attrs[1].meta[0].value().unwrap().kind,
            MetaValueKind::Group(Delimiter::Bracket)
        ));
        let idents: Vec<String> = attrs[1].idents().iter().map(ToString::to_string).collect();
        assert_eq!(idents, vec!["foo", "bar"]);
    }

    #[test]
    fn helper_attributes_and_raw_preservation() {
        let tokens = "#[deser(crate = foo::bar)] #[serde::rename = \"x\"] struct X;"
            .parse()
            .unwrap();
        let all = token_vec(tokens);
        let mut input: Input<'_> = &all;
        let attrs = attrs_with_helpers(&mut input, &["deser"]).unwrap();
        assert_eq!(attrs.len(), 2);
        assert!(matches!(attrs[0].form, AttrForm::DeriveHelper));
        assert!(attrs[0].is_helper(&["deser"]));
        assert_eq!(attrs[0].path.to_string(), "deser");
        assert_eq!(
            attrs[0].meta[0].value().unwrap().tokens.to_string(),
            "foo :: bar"
        );
        assert_eq!(attrs[1].path.to_string(), "serde::rename");
        assert_eq!(attrs[1].meta[0].value_str(), Some("x"));
        assert_eq!(input[0].to_string(), "struct");
        assert_eq!(attrs[0].raw.to_string(), "# [deser (crate = foo :: bar)]");
    }

    #[test]
    fn meta_value_escapes_chars_and_literal_lists() {
        let items = list(
            "name = \"a\\x41\\u{42}\", short = '\\u{6F}', alias(\"x\", \"y\\x21\"), \
             hidden_alias(\"z\",), nope(1, 2)",
        );
        assert_eq!(items[0].value_str(), Some("aAB"));
        let value = items[1].value().expect("char value");
        assert_eq!(value.as_char(), Some('o'));
        assert_eq!(items[1].as_char(), Some('o'));
        assert_eq!(items[2].as_str_list(), Some(vec!["x".into(), "y!".into()]));
        assert_eq!(items[3].as_str_list(), Some(vec!["z".into()]));
        assert_eq!(items[4].as_str_list(), None);
        assert_eq!(items[4].as_char(), None);
    }

    #[test]
    fn nested_meta_full_span_covers_the_value() {
        let items = list("rename = \"x\", alias(\"a\"), skip");
        let span_key = |span: Span| format!("{span:?}");
        let key = items[0].ident().unwrap().span();
        let value = items[0]
            .value()
            .unwrap()
            .tokens
            .clone()
            .into_iter()
            .last()
            .unwrap()
            .span();
        let expected = key.join(value).unwrap_or(key);
        assert_eq!(span_key(items[0].full_span()), span_key(expected));
        assert_eq!(span_key(items[2].full_span()), span_key(items[2].span));
        assert_eq!(
            span_key(items[1].value().unwrap().full_span()),
            span_key(
                items[1]
                    .value()
                    .unwrap()
                    .tokens
                    .clone()
                    .into_iter()
                    .next()
                    .unwrap()
                    .span()
            )
        );
    }

    #[test]
    fn meta_value_cursor_typed_atoms() {
        let items = list(
            "s = \"a\\x21\", c = '\\n', i = 42, b = true, p = foo::Bar, \
             cl = |a, b| a + b, m = concat!(\"a\", \"b\"), aliases(\"x\", \"y\",)",
        );

        let mut cursor = MetaValueCursor::from_value(items[0].value().unwrap());
        assert_eq!(cursor.next_str().unwrap(), "a!");
        assert!(cursor.is_empty());
        // A failed typed parse does not consume the token.
        assert!(cursor.clone().next_int().is_err());

        let mut cursor = MetaValueCursor::from_value(items[1].value().unwrap());
        assert_eq!(cursor.next_char().unwrap(), '\n');
        let mut cursor = MetaValueCursor::from_value(items[2].value().unwrap());
        assert_eq!(cursor.next_int().unwrap(), "42");
        let mut cursor = MetaValueCursor::from_value(items[3].value().unwrap());
        assert_eq!(cursor.next_bool().unwrap(), true);
        let mut cursor = MetaValueCursor::from_value(items[4].value().unwrap());
        assert_eq!(cursor.next_path().unwrap(), "foo::Bar");

        // Closure parameter commas stay inside one expression element.
        let atoms = items[5].value().unwrap().atoms().unwrap();
        assert_eq!(atoms.len(), 1);
        assert!(
            atoms[0]
                .as_expr()
                .unwrap()
                .to_string()
                .contains("| a , b |"),
            "closure tokens: {}",
            atoms[0].as_expr().unwrap()
        );

        // Macro tokens survive verbatim.
        let atoms = items[6].value().unwrap().atoms().unwrap();
        assert_eq!(atoms.len(), 1);
        assert_eq!(
            atoms[0].as_expr().unwrap().to_string(),
            "concat ! (\"a\" , \"b\")"
        );

        // A parenthesised list is split into typed atoms (trailing comma ok).
        let atoms = items[7].value().unwrap().atoms().unwrap();
        assert_eq!(atoms.len(), 2);
        assert_eq!(atoms[0].as_str(), Some("x"));
        assert_eq!(atoms[1].as_str(), Some("y"));
    }

    #[test]
    fn meta_atom_accessors_and_terminated_parse() {
        let value = MetaValueCursor::new("\"s\", 'q', 7, false, a::b".parse().unwrap());
        let atoms = value
            .clone()
            .parse_terminated(MetaValueCursor::next_atom)
            .unwrap();
        assert_eq!(atoms.len(), 5);
        assert_eq!(atoms[0].as_str(), Some("s"));
        assert_eq!(atoms[1].as_char(), Some('q'));
        assert_eq!(atoms[2].as_int(), Some("7"));
        assert_eq!(atoms[3].as_bool(), Some(false));
        assert_eq!(atoms[4].as_path(), Some("a::b"));
        assert!(atoms[0].as_expr().is_none());

        let mut cursor = MetaValueCursor::new("\"first\", \"second\"".parse().unwrap());
        let values = cursor.parse_terminated(MetaValueCursor::next_str).unwrap();
        assert_eq!(values, ["first", "second"]);
        assert!(cursor.is_empty());
    }

    #[test]
    fn cfg_lists_parse_in_place() {
        let pred = parse_cfg_predicate("all(1 + 2, any(unix,), not(windows))".parse().unwrap());
        let CfgPredicateKind::All(parts) = &pred.kind else {
            panic!("expected all(...), got {:?}", pred.kind)
        };
        assert_eq!(parts.len(), 3);
        assert!(matches!(parts[0].kind, CfgPredicateKind::Opaque));
        assert_eq!(parts[0].raw.to_string(), "1 + 2");
        assert!(matches!(&parts[1].kind, CfgPredicateKind::Any(inner) if inner.len() == 1));
        assert!(matches!(&parts[2].kind, CfgPredicateKind::Not(_)));

        let pred = parse_cfg_predicate("all(a,,b,)".parse().unwrap());
        assert!(matches!(&pred.kind, CfgPredicateKind::All(parts) if parts.len() == 2));
    }

    #[test]
    fn not_takes_exactly_one_predicate() {
        let all = token_vec("not(a, b)".parse().unwrap());
        let err = cfg_predicate_tokens(&mut Tokens::new(&all)).unwrap_err();
        assert_eq!(err.expected, "one predicate in `not(...)`");
        let Some(TokenTree::Group(group)) = all.get(1) else {
            panic!("expected the argument group")
        };
        let first = group.stream().into_iter().next().unwrap();
        assert!(crate::error::same_span(err.span, first.span()));

        let all = token_vec("not()".parse().unwrap());
        let err = cfg_predicate_tokens(&mut Tokens::new(&all)).unwrap_err();
        assert_eq!(err.expected, "one predicate in `not(...)`");
        assert!(err.at_end());
        assert!(crate::error::same_span(err.span, Span::call_site()));
    }

    #[test]
    fn entry_points_splice_invisible_groups() {
        // A `$m:meta` fragment arrives as one invisible group.
        let recovered = parse_nested_meta_recovering(crate::test_support::invisible("a, b"));
        assert_eq!(recovered.entries.len(), 2);
        assert!(recovered.errors.is_empty());

        let cfg = parse_cfg_predicate(crate::test_support::invisible("all(unix, test)"));
        assert!(matches!(cfg.kind, CfgPredicateKind::All(_)));
    }
}
