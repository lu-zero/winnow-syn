//! Feature `meta`: first-class nested meta and the full attribute surface.
//!
//! `attrs.rs` keeps the small, frozen API the rest of the crate uses.  This
//! module adds the richer forms without changing it: qualified attribute
//! paths, doc comments, `cfg_attr`, tool/inner attributes, derive helper
//! attributes and a nested-meta AST with expression values.  Every node keeps
//! its original tokens so codegen can emit them verbatim.

use crate::attrs::{
    consumed_span, raw_until_comma_closure, string_list_tokens, unquote, unquote_char,
};
use crate::*;
use proc_macro2::{Punct, Spacing};
use std::fmt;

/// `#` vs `#!`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AttrStyle {
    Outer,
    Inner,
}

/// A possibly qualified attribute path: `deser`, `serde::rename`, `::a::b`.
#[derive(Debug, Clone)]
pub struct AttrPath {
    pub leading_colon: bool,
    pub segments: Vec<Ident>,
    pub span: Span,
}

impl AttrPath {
    /// The last segment — the actual attribute/meta name.
    pub fn name(&self) -> Option<&Ident> {
        self.segments.last()
    }

    pub fn is(&self, name: &str) -> bool {
        self.name().is_some_and(|i| i == name)
    }

    pub fn first(&self) -> Option<&Ident> {
        self.segments.first()
    }

    pub fn idents(&self) -> Vec<Ident> {
        self.segments.clone()
    }
}

impl fmt::Display for AttrPath {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.leading_colon {
            f.write_str("::")?;
        }
        for (n, seg) in self.segments.iter().enumerate() {
            if n > 0 {
                f.write_str("::")?;
            }
            write!(f, "{seg}")?;
        }
        Ok(())
    }
}

/// Parse a `::`-separated attribute (or meta-key) path, with optional leading `::`.
pub fn attr_path(input: &mut Input<'_>) -> PResult<AttrPath> {
    let span = span_of(input);
    let leading_colon = colon2(input);
    if leading_colon {
        *input = &input[2..];
    }
    let mut segments = vec![ident(input)?];
    while colon2(input) {
        *input = &input[2..];
        segments.push(ident(input)?);
    }
    Ok(AttrPath {
        leading_colon,
        segments,
        span,
    })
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
    pub fn atoms(&self) -> PResult<Vec<MetaAtom>> {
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

    pub fn next_atom(&mut self) -> PResult<MetaAtom> {
        let (atom, used) = self.try_atom()?;
        self.pos += used;
        Ok(atom)
    }

    pub fn next_str(&mut self) -> PResult<SharedStr> {
        let (atom, used) = self.try_atom()?;
        match atom {
            MetaAtom::Str(s) => {
                self.pos += used;
                Ok(s)
            }
            _ => Err(value_error(self.remaining(), "string literal")),
        }
    }

    pub fn next_char(&mut self) -> PResult<char> {
        let (atom, used) = self.try_atom()?;
        match atom {
            MetaAtom::Char(c) => {
                self.pos += used;
                Ok(c)
            }
            _ => Err(value_error(self.remaining(), "character literal")),
        }
    }

    pub fn next_int(&mut self) -> PResult<String> {
        let (atom, used) = self.try_atom()?;
        match atom {
            MetaAtom::Int(text) => {
                self.pos += used;
                Ok(text)
            }
            _ => Err(value_error(self.remaining(), "integer literal")),
        }
    }

    pub fn next_bool(&mut self) -> PResult<bool> {
        let (atom, used) = self.try_atom()?;
        match atom {
            MetaAtom::Bool(value) => {
                self.pos += used;
                Ok(value)
            }
            _ => Err(value_error(self.remaining(), "`true` or `false`")),
        }
    }

    pub fn next_path(&mut self) -> PResult<String> {
        let (atom, used) = self.try_atom()?;
        match atom {
            MetaAtom::Path(path) => {
                self.pos += used;
                Ok(path)
            }
            _ => Err(value_error(self.remaining(), "path")),
        }
    }

    pub fn next_expr(&mut self) -> PResult<TokenStream> {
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
        mut parse: impl FnMut(&mut Self) -> PResult<T>,
    ) -> PResult<T> {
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
        mut parse: impl FnMut(&mut Self) -> PResult<T>,
    ) -> PResult<Vec<T>> {
        let mut out = Vec::new();
        for mut element in self.take_elements() {
            if !element.is_empty() {
                out.push(parse(&mut element)?);
            }
        }
        Ok(out)
    }

    fn try_atom(&self) -> PResult<(MetaAtom, usize)> {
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

fn value_error(input: &[TokenTree], expected: &'static str) -> ErrMode<SpanError> {
    ErrMode::Backtrack(SpanError::at(&input, expected))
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
fn parse_meta_atom(input: &[TokenTree]) -> PResult<(MetaAtom, usize)> {
    if input.is_empty() {
        return Err(value_error(input, "value"));
    }
    let (value, used) = take_value_tokens(input);
    let flat: Vec<TokenTree> = value.clone().into_iter().collect();
    let atom = if let [TokenTree::Literal(lit)] = flat.as_slice() {
        let text = lit.to_string();
        let mut stream = TokenStream::new();
        stream.extend(std::iter::once(TokenTree::Literal(lit.clone())));
        if is_string_text(&text) {
            MetaAtom::Str(unquote(&stream).unwrap_or_else(|| SharedStr::Owned(text)))
        } else if text.starts_with('\'') {
            let ch =
                unquote_char(&stream).ok_or_else(|| value_error(input, "character literal"))?;
            MetaAtom::Char(ch)
        } else if text.chars().next().is_some_and(|c| c.is_ascii_digit()) {
            MetaAtom::Int(text)
        } else {
            MetaAtom::Expr(value)
        }
    } else if let Some(path) = path_text(&flat) {
        match path.as_str() {
            "true" if flat.len() == 1 => MetaAtom::Bool(true),
            "false" if flat.len() == 1 => MetaAtom::Bool(false),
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
    pub fn name(&self) -> Option<&Ident> {
        self.path.name()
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
        let mut input: Input<'_> = &inner;
        let predicates = crate::generics::where_predicates(&mut input).ok()?;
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
pub fn nested_meta(input: &mut Input<'_>) -> PResult<NestedMeta> {
    let start = *input;
    let span = span_of(input);
    let path = attr_path(input)?;
    let kind = if first_is(input, '=') {
        *input = &input[1..];
        NestedMetaKind::Value(meta_value(input)?)
    } else if matches!(
        input.first(),
        Some(TokenTree::Group(g)) if g.delimiter() == Delimiter::Parenthesis
    ) {
        let TokenTree::Group(group) = &input[0] else {
            unreachable!()
        };
        let group = group.clone();
        *input = &input[1..];
        let inner = token_vec(group.stream());
        #[cfg(feature = "generics")]
        let mut bound_predicates = None;
        #[cfg(feature = "generics")]
        {
            if path.is("bound") || path.is("serialize_bound") || path.is("deserialize_bound") {
                let mut sub: Input<'_> = &inner;
                if let Ok(predicates) = crate::generics::where_predicates(&mut sub) {
                    if sub.is_empty() && !predicates.is_empty() {
                        bound_predicates = Some(predicates);
                    }
                }
            }
        }
        #[cfg(feature = "generics")]
        let kind = if let Some(predicates) = bound_predicates {
            NestedMetaKind::WherePredicates(predicates)
        } else {
            nested_meta_list_kind(&inner, &group)
        };
        #[cfg(not(feature = "generics"))]
        let kind = nested_meta_list_kind(&inner, &group);
        kind
    } else {
        // A flag, or a where-predicate-like entry (`T: Clone`) that is not a
        // meta item at all.  Keep the leftover tokens rather than rejecting.
        let rest = raw_until_comma(input)?;
        if rest.is_empty() {
            NestedMetaKind::Flag
        } else {
            NestedMetaKind::Opaque(rest)
        }
    };
    let raw = consumed_tokens(start, input);
    let full_span = consumed_span(start, input);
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
fn nested_meta_list_kind(inner: &[TokenTree], group: &Group) -> NestedMetaKind {
    let mut sub: Input<'_> = inner;
    match nested_meta_list(&mut sub) {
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
pub fn nested_meta_list(input: &mut Input<'_>) -> PResult<Vec<NestedMeta>> {
    let mut out = Vec::new();
    while !input.is_empty() {
        out.push(nested_meta(input)?);
        if first_is(input, ',') {
            *input = &input[1..];
        } else if !input.is_empty() {
            return Err(ErrMode::Backtrack(SpanError::at(&*input, "`,")));
        }
    }
    Ok(out)
}

/// Parse a standalone nested meta list from a token stream.
pub fn parse_nested_meta(tokens: TokenStream) -> PResult<Vec<NestedMeta>> {
    parse_stream(tokens, nested_meta_list)
}

/// Parse a value up to the next top-level comma, deriving a typed view from
/// the original tokens.  An `expr` failure is never fatal: the raw tokens are
/// kept as `Opaque` so codegen can still emit them.
fn meta_value(input: &mut Input<'_>) -> PResult<MetaValue> {
    let tokens = raw_until_comma_closure(input);
    let flat = token_vec(tokens.clone());
    let kind = if let [TokenTree::Literal(lit)] = flat.as_slice() {
        let text = lit.to_string();
        if is_string_text(&text) {
            MetaValueKind::Str(unquote(&tokens).unwrap_or_else(|| SharedStr::Owned(text)))
        } else {
            MetaValueKind::Lit(text)
        }
    } else if let [TokenTree::Group(g)] = flat.as_slice() {
        MetaValueKind::Group(g.delimiter())
    } else if flat.is_empty() {
        MetaValueKind::Opaque
    } else {
        #[cfg(feature = "expr")]
        {
            let mut sub: Input<'_> = &flat;
            match crate::expr::expr(&mut sub) {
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
pub fn cfg_predicate(input: &mut Input<'_>) -> PResult<CfgPredicate> {
    let start = *input;
    let span = span_of(input);
    if let Some(TokenTree::Ident(i)) = input.first() {
        let keyword = i.to_string();
        if matches!(keyword.as_str(), "all" | "any" | "not") {
            let probe = &input[1..];
            if let Some(TokenTree::Group(g)) = probe.first() {
                if g.delimiter() == Delimiter::Parenthesis {
                    let group = g.clone();
                    let inner = token_vec(group.stream());
                    let parts = split_commas(&inner);
                    let mut predicates = Vec::new();
                    for part in parts {
                        if part.is_empty() {
                            continue;
                        }
                        let mut sub: Input<'_> = &part;
                        let pred = cfg_predicate(&mut sub)?;
                        if !sub.is_empty() {
                            return Err(ErrMode::Backtrack(SpanError::at(
                                &sub,
                                "end of cfg predicate",
                            )));
                        }
                        predicates.push(pred);
                    }
                    if keyword == "not" && predicates.len() != 1 {
                        return Err(ErrMode::Backtrack(SpanError::at(
                            &inner.as_slice(),
                            "one predicate in `not(...)`",
                        )));
                    }
                    *input = &probe[1..];
                    let kind = match keyword.as_str() {
                        "all" => CfgPredicateKind::All(predicates),
                        "any" => CfgPredicateKind::Any(predicates),
                        _ => CfgPredicateKind::Not(Box::new(predicates.remove(0))),
                    };
                    return Ok(CfgPredicate {
                        kind,
                        raw: consumed_tokens(start, input),
                        span,
                    });
                }
            }
        }
        let key = i.clone();
        let mut probe = &input[1..];
        if first_is(probe, '=') {
            let eq = probe[0].span();
            probe = &probe[1..];
            let value = meta_value(&mut probe)?;
            *input = probe;
            return Ok(CfgPredicate {
                kind: CfgPredicateKind::Eq { key, eq, value },
                raw: consumed_tokens(start, input),
                span,
            });
        }
        *input = &input[1..];
        return Ok(CfgPredicate {
            kind: CfgPredicateKind::Flag(key),
            raw: consumed_tokens(start, input),
            span,
        });
    }
    // Anything else is kept verbatim; consume up to a list separator so a
    // caller can keep parsing sibling predicates.
    let raw = raw_until_comma(input)?;
    Ok(CfgPredicate {
        kind: CfgPredicateKind::Opaque,
        raw,
        span,
    })
}

/// Parse a standalone predicate token stream, falling back to `Opaque` rather
/// than returning an error for syntax outside the cfg grammar.
pub fn parse_cfg_predicate(tokens: TokenStream) -> CfgPredicate {
    let all = token_vec(tokens.clone());
    let mut input: Input<'_> = &all;
    match cfg_predicate(&mut input) {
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
pub fn attr_with_helpers(input: &mut Input<'_>, helpers: &[&str]) -> PResult<Attr> {
    let start = *input;
    let Some(TokenTree::Punct(hash)) = input.first() else {
        return Err(ErrMode::Backtrack(SpanError::at(&*input, "`#[...]`")));
    };
    if hash.as_char() != '#' {
        return Err(ErrMode::Backtrack(SpanError::at(&*input, "`#[...]`")));
    }
    let span = hash.span();
    *input = &input[1..];
    let style = if first_is(input, '!') {
        *input = &input[1..];
        AttrStyle::Inner
    } else {
        AttrStyle::Outer
    };
    let group: Group = any
        .verify_map(|tt: TokenTree| match tt {
            TokenTree::Group(g) if g.delimiter() == Delimiter::Bracket => Some(g),
            _ => None,
        })
        .parse_next(input)?;
    let inner = token_vec(group.stream());
    let mut sub: Input<'_> = &inner;
    let path = attr_path(&mut sub)?;

    let mut meta = Vec::new();
    let mut form = AttrForm::Normal;

    if path.is("cfg_attr") {
        // `cfg_attr(pred, attr, ...)` is one parenthesised group; split the
        // group's *contents* on top-level commas.
        let TokenTree::Group(args) = sub
            .first()
            .ok_or_else(|| ErrMode::Backtrack(SpanError::at(&sub, "`cfg_attr(...)`")))?
        else {
            return Err(ErrMode::Backtrack(SpanError::at(&sub, "`cfg_attr(...)`")));
        };
        let args = token_vec(args.stream());
        let parts = split_commas(&args);
        let Some((predicate, nested)) = parts.split_first() else {
            return Err(ErrMode::Backtrack(SpanError::at(
                &args.as_slice(),
                "`cfg_attr` predicate",
            )));
        };
        sub = &[];
        let predicate: TokenStream = predicate.iter().cloned().collect();
        let mut attrs = Vec::new();
        for part in nested {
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
            attrs.push(parse_stream(wrapped, |i| attr_with_helpers(i, helpers))?);
        }
        form = AttrForm::CfgAttr(CfgAttr {
            predicate,
            attrs,
            span,
        });
    } else if first_is(&sub, '=') {
        // `#[doc = "..."]` and `#[serde::rename = "..."]`.
        let name = path
            .name()
            .cloned()
            .ok_or_else(|| ErrMode::Backtrack(SpanError::at(&*input, "attribute name")))?;
        sub = &sub[1..];
        let value = meta_value(&mut sub)?;
        meta.push(NestedMeta {
            path: AttrPath {
                leading_colon: false,
                segments: vec![name],
                span,
            },
            kind: NestedMetaKind::Value(value),
            raw: consumed_tokens(&inner, sub),
            span,
            full_span: consumed_span(&inner, sub),
        });
    } else if matches!(
        sub.first(),
        Some(TokenTree::Group(g)) if g.delimiter() == Delimiter::Parenthesis
    ) {
        let TokenTree::Group(g) = &sub[0] else {
            unreachable!()
        };
        let g = g.clone();
        sub = &sub[1..];
        let inner2 = token_vec(g.stream());
        let mut sub2: Input<'_> = &inner2;
        meta = nested_meta_list(&mut sub2)?;
        if !sub2.is_empty() {
            return Err(ErrMode::Backtrack(SpanError::at(&sub2, "end of attribute")));
        }
    } else if !sub.is_empty() {
        meta = nested_meta_list(&mut sub)?;
    }

    if !sub.is_empty() {
        return Err(ErrMode::Backtrack(SpanError::at(&sub, "end of attribute")));
    }

    if matches!(form, AttrForm::Normal) {
        form = recognise(&path, &meta, style, helpers);
    }
    let raw = consumed_tokens(start, input);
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
pub fn attr(input: &mut Input<'_>) -> PResult<Attr> {
    attr_with_helpers(input, &[])
}

/// Parse all leading attributes, threading a declared helper-name list through
/// nested `cfg_attr` attributes as well.
pub fn attrs_with_helpers(input: &mut Input<'_>, helpers: &[&str]) -> PResult<Vec<Attr>> {
    let mut out = Vec::new();
    while input.first().is_some_and(|tt| is_punct(tt, '#')) {
        out.push(attr_with_helpers(input, helpers)?);
    }
    Ok(out)
}

/// Parse all leading attributes.
pub fn attrs(input: &mut Input<'_>) -> PResult<Vec<Attr>> {
    attrs_with_helpers(input, &[])
}

/// Parse a standalone attribute token stream.
pub fn parse_attr(tokens: TokenStream) -> PResult<Attr> {
    parse_stream(tokens, attr)
}

/// Parse a standalone list of attributes.
pub fn parse_attrs(tokens: TokenStream) -> PResult<Vec<Attr>> {
    parse_stream(tokens, attrs)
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

fn colon2(input: &[TokenTree]) -> bool {
    input.len() >= 2 && is_punct(&input[0], ':') && is_punct(&input[1], ':')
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
        assert_eq!(group[0].name().unwrap().to_string(), "T");
        assert!(group[1].is_flag());
        assert_eq!(
            items[3].value().unwrap().tokens.to_string(),
            "concat ! (\"a\" , \"b\")"
        );
        assert_eq!(items[0].raw.to_string(), "rename = \"x\"");
    }

    #[test]
    fn qualified_meta_paths() {
        let items = list("serde::rename = \"x\", ::a::b::flag");
        assert_eq!(items[0].path.to_string(), "serde::rename");
        assert_eq!(items[0].name().unwrap().to_string(), "rename");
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
        assert!(attrs[2].is("skip"));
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
        let key = items[0].name().unwrap().span();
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
}
