//! WP6 — Rust items: `use`, `mod`, `extern`, `fn`, `trait`, `impl`, aliases,
//! constants, statics and macros, and whole files ([`File`]).
//!
//! The parser borrows its tokens (`Tokens`) and delegates the layers it does
//! not own: attributes to `crate::attrs`, paths and patterns to
//! `crate::path` / `crate::pat`, types to `crate::ty`, generic parameters and
//! where clauses to `crate::generics`, and `struct` / `enum` / `union` to
//! `crate::derive::derive_input`.  Verbatim token streams are kept alongside
//! the parsed nodes wherever code generation needs the original spelling and
//! spans.

use crate::attrs::{any_attributes_tokens, Attribute};
use crate::derive::DeriveInput;
use crate::generics::{Generics, WhereClause};
use crate::pat::{Pat, PatKind};
use crate::path::Path;
use crate::tokens::{advance, advance_tokens};
use crate::ty::{ty_tokens, Type};
use crate::*;
use proc_macro2::Spacing;
use quote::ToTokens;

// ---------------------------------------------------------------------------
// AST
// ---------------------------------------------------------------------------

/// A whole Rust file: a shebang line, inner attributes and items, like syn's `File`.
#[derive(Debug, Clone)]
pub struct File {
    /// The `#!...` line of a script, with its `#!`.  A [`TokenStream`] has no
    /// comments, so [`parse_file`] leaves it `None`; [`parse_file_str`] reads it.
    pub shebang: Option<String>,
    /// Inner attributes, `#![...]`, before the first item.
    pub attrs: Vec<Attribute>,
    /// The items, in order.
    pub items: Vec<Item>,
}

/// One Rust item, with the tokens of its attributes, visibility and body.
#[derive(Debug, Clone)]
pub struct Item {
    pub span: Span,
    pub attrs: Vec<Attribute>,
    /// `pub`, `pub(crate)`, `pub(in path)` … kept verbatim.
    pub vis: TokenStream,
    /// `default` from specialization (nightly), before a `fn`, `const`, `type` or `impl`.
    pub defaultness: Option<Span>,
    pub kind: ItemKind,
}

#[derive(Debug, Clone)]
pub enum ItemKind {
    Use(UseTree),
    Mod(ModItem),
    ExternCrate(ExternCrate),
    ForeignMod(ForeignMod),
    Fn(FnItem),
    Trait(TraitItem),
    TraitAlias(TraitAlias),
    Impl(ImplItem),
    Type(TypeItem),
    Const(ConstItem),
    Static(StaticItem),
    Macro(MacroItem),
    Macro2(Macro2Item),
    /// `struct`, `enum` and `union`, read by the derive parser.
    Derive(DeriveInput),
    /// Unknown item syntax, preserved token-for-token.
    Verbatim(TokenStream),
}

/// The path prefix of a `use` tree (`::a::b`).
#[derive(Debug, Clone)]
pub struct UsePath {
    pub leading_colon: bool,
    pub segments: Vec<Ident>,
}

impl UsePath {
    pub fn span(&self) -> Span {
        self.segments
            .first()
            .map(Ident::span)
            .unwrap_or_else(Span::call_site)
    }

    /// The path written as a `::`-separated string (no leading `::`).
    pub fn name(&self) -> String {
        let mut name = String::new();
        for (index, segment) in self.segments.iter().enumerate() {
            if index > 0 {
                name.push_str("::");
            }
            name.push_str(&segment.to_string());
        }
        name
    }
}

#[derive(Debug, Clone)]
pub struct UseTree {
    pub span: Span,
    pub kind: UseKind,
}

#[derive(Debug, Clone)]
pub enum UseKind {
    /// `a::b`
    Path(UsePath),
    /// `a::b::*`
    Glob(UsePath),
    /// `a::b as c`
    Rename { path: UsePath, alias: Ident },
    /// `a::self` / `a::self as c`
    SelfAlias { path: UsePath, alias: Option<Ident> },
    /// `a::{b, c::{d, e as f}, self, *}`
    Group { path: UsePath, trees: Vec<UseTree> },
}

impl UseTree {
    pub fn span(&self) -> Span {
        self.span
    }
}

#[derive(Debug, Clone)]
pub struct ModItem {
    pub span: Span,
    pub ident: Ident,
    pub content: ModContent,
}

#[derive(Debug, Clone)]
pub enum ModContent {
    /// `mod foo { … }`
    Inline(Vec<Item>),
    /// `mod foo;` (the file path, if any, lives in `Item::attrs`).
    File,
}

#[derive(Debug, Clone)]
pub struct ExternCrate {
    pub span: Span,
    pub ident: Ident,
    pub rename: Option<Ident>,
}

#[derive(Debug, Clone)]
pub struct ForeignMod {
    pub span: Span,
    pub unsafety: Option<Span>,
    /// The literal from `extern "C" { … }`, if present.
    pub abi: Option<Literal>,
    pub items: Vec<ForeignItem>,
}

#[derive(Debug, Clone)]
pub struct ForeignItem {
    pub span: Span,
    pub attrs: Vec<Attribute>,
    pub vis: TokenStream,
    pub kind: ForeignItemKind,
}

#[derive(Debug, Clone)]
pub enum ForeignItemKind {
    Fn(FnItem),
    Static(StaticItem),
    Type(TypeItem),
    Macro(MacroItem),
    Verbatim(TokenStream),
}

#[derive(Debug, Clone)]
pub struct Signature {
    pub span: Span,
    /// The `fn` keyword.
    pub fn_token: Span,
    pub constness: Option<Span>,
    pub asyncness: Option<Span>,
    pub safety: Option<Safety>,
    pub abi: Option<Abi>,
    pub ident: Ident,
    pub generics: Generics,
    pub inputs: Vec<FnArg>,
    /// A C-variadic `...`, with its attributes; it is not in `inputs`.
    pub variadic: Option<Variadic>,
    pub output: Option<Type>,
}

impl Signature {
    /// The `fn` keyword.
    pub fn fn_token(&self) -> Span {
        self.fn_token
    }

    /// The `const` keyword, if written.
    pub fn const_token(&self) -> Option<Span> {
        self.constness
    }

    /// The `async` keyword, if written.
    pub fn async_token(&self) -> Option<Span> {
        self.asyncness
    }

    /// Whether the signature ends in `...`.
    pub fn is_variadic(&self) -> bool {
        self.variadic.is_some()
    }

    /// The `unsafe` or `safe` keyword, if written.
    pub fn safety_token(&self) -> Option<Span> {
        self.safety.map(Safety::span)
    }

    /// The `unsafe` keyword, if written.
    pub fn unsafe_token(&self) -> Option<Span> {
        self.safety.and_then(Safety::unsafe_span)
    }

    /// The `safe` keyword, if written.
    pub fn safe_token(&self) -> Option<Span> {
        self.safety.and_then(Safety::safe_span)
    }
}

impl Signature {
    /// The `fn` keyword.
    pub fn fn_keyword(&self) -> Keyword {
        Keyword::new("fn", self.fn_token)
    }

    /// The `const` keyword, if written.
    pub fn const_keyword(&self) -> Option<Keyword> {
        self.constness.map(|span| Keyword::new("const", span))
    }

    /// The `async` keyword, if written.
    pub fn async_keyword(&self) -> Option<Keyword> {
        self.asyncness.map(|span| Keyword::new("async", span))
    }

    /// The `unsafe` or `safe` keyword, if written.
    pub fn safety_keyword(&self) -> Option<Keyword> {
        self.safety.map(|safety| {
            Keyword::new(
                if safety.is_unsafe() { "unsafe" } else { "safe" },
                safety.span(),
            )
        })
    }

    /// The `unsafe` keyword, if written.
    pub fn unsafe_keyword(&self) -> Option<Keyword> {
        self.unsafe_token().map(|span| Keyword::new("unsafe", span))
    }

    /// The `safe` keyword, if written.
    pub fn safe_keyword(&self) -> Option<Keyword> {
        self.safe_token().map(|span| Keyword::new("safe", span))
    }
}

impl Safety {
    /// The keyword's span.
    pub fn span(self) -> Span {
        match self {
            Safety::Safe(span) | Safety::Unsafe(span) => span,
        }
    }

    /// Whether it is `unsafe`.
    pub fn is_unsafe(self) -> bool {
        matches!(self, Safety::Unsafe(_))
    }

    fn unsafe_span(self) -> Option<Span> {
        match self {
            Safety::Unsafe(span) => Some(span),
            Safety::Safe(_) => None,
        }
    }

    fn safe_span(self) -> Option<Span> {
        match self {
            Safety::Safe(span) => Some(span),
            Safety::Unsafe(_) => None,
        }
    }
}

/// A keyword token with the span it was written at, so it can be re-emitted.
#[derive(Debug, Clone, Copy)]
pub struct Keyword {
    /// The keyword, such as `fn` or `unsafe`.
    pub text: &'static str,
    /// Where it was written.
    pub span: Span,
}

impl Keyword {
    /// A keyword at `span`.
    pub const fn new(text: &'static str, span: Span) -> Self {
        Self { text, span }
    }

    /// The keyword's span.
    pub const fn span(&self) -> Span {
        self.span
    }
}

impl ToTokens for Keyword {
    fn to_tokens(&self, tokens: &mut TokenStream) {
        Ident::new(self.text, self.span).to_tokens(tokens);
    }
}

/// Before a `fn` or a `static`; `safe` is for items of an `unsafe extern` block.
#[derive(Debug, Clone, Copy)]
pub enum Safety {
    Safe(Span),
    Unsafe(Span),
}

/// The ABI of `extern "C" fn` / `extern "C" { … }`.
#[derive(Debug, Clone)]
pub struct Abi {
    pub span: Span,
    pub name: Option<Literal>,
}

#[derive(Debug, Clone)]
pub enum FnArg {
    /// `self`, `&self`, `&mut self`, `self: Box<Self>`.
    Receiver(Receiver),
    /// `pat: Type`, with the pattern parsed by `crate::pat`.
    Typed(TypedArg),
}

/// A C-variadic `...`, with the attributes before it.
#[derive(Debug, Clone)]
pub struct Variadic {
    /// `#[cfg(...)]` and any other attributes on the dots.
    pub attrs: Vec<Attribute>,
    /// The span of the first `.`.
    pub span: Span,
}

#[derive(Debug, Clone)]
pub struct Receiver {
    pub attrs: Vec<Attribute>,
    pub span: Span,
    /// The `&`, and the lifetime after it.
    pub reference: Option<(Span, Option<Ident>)>,
    pub mutability: Option<Span>,
    pub self_span: Span,
    pub ty: Option<Type>,
}

#[derive(Debug, Clone)]
pub struct TypedArg {
    pub attrs: Vec<Attribute>,
    pub span: Span,
    /// Pattern parsed by `crate::pat`; `PatKind::Opaque` keeps unknown forms.
    pub pat: Pat,
    /// The pattern tokens verbatim, with their original spans.
    pub pat_tokens: TokenStream,
    pub ty: Type,
    /// The type tokens verbatim, with their original spans.
    pub ty_tokens: TokenStream,
}

impl TypedArg {
    /// The pattern tokens as written.
    pub fn pattern(&self) -> String {
        self.pat_tokens.to_string()
    }

    /// The identifier when the pattern is a plain (possibly `mut`/`ref`) name.
    pub fn pat_ident(&self) -> Option<Ident> {
        match &self.pat.kind {
            PatKind::Ident(binding) => Some(binding.ident.clone()),
            _ => None,
        }
    }
}

#[derive(Debug, Clone)]
pub struct FnItem {
    pub span: Span,
    pub sig: Signature,
    pub body: FnBody,
}

#[derive(Debug, Clone)]
pub enum FnBody {
    /// A `{ … }` body, kept as tokens; `block()` parses it.
    Block(Group),
    /// A declaration ending in `;` (trait method or foreign fn).
    Semicolon,
}

#[derive(Debug, Clone)]
pub struct TraitItem {
    pub span: Span,
    pub unsafety: Option<Span>,
    pub auto: Option<Span>,
    pub ident: Ident,
    pub generics: Generics,
    pub supertraits: Vec<Type>,
    pub items: Vec<Item>,
}

/// `trait A<T> = Iterator<Item = T> + Send where T: Clone;` (nightly `trait_alias`).
#[derive(Debug, Clone)]
pub struct TraitAlias {
    pub span: Span,
    pub ident: Ident,
    pub generics: Generics,
    /// Can be empty, as in `trait A = ;`.
    pub bounds: Vec<Type>,
}

#[derive(Debug, Clone)]
pub struct ImplItem {
    pub span: Span,
    pub unsafety: Option<Span>,
    /// `impl !Trait for T`
    pub negative: Option<Span>,
    pub generics: Generics,
    /// `None` for an inherent impl.
    pub trait_: Option<Type>,
    pub self_ty: Type,
    pub items: Vec<Item>,
}

#[derive(Debug, Clone)]
pub struct TypeItem {
    pub span: Span,
    pub ident: Ident,
    pub generics: Generics,
    /// The bounds of an associated type, `type Item: Clone;`.
    pub bounds: Vec<Type>,
    /// Whether the `where` clause comes after `= Type`.
    pub late_where: bool,
    /// `None` for an associated type without a default in a trait.
    pub ty: Option<Type>,
}

#[derive(Debug, Clone)]
pub struct ConstItem {
    pub span: Span,
    pub ident: Ident,
    pub ty: Type,
    /// Initializer tokens, `None` for an associated const in a trait; `expr_ast()` parses them.
    pub expr: Option<TokenStream>,
}

impl FnBody {
    /// The body parsed as statements, or `None` for a declaration.
    pub fn block(&self) -> Result<Option<crate::expr::Block>> {
        match self {
            FnBody::Block(group) => {
                crate::expr::parse_block(TokenTree::Group(group.clone()).into()).map(Some)
            }
            FnBody::Semicolon => Ok(None),
        }
    }
}

impl FnItem {
    /// Checks that the body parses, if it is a block.
    ///
    /// A [`FnBody::Semicolon`] declaration has nothing to parse. A body that is
    /// valid Rust but outside this crate's grammar
    /// ([`SpanError::is_unsupported`]) is kept opaque and accepted, since
    /// judging it is not this function's job.
    ///
    /// The error is the parser's own. When [`SpanError::at_end`] is set, the
    /// body stopped in the middle of an expression or statement and the span is
    /// only a fallback location; a caller rendering diagnostics can say
    /// "unexpected end of input, expected ..." instead of naming a token.
    pub fn validate_body(&self) -> Result<()> {
        match self.body.block() {
            Ok(_) => Ok(()),
            Err(error) if error.is_unsupported() => Ok(()),
            Err(error) => Err(error),
        }
    }
}

impl ConstItem {
    /// The initializer parsed as an expression.
    pub fn expr_ast(&self) -> Result<Option<crate::expr::Expr>> {
        self.expr.clone().map(crate::expr::parse_expr).transpose()
    }
}

impl StaticItem {
    /// The initializer parsed as an expression.
    pub fn expr_ast(&self) -> Result<Option<crate::expr::Expr>> {
        self.expr.clone().map(crate::expr::parse_expr).transpose()
    }
}

impl crate::expr::StmtKind {
    /// The item of an item statement, parsed.
    pub fn item(&self) -> Result<Option<Item>> {
        match self {
            crate::expr::StmtKind::Item(tokens) => parse_item_stream(tokens.clone()).map(Some),
            _ => Ok(None),
        }
    }
}

#[derive(Debug, Clone)]
pub struct StaticItem {
    pub span: Span,
    pub safety: Option<Safety>,
    pub mutability: Option<Span>,
    pub ident: Ident,
    pub ty: Type,
    pub expr: Option<TokenStream>,
}

#[derive(Debug, Clone)]
pub struct MacroItem {
    pub span: Span,
    pub path: Path,
    pub bang: Span,
    /// The name of `macro_rules! name`.
    pub ident: Option<Ident>,
    pub delimiter: Delimiter,
    pub args: TokenStream,
    pub semicolon: bool,
}

/// `macro m($x:expr) { $x }`, or `macro m { ($x:expr) => { $x } }` (nightly `decl_macro`).
#[derive(Debug, Clone)]
pub struct Macro2Item {
    pub span: Span,
    pub ident: Ident,
    /// `None` in the second form.
    pub args: Option<Group>,
    pub body: Group,
}

impl MacroItem {
    pub fn is_macro_rules(&self) -> bool {
        self.path
            .segments
            .last()
            .is_some_and(|s| s.ident == "macro_rules")
    }
}

impl TraitItem {
    /// Items that may actually be associated (ignores stray verbatim items).
    pub fn associated(&self) -> impl Iterator<Item = &Item> {
        self.items.iter().filter(|item| item.is_associated())
    }
}

impl ImplItem {
    /// Items that may actually be associated (ignores stray verbatim items).
    pub fn associated(&self) -> impl Iterator<Item = &Item> {
        self.items.iter().filter(|item| item.is_associated())
    }
}

impl Item {
    pub fn span(&self) -> Span {
        self.span
    }

    pub fn is_pub(&self) -> bool {
        self.vis
            .clone()
            .into_iter()
            .any(|tt| matches!(tt, TokenTree::Ident(i) if i == "pub"))
    }

    /// Whether this item may appear inside a `trait` / `impl` body.
    pub fn is_associated(&self) -> bool {
        matches!(
            self.kind,
            ItemKind::Fn(_)
                | ItemKind::Type(_)
                | ItemKind::Const(_)
                | ItemKind::Static(_)
                | ItemKind::Macro(_)
        )
    }

    pub fn as_fn(&self) -> Option<&FnItem> {
        match &self.kind {
            ItemKind::Fn(f) => Some(f),
            _ => None,
        }
    }

    /// The item's identifier, where it has one.
    pub fn ident(&self) -> Option<Ident> {
        match &self.kind {
            ItemKind::Mod(m) => Some(m.ident.clone()),
            ItemKind::ExternCrate(e) => Some(e.ident.clone()),
            ItemKind::Fn(f) => Some(f.sig.ident.clone()),
            ItemKind::Trait(t) => Some(t.ident.clone()),
            ItemKind::TraitAlias(t) => Some(t.ident.clone()),
            ItemKind::Type(t) => Some(t.ident.clone()),
            ItemKind::Const(c) => Some(c.ident.clone()),
            ItemKind::Static(s) => Some(s.ident.clone()),
            ItemKind::Derive(d) => Some(d.ident.clone()),
            ItemKind::Macro(m) => m.ident.clone(),
            ItemKind::Macro2(m) => Some(m.ident.clone()),
            ItemKind::Use(_)
            | ItemKind::ForeignMod(_)
            | ItemKind::Impl(_)
            | ItemKind::Verbatim(_) => None,
        }
    }
}

// ---------------------------------------------------------------------------
// Token helpers (all local; the frozen helpers are reused below)
// ---------------------------------------------------------------------------

fn is_punct(tt: Option<&TokenTree>, c: char) -> bool {
    matches!(tt, Some(TokenTree::Punct(p)) if p.as_char() == c)
}

fn is_kw(tt: Option<&TokenTree>, kw: &str) -> bool {
    matches!(tt, Some(TokenTree::Ident(i)) if i == kw)
}

fn is_brace(tt: Option<&TokenTree>) -> bool {
    matches!(tt, Some(TokenTree::Group(g)) if g.delimiter() == Delimiter::Brace)
}

fn safety(input: &mut Tokens<'_>) -> Option<Safety> {
    if let Some(span) = kw_span(input, "safe") {
        Some(Safety::Safe(span))
    } else {
        kw_span(input, "unsafe").map(Safety::Unsafe)
    }
}

/// `static`, after an optional `safe` or `unsafe`.
fn static_ahead(input: &Tokens<'_>) -> bool {
    let i = usize::from(is_kw(input.first(), "safe") || is_kw(input.first(), "unsafe"));
    is_kw(input.get(i), "static")
}

fn kw_span(input: &mut Tokens<'_>, kw: &str) -> Option<Span> {
    let span = input.first()?.span();
    eat_kw(input, kw).then_some(span)
}

fn eat_kw(input: &mut Tokens<'_>, kw: &str) -> bool {
    if is_kw(input.first(), kw) {
        advance(input);
        true
    } else {
        false
    }
}

fn eat_punct(input: &mut Tokens<'_>, c: char) -> bool {
    if is_punct(input.first(), c) {
        advance(input);
        true
    } else {
        false
    }
}

fn first_span(input: &Tokens<'_>) -> Span {
    input
        .first()
        .map(TokenTree::span)
        .unwrap_or_else(Span::call_site)
}

fn tokens_to_stream(tokens: &[TokenTree]) -> TokenStream {
    let mut out = TokenStream::new();
    for tt in tokens {
        out.extend(std::iter::once(tt.clone()));
    }
    out
}

/// What [`top_pos`] looks for at the top level.
#[derive(Clone, Copy)]
enum Top {
    /// A `;` or a brace group: the end of an item's head.
    End,
    Where,
    For,
    Eq,
}

impl Top {
    fn matches(self, tt: &TokenTree) -> bool {
        match self {
            Top::End => is_punct(Some(tt), ';') || is_brace(Some(tt)),
            Top::Where => is_kw(Some(tt), "where"),
            Top::For => is_kw(Some(tt), "for"),
            Top::Eq => is_punct(Some(tt), '='),
        }
    }
}

/// First top-level token matching `what`; angle brackets and groups are
/// skipped so generic arguments do not hide separators.
fn top_pos(tokens: &[TokenTree], what: Top) -> Option<usize> {
    let mut angles = Angles::default();
    for (i, tt) in tokens.iter().enumerate() {
        angles.step(tt);
        if angles.depth == 0 && what.matches(tt) {
            return Some(i);
        }
    }
    None
}

/// The first `;`: outside a group it is never inside `<…>`, and `<<` in an initializer opens nothing.
fn semi_pos(tokens: &[TokenTree]) -> Option<usize> {
    tokens.iter().position(|tt| is_punct(Some(tt), ';'))
}

/// End of an item whose body is a brace group or a semicolon.
fn body_end(tokens: &[TokenTree]) -> usize {
    top_pos(tokens, Top::End).unwrap_or(tokens.len())
}

/// End of a verbatim item: its terminator, and a `;` after a brace body.
fn item_end(tokens: &[TokenTree]) -> usize {
    let end = body_end(tokens);
    match tokens.get(end) {
        Some(TokenTree::Group(g)) if g.delimiter() == Delimiter::Brace => {
            if is_punct(tokens.get(end + 1), ';') {
                end + 2
            } else {
                end + 1
            }
        }
        Some(_) => end + 1,
        None => end,
    }
}

fn expect_kw(input: &mut Tokens<'_>, kw: &'static str) -> Result<Ident> {
    crate::tokens::keyword(kw)
        .parse_next(input)
        .cloned()
        .map_err(|_| SpanError::at(input, kw))
}

fn expect_brace(input: &mut Tokens<'_>) -> Result<Group> {
    match input.peek_token() {
        Some(TokenTree::Group(g)) if g.delimiter() == Delimiter::Brace => {
            let g = g.clone();
            advance(input);
            Ok(g)
        }
        _ => Err(SpanError::at(input, "`{`")),
    }
}

/// `<…>` only; the `where` clause of an item comes later, after its signature.
fn angle_generics(input: &mut Tokens<'_>) -> Result<Generics> {
    if !is_punct(input.first(), '<') {
        return Ok(Generics::default());
    }
    let inner = crate::tokens::angle_args(input)?;
    let mut toks = vec![TokenTree::Punct(proc_macro2::Punct::new(
        '<',
        Spacing::Alone,
    ))];
    toks.extend(inner.iter().cloned());
    toks.push(TokenTree::Punct(proc_macro2::Punct::new(
        '>',
        Spacing::Alone,
    )));
    let mut sub = Tokens::new(&toks);
    crate::generics::generics_tokens(&mut sub)
}

/// Parse a trailing `where …` out of an item head.
fn where_from(head: &[TokenTree]) -> Result<Option<WhereClause>> {
    let Some(w) = top_pos(head, Top::Where) else {
        return Ok(None);
    };
    let mut sub = Tokens::new(&head[w + 1..]);
    let predicates = crate::generics::where_predicates_tokens(&mut sub)?;
    Ok(Some(WhereClause { predicates }))
}

fn visibility(input: &mut Tokens<'_>) -> Result<TokenStream> {
    let mut out = TokenStream::new();
    if is_kw(input.first(), "pub") {
        out.extend(std::iter::once(input[0].clone()));
        advance(input);
        if matches!(input.first(), Some(TokenTree::Group(_))) {
            out.extend(std::iter::once(input[0].clone()));
            advance(input);
        }
    }
    Ok(out)
}

fn underscore_ident(span: Span) -> Ident {
    Ident::new("_", span)
}

fn ident_or_underscore(input: &mut Tokens<'_>) -> Result<Ident> {
    match input.peek_token() {
        Some(TokenTree::Ident(i)) => {
            let out = i.clone();
            advance(input);
            Ok(out)
        }
        Some(TokenTree::Punct(p)) if p.as_char() == '_' => {
            let out = underscore_ident(p.span());
            advance(input);
            Ok(out)
        }
        _ => Err(SpanError::at(input, "identifier")),
    }
}

/// Does this token sequence start a trait declaration?
fn trait_ahead(input: &Tokens<'_>) -> bool {
    let mut i = 0;
    while is_kw(input.get(i), "unsafe") || is_kw(input.get(i), "auto") {
        i += 1;
    }
    is_kw(input.get(i), "trait")
}

/// Does this token sequence start a function (possibly qualified)?
fn fn_ahead(input: &Tokens<'_>) -> bool {
    let mut i = 0;
    while i < input.len() {
        if is_kw(input.get(i), "const")
            || is_kw(input.get(i), "async")
            || is_kw(input.get(i), "unsafe")
            || is_kw(input.get(i), "safe")
        {
            i += 1;
            continue;
        }
        if is_kw(input.get(i), "extern") {
            i += 1;
            if matches!(input.get(i), Some(TokenTree::Literal(_))) {
                i += 1;
            }
            continue;
        }
        if matches!(input.get(i), Some(TokenTree::Literal(_))) {
            i += 1;
            continue;
        }
        break;
    }
    is_kw(input.get(i), "fn")
}

// ---------------------------------------------------------------------------
// `use` trees
// ---------------------------------------------------------------------------

fn parse_use_tree(input: &mut Tokens<'_>) -> Result<UseTree> {
    let span = first_span(input);
    let leading_colon = is_punct(input.first(), ':') && is_punct(input.get(1), ':');
    if leading_colon {
        advance_tokens(input, 2);
    }

    let mut segments: Vec<Ident> = Vec::new();
    let finish = |segments: &mut Vec<Ident>| UsePath {
        leading_colon,
        segments: std::mem::take(segments),
    };
    let kind = loop {
        match input.peek_token() {
            Some(TokenTree::Punct(p)) if p.as_char() == '*' => {
                advance(input);
                break UseKind::Glob(finish(&mut segments));
            }
            Some(TokenTree::Group(g)) if g.delimiter() == Delimiter::Brace => {
                let inner: Vec<TokenTree> = g.stream().into_iter().collect();
                let inner = crate::flatten_invisible_owned(inner);
                advance(input);
                let mut trees = Vec::new();
                for range in comma_ranges(&inner) {
                    let part = &inner[range];
                    if part.is_empty() {
                        continue;
                    }
                    let mut sub = Tokens::new(part);
                    trees.push(parse_use_tree(&mut sub)?);
                    if !sub.is_empty() {
                        return Err(SpanError::at(&sub, "end of use tree"));
                    }
                }
                break UseKind::Group {
                    path: finish(&mut segments),
                    trees,
                };
            }
            _ => {}
        }
        let next = match input.peek_token() {
            Some(TokenTree::Ident(i)) => Some(i.clone()),
            Some(TokenTree::Punct(p)) if p.as_char() == '_' => Some(underscore_ident(p.span())),
            _ => None,
        };
        let Some(name) = next else {
            return Err(SpanError::at(input, "use tree"));
        };
        advance(input);
        let path_sep = is_punct(input.first(), ':') && is_punct(input.get(1), ':');
        // `self::a` is a path; only `a::{self}` or `a::self as b` name the module itself.
        if name == "self" && !path_sep {
            let alias = if eat_kw(input, "as") {
                Some(ident_or_underscore(input)?)
            } else {
                None
            };
            break UseKind::SelfAlias {
                path: finish(&mut segments),
                alias,
            };
        }
        segments.push(name);
        if path_sep {
            advance_tokens(input, 2);
            continue;
        }
        let alias = if eat_kw(input, "as") {
            Some(ident_or_underscore(input)?)
        } else {
            None
        };
        let path = finish(&mut segments);
        break match alias {
            Some(alias) => UseKind::Rename { path, alias },
            None => UseKind::Path(path),
        };
    };
    Ok(UseTree { span, kind })
}

// ---------------------------------------------------------------------------
// Entrypoints
// ---------------------------------------------------------------------------

/// Parse exactly one item from the front of `input`.
pub fn parse_item(input: &mut Input<'_>) -> Result<Item> {
    crate::tokens::with_tokens(input, |input| parse_item_tokens(input, false))
}

/// `in_impl` says the item is in an impl's body.
fn parse_item_tokens(input: &mut Tokens<'_>, in_impl: bool) -> Result<Item> {
    let original = input.clone();
    let attrs = any_attributes_tokens(input)?;
    let vis = visibility(input)?;
    // `default!()` and `default::m!()` are macro calls.
    let defaultness = matches!(input.get(1), Some(TokenTree::Ident(_)))
        .then(|| kw_span(input, "default"))
        .flatten();
    let span = first_span(input);
    let not_default = || match defaultness {
        Some(span) => Err(SpanError::new(
            span,
            "`fn`, `const`, `type` or `impl` after `default`",
        )),
        None => Ok(()),
    };

    // The derive parser reads `struct`, `enum` and `union`, from their attributes on.
    if is_kw(input.first(), "struct")
        || is_kw(input.first(), "enum")
        || is_kw(input.first(), "union")
    {
        let mut end = body_end(input);
        if end < input.len() {
            end += 1; // include the `;` or the body group
        }
        let consumed = original.len() - input.len();
        let abs_end = consumed + end;
        let derive = crate::derive::derive_input_with_helpers(
            tokens_to_stream(&original.peek_finish()[..abs_end]),
            &[],
        )?;
        not_default()?;
        let span = derive.span;
        advance_tokens(input, end);
        return Ok(Item {
            span,
            attrs,
            vis,
            defaultness,
            kind: ItemKind::Derive(derive),
        });
    }

    let unsafe_extern = is_kw(input.first(), "unsafe") && is_kw(input.get(1), "extern");
    let kind = if (is_kw(input.first(), "extern") || unsafe_extern) && !fn_ahead(input) {
        parse_extern(input)?
    } else if fn_ahead(input) {
        ItemKind::Fn(parse_fn(input)?)
    } else if eat_kw(input, "use") {
        ItemKind::Use(parse_use(input)?)
    } else if eat_kw(input, "mod") {
        ItemKind::Mod(parse_mod(input)?)
    } else if trait_ahead(input) {
        parse_trait(input)?
    } else if is_kw(input.first(), "impl")
        || (is_kw(input.first(), "unsafe") && is_kw(input.get(1), "impl"))
    {
        ItemKind::Impl(parse_impl(input)?)
    } else if eat_kw(input, "type") {
        ItemKind::Type(parse_type_alias(input, in_impl)?)
    } else if eat_kw(input, "const") {
        ItemKind::Const(parse_const(input)?)
    } else if static_ahead(input) {
        let safety = safety(input);
        advance(input);
        ItemKind::Static(parse_static(input, safety)?)
    } else if starts_macro(input) {
        ItemKind::Macro(parse_macro(input)?)
    } else if is_kw(input.first(), "macro") {
        ItemKind::Macro2(parse_macro2(input)?)
    } else {
        // The terminator (`;` or the body group) belongs to the item: without
        // it the item does not round-trip, and the next parse starts at it.
        let end = item_end(input);
        let verbatim = tokens_to_stream(&input.peek_finish()[..end]);
        advance_tokens(input, end);
        ItemKind::Verbatim(verbatim)
    };
    if !matches!(
        kind,
        ItemKind::Fn(_) | ItemKind::Const(_) | ItemKind::Type(_) | ItemKind::Impl(_)
    ) {
        not_default()?;
    }
    Ok(Item {
        span,
        attrs,
        vis,
        defaultness,
        kind,
    })
}

/// Parse an entire token stream as a sequence of items (e.g. a `mod` body).
pub fn parse_items(tokens: TokenStream) -> Result<Vec<Item>> {
    items(tokens, false)
}

fn items(tokens: TokenStream, in_impl: bool) -> Result<Vec<Item>> {
    let all = crate::token_vec(crate::flatten_invisible_groups(tokens));
    let mut input = Tokens::new(&all);
    items_tokens(&mut input, in_impl)
}

fn items_tokens(input: &mut Tokens<'_>, in_impl: bool) -> Result<Vec<Item>> {
    let mut out = Vec::new();
    while !input.is_empty() {
        let before = input.len();
        out.push(parse_item_tokens(input, in_impl)?);
        if input.len() >= before {
            return Err(SpanError::at(input, "item progress"));
        }
    }
    Ok(out)
}

/// Parse a whole token stream as a file: inner attributes, then items.
///
/// Items are parsed structurally, but function bodies are kept as token groups
/// and not validated: `fn f() { if 1 }` parses.  [`validate_fn_bodies`] checks
/// one item's bodies.
///
/// The shebang is always `None`: it is a comment, and a [`TokenStream`] has no
/// comments.  [`parse_file_str`] reads source text instead and keeps it.
pub fn parse_file(tokens: TokenStream) -> Result<File> {
    let all = crate::token_vec(crate::flatten_invisible_groups(tokens));
    let mut end = 0;
    while matches!(all.get(end), Some(TokenTree::Punct(p)) if p.as_char() == '#')
        && matches!(all.get(end + 1), Some(TokenTree::Punct(p)) if p.as_char() == '!')
        && matches!(all.get(end + 2), Some(TokenTree::Group(g)) if g.delimiter() == Delimiter::Bracket)
    {
        end += 3;
    }
    let mut attr_input = Tokens::new(&all[..end]);
    let attrs = crate::attrs::attributes_tokens(&mut attr_input)?;
    let mut input = Tokens::new(&all[end..]);
    let items = items_tokens(&mut input, false)?;
    Ok(File {
        shebang: None,
        attrs,
        items,
    })
}

/// Parse source text as a file, keeping a leading `#!` line as the shebang.
///
/// As [`parse_file`], function bodies are kept as tokens and not validated.
pub fn parse_file_str(source: &str) -> Result<File> {
    let mut content = source.strip_prefix('\u{feff}').unwrap_or(source);
    let mut shebang = None;
    if let Some(rest) = content.strip_prefix("#!") {
        if !rest.trim_start().starts_with('[') {
            let end = content
                .as_bytes()
                .iter()
                .position(|&b| b == b'\n')
                .unwrap_or(content.len());
            shebang = Some(content[..end].to_string());
            content = &content[end..];
        }
    }
    let tokens: TokenStream = content.parse().map_err(|error: proc_macro2::LexError| {
        SpanError::new_owned(error.span(), error.to_string())
    })?;
    let mut file = parse_file(tokens)?;
    file.shebang = shebang;
    Ok(file)
}

/// Associated items of a `trait` / `impl` body.  They share the item grammar;
/// this helper filters out anything that cannot appear there.
pub fn parse_assoc_items(tokens: TokenStream) -> Result<Vec<Item>> {
    let mut items = parse_items(tokens)?;
    items.retain(|i| i.is_associated());
    Ok(items)
}

fn parse_use(input: &mut Tokens<'_>) -> Result<UseTree> {
    let end = semi_pos(input).unwrap_or(input.len());
    let all = input.peek_finish();
    let mut sub = Tokens::new(&all[..end]);
    let tree = parse_use_tree(&mut sub)?;
    if !sub.is_empty() {
        return Err(SpanError::at(&sub, "end of use tree"));
    }
    advance_tokens(input, end);
    eat_punct(input, ';');
    Ok(tree)
}

fn parse_mod(input: &mut Tokens<'_>) -> Result<ModItem> {
    let ident = crate::tokens::ident(input)?.clone();
    let span = ident.span();
    let content = if is_brace(input.first()) {
        let inner = expect_brace(input)?.stream();
        ModContent::Inline(parse_items(inner)?)
    } else {
        eat_punct(input, ';');
        ModContent::File
    };
    Ok(ModItem {
        span,
        ident,
        content,
    })
}

fn parse_extern(input: &mut Tokens<'_>) -> Result<ItemKind> {
    let span = first_span(input);
    let unsafety = kw_span(input, "unsafe");
    advance(input); // `extern`
    if eat_kw(input, "crate") {
        let ident = crate::tokens::ident(input)?.clone();
        let rename = if eat_kw(input, "as") {
            Some(ident_or_underscore(input)?)
        } else {
            None
        };
        eat_punct(input, ';');
        let span = rename.as_ref().map(Ident::span).unwrap_or(ident.span());
        return Ok(ItemKind::ExternCrate(ExternCrate {
            span,
            ident,
            rename,
        }));
    }
    let abi = match input.peek_token() {
        Some(TokenTree::Literal(l)) => {
            let lit = l.clone();
            advance(input);
            Some(lit)
        }
        _ => None,
    };
    let inner = crate::flatten_invisible_groups(expect_brace(input)?.stream());
    Ok(ItemKind::ForeignMod(ForeignMod {
        span,
        unsafety,
        abi,
        items: parse_foreign_items(inner)?,
    }))
}

fn parse_foreign_items(tokens: TokenStream) -> Result<Vec<ForeignItem>> {
    let all = crate::token_vec(tokens);
    let mut input = Tokens::new(&all);
    let mut out = Vec::new();
    while !input.is_empty() {
        let before = input.len();
        let attrs = any_attributes_tokens(&mut input)?;
        let vis = visibility(&mut input)?;
        let span = first_span(&input);
        let kind = if fn_ahead(&input) {
            ForeignItemKind::Fn(parse_fn(&mut input)?)
        } else if static_ahead(&input) {
            let safety = safety(&mut input);
            advance(&mut input);
            ForeignItemKind::Static(parse_static(&mut input, safety)?)
        } else if is_kw(input.first(), "type") {
            advance(&mut input);
            ForeignItemKind::Type(parse_type_alias(&mut input, false)?)
        } else if starts_macro(&input) {
            ForeignItemKind::Macro(parse_macro(&mut input)?)
        } else {
            // Keep the terminator, like the top-level verbatim items.
            let end = item_end(&input);
            let raw = tokens_to_stream(&input.peek_finish()[..end]);
            advance_tokens(&mut input, end);
            ForeignItemKind::Verbatim(raw)
        };
        out.push(ForeignItem {
            span,
            attrs,
            vis,
            kind,
        });
        if input.len() >= before {
            return Err(SpanError::at(&input, "foreign item progress"));
        }
    }
    Ok(out)
}

fn parse_fn(input: &mut Tokens<'_>) -> Result<FnItem> {
    let span = first_span(input);
    let mut constness = None;
    let mut asyncness = None;
    let mut safety_kw = None;
    let mut abi = None;
    loop {
        if let Some(span) = kw_span(input, "const") {
            constness = Some(span);
        } else if let Some(span) = kw_span(input, "async") {
            asyncness = Some(span);
        } else if let Some(s) = safety(input) {
            safety_kw = Some(s);
        } else if eat_kw(input, "extern") {
            let abi_span = match input.first() {
                Some(TokenTree::Literal(l)) => l.span(),
                _ => span,
            };
            let name = match input.peek_token() {
                Some(TokenTree::Literal(l)) => {
                    let lit = l.clone();
                    advance(input);
                    Some(lit)
                }
                _ => None,
            };
            abi = Some(Abi {
                span: abi_span,
                name,
            });
        } else if matches!(input.first(), Some(TokenTree::Literal(_))) {
            let lit = match &input[0] {
                TokenTree::Literal(l) => l.clone(),
                _ => unreachable!(),
            };
            let abi_span = lit.span();
            advance(input);
            abi = Some(Abi {
                span: abi_span,
                name: Some(lit),
            });
        } else {
            break;
        }
    }
    let fn_ident = expect_kw(input, "fn")?;
    let fn_token = fn_ident.span();
    let ident = crate::tokens::ident(input)?.clone();
    let mut generics = angle_generics(input)?;
    let mut variadic = None;
    let inputs = group_with_tokens(Delimiter::Parenthesis, |sub| {
        parse_params(sub, &mut variadic)
    })(input)?;
    let output = if is_punct(input.first(), '-') && is_punct(input.get(1), '>') {
        advance_tokens(input, 2);
        Some(ty_tokens(input)?)
    } else {
        None
    };
    generics.extend_where(where_from(&input.peek_finish()[..body_end(input)])?);
    let end = body_end(input);
    advance_tokens(input, end);
    let body = match input.peek_token() {
        Some(TokenTree::Punct(p)) if p.as_char() == ';' => {
            advance(input);
            FnBody::Semicolon
        }
        Some(TokenTree::Group(_)) => FnBody::Block(expect_brace(input)?),
        _ => return Err(SpanError::at(input, "function body")),
    };
    Ok(FnItem {
        span,
        sig: Signature {
            span,
            fn_token,
            constness,
            asyncness,
            safety: safety_kw,
            abi,
            ident,
            generics,
            inputs,
            variadic,
            output,
        },
        body,
    })
}

fn parse_params(input: &mut Tokens<'_>, variadic: &mut Option<Variadic>) -> Result<Vec<FnArg>> {
    let all = input.peek_finish();
    let mut out = Vec::new();
    for range in comma_ranges(all) {
        let raw = &all[range];
        if raw.is_empty() {
            continue;
        }
        let mut rest = Tokens::new(raw);
        let attrs = any_attributes_tokens(&mut rest)?;
        let part = rest.peek_finish();
        if part.len() >= 3
            && is_punct(part.first(), '.')
            && is_punct(part.get(1), '.')
            && is_punct(part.get(2), '.')
        {
            *variadic = Some(Variadic {
                attrs,
                span: first_span(&Tokens::new(part)),
            });
            continue;
        }
        let span = first_span(&Tokens::new(part));
        let mut idx = 0;
        let mut reference = None;
        if is_punct(part.get(idx), '&') {
            let amp = part[idx].span();
            idx += 1;
            let mut lifetime = None;
            if is_punct(part.get(idx), '\'') {
                if let Some(TokenTree::Ident(name)) = part.get(idx + 1) {
                    lifetime = Some(name.clone());
                }
                idx += 2;
            }
            reference = Some((amp, lifetime));
        }
        let mutability = is_kw(part.get(idx), "mut").then(|| part[idx].span());
        if mutability.is_some() {
            idx += 1;
        }
        if is_kw(part.get(idx), "self") {
            let self_span = part[idx].span();
            let mut sub = Tokens::new(&part[idx + 1..]);
            let ty = if eat_punct(&mut sub, ':') {
                Some(ty_tokens(&mut sub)?)
            } else {
                None
            };
            if !sub.is_empty() {
                return Err(SpanError::at(&sub, "`,` or `)`"));
            }
            out.push(FnArg::Receiver(Receiver {
                attrs,
                span,
                reference,
                mutability,
                self_span,
                ty,
            }));
            continue;
        }
        let mut sub = Tokens::new(part);
        // One alternative, without a `: Type`: the type is the argument's own.
        let pattern = crate::pat::pat_alt_without_type_tokens(&mut sub)?;
        let pat_tokens = tokens_to_stream(&part[..part.len() - sub.len()]);
        if !eat_punct(&mut sub, ':') {
            return Err(SpanError::at(&sub, "`:`"));
        }
        let ty_start = part.len() - sub.len();
        let arg_ty = ty_tokens(&mut sub)?;
        if !sub.is_empty() {
            return Err(SpanError::at(&sub, "`,` or `)`"));
        }
        out.push(FnArg::Typed(TypedArg {
            attrs,
            span,
            pat: pattern,
            pat_tokens,
            ty: arg_ty,
            ty_tokens: tokens_to_stream(&part[ty_start..]),
        }));
    }
    advance_tokens(input, input.len());
    Ok(out)
}

fn parse_trait(input: &mut Tokens<'_>) -> Result<ItemKind> {
    let span = first_span(input);
    let unsafety = kw_span(input, "unsafe");
    let auto = kw_span(input, "auto");
    expect_kw(input, "trait")?;
    let ident = crate::tokens::ident(input)?.clone();
    let mut generics = angle_generics(input)?;
    // rustc rejects `unsafe` and `auto` on an alias.
    if unsafety.is_none() && auto.is_none() && eat_punct(input, '=') {
        let end = body_end(input);
        let head = &input.peek_finish()[..end];
        let w = top_pos(head, Top::Where).unwrap_or(head.len());
        let mut list = Tokens::new(&head[..w]);
        let bounds = if list.is_empty() {
            Vec::new()
        } else {
            crate::ty::bounds_tokens(&mut list)?
        };
        if !list.is_empty() {
            return Err(SpanError::at(&list, "`+`"));
        }
        generics.extend_where(where_from(&head[w..])?);
        advance_tokens(input, end);
        if !eat_punct(input, ';') {
            return Err(SpanError::at(input, "`;`"));
        }
        return Ok(ItemKind::TraitAlias(TraitAlias {
            span,
            ident,
            generics,
            bounds,
        }));
    }
    let supertraits = if eat_punct(input, ':') {
        crate::ty::bounds_after_colon_tokens(input)?
    } else {
        Vec::new()
    };
    let end = body_end(input);
    generics.extend_where(where_from(&input.peek_finish()[..end])?);
    advance_tokens(input, end);
    let inner = expect_brace(input)?.stream();
    Ok(ItemKind::Trait(TraitItem {
        span,
        unsafety,
        auto,
        ident,
        generics,
        supertraits,
        items: parse_items(inner)?,
    }))
}

fn parse_impl(input: &mut Tokens<'_>) -> Result<ImplItem> {
    let span = first_span(input);
    let unsafety = kw_span(input, "unsafe");
    expect_kw(input, "impl")?;
    let bang = |input: &mut Tokens<'_>| {
        let span = input.first()?.span();
        eat_punct(input, '!').then_some(span)
    };
    let mut negative = bang(input);
    let end = body_end(input);
    let mut head = Tokens::new(&input.peek_finish()[..end]);
    let generics = angle_generics(&mut head)?;
    // `impl<T> !Trait for T` puts the `!` after the generic parameters.
    negative = negative.or_else(|| bang(&mut head));
    // The `for` of `F: for<'a> Fn(&'a T)` in the `where` clause does not separate a trait.
    let rest = head.peek_finish();
    let w = top_pos(rest, Top::Where).unwrap_or(rest.len());
    let where_clause = where_from(&rest[w..])?;
    let head = &rest[..w];
    let (trait_, self_ty) = if let Some(pos) = top_pos(head, Top::For) {
        let mut trait_sub = Tokens::new(&head[..pos]);
        let mut self_sub = Tokens::new(&head[pos + 1..]);
        (Some(ty_tokens(&mut trait_sub)?), ty_tokens(&mut self_sub)?)
    } else {
        let mut self_sub = Tokens::new(head);
        (None, ty_tokens(&mut self_sub)?)
    };
    let mut generics = generics;
    generics.extend_where(where_clause);
    advance_tokens(input, end);
    let inner = expect_brace(input)?.stream();
    Ok(ImplItem {
        span,
        unsafety,
        negative,
        generics,
        trait_,
        self_ty,
        items: items(inner, true)?,
    })
}

fn parse_type_alias(input: &mut Tokens<'_>, in_impl: bool) -> Result<TypeItem> {
    let ident = crate::tokens::ident(input)?.clone();
    let span = ident.span();
    let mut generics = angle_generics(input)?;
    // Lifetime bounds moved to `where`: in an impl rustc wants it after `= Type`, elsewhere before.
    let moved = generics.where_clause.is_some();
    let bounds = if eat_punct(input, ':') {
        crate::ty::bounds_after_colon_tokens(input)?
    } else {
        Vec::new()
    };
    let end =
        semi_pos(input).ok_or_else(|| SpanError::at(&input.peek_finish()[input.len()..], "`;`"))?;
    let head = &input.peek_finish()[..end];
    let eq = top_pos(head, Top::Eq);
    let alias_ty = match eq {
        Some(e) => {
            let mut sub = Tokens::new(&head[e + 1..]);
            let alias_ty = ty_tokens(&mut sub)?;
            if !sub.is_empty() && !is_kw(sub.first(), "where") {
                return Err(SpanError::at(&sub, "`where` or `;`"));
            }
            Some(alias_ty)
        }
        None => None,
    };
    let written_where = top_pos(head, Top::Where);
    let late_where = match (eq, written_where) {
        (Some(e), Some(w)) => w > e,
        (Some(_), None) => in_impl && moved,
        (None, _) => false,
    };
    generics.extend_where(where_from(head)?);
    advance_tokens(input, end + 1);
    Ok(TypeItem {
        span,
        ident,
        generics,
        bounds,
        late_where,
        ty: alias_ty,
    })
}

/// The `: Type = value;` of a const or static; the value is absent in a trait or an `extern` block.
fn typed_value(input: &mut Tokens<'_>) -> Result<(Type, Option<TokenStream>)> {
    if !eat_punct(input, ':') {
        return Err(SpanError::at(input, "`:`"));
    }
    let end =
        semi_pos(input).ok_or_else(|| SpanError::at(&input.peek_finish()[input.len()..], "`;`"))?;
    let head = &input.peek_finish()[..end];
    let eq = top_pos(head, Top::Eq).unwrap_or(end);
    let mut type_sub = Tokens::new(&head[..eq]);
    let ty = ty_tokens(&mut type_sub)?;
    if !type_sub.is_empty() {
        return Err(SpanError::at(&type_sub, "`=` or `;`"));
    }
    let expr = (eq < end).then(|| tokens_to_stream(&head[eq + 1..]));
    advance_tokens(input, end + 1);
    Ok((ty, expr))
}

fn parse_const(input: &mut Tokens<'_>) -> Result<ConstItem> {
    let ident = crate::tokens::ident(input)?.clone();
    let span = ident.span();
    let (ty, expr) = typed_value(input)?;
    Ok(ConstItem {
        span,
        ident,
        ty,
        expr,
    })
}

fn parse_static(input: &mut Tokens<'_>, safety: Option<Safety>) -> Result<StaticItem> {
    let mutability = kw_span(input, "mut");
    let ident = crate::tokens::ident(input)?.clone();
    let span = ident.span();
    let (ty, expr) = typed_value(input)?;
    Ok(StaticItem {
        span,
        safety,
        mutability,
        ident,
        ty,
        expr,
    })
}

fn parse_macro2(input: &mut Tokens<'_>) -> Result<Macro2Item> {
    let span = first_span(input);
    expect_kw(input, "macro")?;
    let ident = crate::tokens::ident(input)?.clone();
    let args = match input.peek_token() {
        Some(TokenTree::Group(g)) if g.delimiter() == Delimiter::Parenthesis => {
            let g = g.clone();
            advance(input);
            Some(g)
        }
        _ => None,
    };
    let body = expect_brace(input)?;
    Ok(Macro2Item {
        span,
        ident,
        args,
        body,
    })
}

fn starts_macro(input: &Tokens<'_>) -> bool {
    let mut i = 0;
    if is_punct(input.get(i), ':') && is_punct(input.get(i + 1), ':') {
        i += 2;
    }
    while is_kw(input.get(i), "_")
        || is_kw(input.get(i), "self")
        || is_kw(input.get(i), "super")
        || is_kw(input.get(i), "crate")
    {
        i += 1;
        if is_punct(input.get(i), ':') && is_punct(input.get(i + 1), ':') {
            i += 2;
        } else {
            break;
        }
    }
    if !matches!(input.get(i), Some(TokenTree::Ident(_))) {
        return false;
    }
    i += 1;
    while is_punct(input.get(i), ':') && is_punct(input.get(i + 1), ':') {
        i += 2;
        if !matches!(input.get(i), Some(TokenTree::Ident(_))) {
            return false;
        }
        i += 1;
    }
    is_punct(input.get(i), '!')
}

fn parse_macro(input: &mut Tokens<'_>) -> Result<MacroItem> {
    let span = first_span(input);
    let path = crate::path::path_tokens(input)?;
    let bang = if is_punct(input.first(), '!') {
        let s = input[0].span();
        advance(input);
        s
    } else {
        return Err(SpanError::at(input, "`!`"));
    };
    // `macro_rules! name { … }` has a rule name between `!` and the group.
    let ident = if path.segments.len() == 1
        && path.segments[0].ident == "macro_rules"
        && matches!(input.first(), Some(TokenTree::Ident(_)))
    {
        Some(crate::tokens::ident(input)?.clone())
    } else {
        None
    };
    let group = match input.peek_token() {
        Some(TokenTree::Group(g)) => {
            let g = g.clone();
            advance(input);
            g
        }
        _ => return Err(SpanError::at(input, "macro arguments")),
    };
    let semicolon = eat_punct(input, ';');
    Ok(MacroItem {
        span,
        path,
        bang,
        ident,
        delimiter: group.delimiter(),
        args: group.stream(),
        semicolon,
    })
}

/// Parse a standalone item from a `TokenStream`.
pub fn parse_item_stream(tokens: TokenStream) -> Result<Item> {
    crate::parse_stream_tokens(tokens, |input: &mut Tokens<'_>| {
        parse_item_tokens(input, false)
    })
}

/// Checks that every function body in `item` parses as a block.
///
/// Walks the whole item, including methods of `impl` and `trait` blocks, and
/// inline module contents, and applies [`FnItem::validate_body`] to each
/// function. Bodies marked [`ErrorKind::Unsupported`](crate::ErrorKind::Unsupported)
/// are valid Rust outside this crate's grammar, so they are kept opaque and
/// skipped. The first other error is returned with [`SpanError::at_end`]
/// intact: when it is set, the body was incomplete and its span is only a
/// fallback, so the caller can report "unexpected end of input" instead of
/// naming a token.
#[cfg(feature = "visit")]
pub fn validate_fn_bodies(item: &Item) -> Result<()> {
    #[derive(Default)]
    struct Validate {
        error: Option<SpanError>,
    }

    impl Validate {
        fn check(&mut self, item: &FnItem) {
            if self.error.is_some() {
                return;
            }
            if let Err(error) = item.validate_body() {
                self.error = Some(error);
            }
        }
    }

    impl crate::visit::Visit for Validate {
        fn visit_item_fn(&mut self, item: &FnItem) {
            self.check(item);
        }

        fn visit_impl_item_fn(&mut self, item: &FnItem) {
            self.check(item);
        }
    }

    let mut validate = Validate::default();
    crate::visit::Visit::visit_item(&mut validate, item);
    match validate.error {
        Some(error) => Err(error),
        None => Ok(()),
    }
}

// ---------------------------------------------------------------------------
// Tests — one per item form, plus helpers
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_file_keeps_function_bodies_as_tokens() {
        let file = parse_file("fn f() { if 1 }".parse().unwrap()).unwrap();
        let ItemKind::Fn(f) = &file.items[0].kind else {
            panic!()
        };
        assert!(matches!(f.body, FnBody::Block(_)));
        // Kept lazily, but checked when a caller asks.
        #[cfg(feature = "visit")]
        assert!(validate_fn_bodies(&file.items[0]).is_err());
    }

    #[test]
    fn typed_args_keep_their_type_tokens() {
        let file = parse_file("fn f(a: Option<()>, b: u32) {}".parse().unwrap()).unwrap();
        let ItemKind::Fn(f) = &file.items[0].kind else {
            panic!()
        };
        let FnArg::Typed(arg) = &f.sig.inputs[0] else {
            panic!()
        };
        let tokens: Vec<_> = arg.ty_tokens.clone().into_iter().collect();
        assert_eq!(tokens.len(), 4, "the pattern and the colon are excluded");
        assert_eq!(tokens[0].to_string(), "Option");
        assert_eq!(tokens[3].to_string(), ">");
        // Emission honors the retained tokens, so the round trip is stable.
        let emitted = crate::emit::item_tokens(&file.items[0]).to_string();
        let again = parse_file(emitted.parse().unwrap()).unwrap();
        assert_eq!(
            crate::emit::item_tokens(&again.items[0]).to_string(),
            emitted
        );
    }

    #[cfg(feature = "visit")]
    #[test]
    fn mutating_a_typed_arg_type_refreshes_its_tokens() {
        use crate::visit_mut::VisitMut;
        use std::cell::Cell;

        struct SwapFirst(Cell<bool>);
        impl VisitMut for SwapFirst {
            fn visit_type_mut(&mut self, ty: &mut Type) {
                if !self.0.replace(true) {
                    *ty = crate::parse_quote!(u64);
                }
            }
        }

        let mut file = parse_file("fn f(a: Option<()>, b: u32) {}".parse().unwrap()).unwrap();
        SwapFirst(Cell::new(false)).visit_file_mut(&mut file);
        let ItemKind::Fn(f) = &file.items[0].kind else {
            panic!()
        };
        let FnArg::Typed(first) = &f.sig.inputs[0] else {
            panic!()
        };
        let FnArg::Typed(second) = &f.sig.inputs[1] else {
            panic!()
        };
        assert_eq!(
            first.ty_tokens.to_string(),
            "u64",
            "the changed type follows"
        );
        assert_eq!(
            second.ty_tokens.to_string(),
            "u32",
            "the untouched type keeps its tokens"
        );
    }

    #[test]
    fn verbatim_items_keep_their_terminator() {
        let round_trip = |src: &str| {
            let first = crate::emit::item_tokens(
                &parse_item_stream(src.parse().unwrap()).unwrap_or_else(|e| panic!("{src}: {e:?}")),
            )
            .to_string();
            let again = parse_item_stream(first.parse().unwrap())
                .unwrap_or_else(|e| panic!("emitted `{first}`: {e:?}"));
            assert_eq!(crate::emit::item_tokens(&again).to_string(), first, "{src}");
            first
        };
        for src in [
            "unknown;",
            "unknown { a: b }",
            "unknown { a: b };",
            "extern \"C\" { unknown; }",
        ] {
            let emitted = round_trip(src);
            let expected = if src.contains('{') { "{" } else { ";" };
            assert!(emitted.contains(expected), "{src} emitted as `{emitted}`");
        }
        // The semicolon is part of the verbatim item, not a stray token.
        assert!(round_trip("unknown;").ends_with(';'));
    }

    #[test]
    fn bound_lists_can_end_in_plus() {
        for src in [
            "trait A: Copy + {}",
            "trait A: Copy + where Self: Sized {}",
            "fn f<T>() where T: Copy + {}",
            "fn f() -> impl Copy + { 1 }",
            "trait A { type B: Copy + ; }",
            "fn f<T: Copy + >() {}",
            "type A = dyn Copy + ;",
            "struct S<T>(T) where T: Copy + ;",
        ] {
            let item =
                parse_item_stream(src.parse().unwrap()).unwrap_or_else(|e| panic!("{src}: {e:?}"));
            assert!(
                !format!("{item:?}").contains("Opaque(TokenStream ["),
                "{src}"
            );
        }
    }

    #[test]
    fn lifetime_bounds_stay_on_the_parameter() {
        let emitted = |src: &str| {
            crate::emit::item_tokens(&parse_item_stream(src.parse().unwrap()).unwrap()).to_string()
        };
        assert_eq!(
            emitted("impl T for S { type C<'a: 'b, 'b> = (); }"),
            "impl T for S { type C < 'a : 'b , 'b > = () ; }"
        );
        assert_eq!(
            emitted("type C<'a: 'b, 'b> = ();"),
            "type C < 'a : 'b , 'b > = () ;"
        );
        // As written, before `=`: rustc only warns.
        assert_eq!(
            emitted("impl T for S { type C<'a, 'b> where 'a: 'b = (); }"),
            "impl T for S { type C < 'a , 'b > where 'a : 'b = () ; }"
        );
    }

    #[test]
    fn type_aliases_end_at_where_or_semicolon() {
        for good in [
            "type A = u8;",
            "type A<T> where T: Copy = T;",
            "trait T { type A<'a> where Self: 'a; }",
        ] {
            assert!(parse_item_stream(good.parse().unwrap()).is_ok(), "{good}");
        }
        for bad in ["type A = u8 junk;", "type A = u8", "type A = ;"] {
            assert!(parse_item_stream(bad.parse().unwrap()).is_err(), "{bad}");
        }
    }

    #[test]
    fn consts_and_statics_need_a_type_and_a_semicolon() {
        for good in [
            "const X: Box<dyn Iterator<Item = u8>> = f();",
            "const _: () = ();",
            "static mut X: u8 = 1;",
            "trait T { const X: u8; }",
        ] {
            assert!(parse_item_stream(good.parse().unwrap()).is_ok(), "{good}");
        }
        // `const impl` is nightly, and was read as a const named `impl`.
        for bad in [
            "const X = 1;",
            "const X: u8 junk = 1;",
            "static X: u8 = 1",
            "const impl From<u8> for S {}",
        ] {
            assert!(parse_item_stream(bad.parse().unwrap()).is_err(), "{bad}");
        }
    }

    #[test]
    fn parameter_patterns_end_at_their_colon() {
        let item =
            parse_item_stream("fn f(a::B: a::B, a::C { x }: &a::C) {}".parse().unwrap()).unwrap();
        let ItemKind::Fn(f) = item.kind else { panic!() };
        for arg in &f.sig.inputs {
            let FnArg::Typed(arg) = arg else { panic!() };
            assert!(!matches!(arg.pat.kind, PatKind::Opaque(_)), "{:?}", arg.pat);
        }
        for bad in [
            "fn f(x: u8 junk) {}",
            "fn f(self: Box<Self> junk) {}",
            "fn f(x y: u8) {}",
        ] {
            assert!(parse_item_stream(bad.parse().unwrap()).is_err(), "{bad}");
        }
    }

    #[test]
    fn use_self_paths() {
        let item = parse_item_stream("use self::a::{self as b, c};".parse().unwrap()).unwrap();
        let ItemKind::Use(tree) = item.kind else {
            panic!()
        };
        let UseKind::Group { path, trees } = tree.kind else {
            panic!()
        };
        assert_eq!(path.name(), "self::a");
        assert!(matches!(trees[0].kind, UseKind::SelfAlias { .. }));
    }

    #[test]
    fn use_trees() {
        let simple = parse_item_stream("use std::collections::HashMap;".parse().unwrap()).unwrap();
        let ItemKind::Use(tree) = simple.kind else {
            panic!()
        };
        let UseKind::Path(path) = tree.kind else {
            panic!()
        };
        assert_eq!(path.name(), "std::collections::HashMap");

        let glob = parse_item_stream("pub use ::core::prelude::*;".parse().unwrap()).unwrap();
        assert!(simple.vis.is_empty());
        assert!(glob.is_pub());
        let ItemKind::Use(tree) = glob.kind else {
            panic!()
        };
        let UseKind::Glob(path) = tree.kind else {
            panic!()
        };
        assert!(path.leading_colon);
        assert_eq!(path.name(), "core::prelude");

        let nested = parse_item_stream(
            "use a::{self as inner, b, c::{d, e as f}, *};"
                .parse()
                .unwrap(),
        )
        .unwrap();
        let ItemKind::Use(tree) = nested.kind else {
            panic!()
        };
        let UseKind::Group { path, trees } = tree.kind else {
            panic!()
        };
        assert_eq!(path.name(), "a");
        assert_eq!(trees.len(), 4);
        assert!(matches!(
            trees[0].kind,
            UseKind::SelfAlias { alias: Some(_), .. }
        ));
        assert!(matches!(trees[1].kind, UseKind::Path(_)));
        assert!(matches!(trees[2].kind, UseKind::Group { .. }));
        assert!(matches!(trees[3].kind, UseKind::Glob(_)));

        let renamed = parse_item_stream("use a::b as c;".parse().unwrap()).unwrap();
        let ItemKind::Use(tree) = renamed.kind else {
            panic!()
        };
        let UseKind::Rename { alias, .. } = tree.kind else {
            panic!()
        };
        assert_eq!(alias.to_string(), "c");
    }

    #[test]
    fn mod_inline_and_file() {
        let inline = parse_item_stream(
            "mod inner { pub fn f() {} struct Hidden; }"
                .parse()
                .unwrap(),
        )
        .unwrap();
        let ItemKind::Mod(m) = inline.kind else {
            panic!()
        };
        assert_eq!(m.ident.to_string(), "inner");
        let ModContent::Inline(items) = m.content else {
            panic!()
        };
        assert_eq!(items.len(), 2);
        assert!(items[0].is_pub());
        assert!(matches!(items[1].kind, ItemKind::Derive(_)));

        let file = parse_item_stream("#[path = \"other.rs\"] mod other;".parse().unwrap()).unwrap();
        assert_eq!(file.attrs.len(), 1);
        let ItemKind::Mod(m) = file.kind else {
            panic!()
        };
        assert!(matches!(m.content, ModContent::File));
    }

    #[test]
    fn extern_crate_and_foreign_mod() {
        let ec = parse_item_stream("extern crate serde as serde_impl;".parse().unwrap()).unwrap();
        let ItemKind::ExternCrate(e) = ec.kind else {
            panic!()
        };
        assert_eq!(e.ident.to_string(), "serde");
        assert_eq!(e.rename.unwrap().to_string(), "serde_impl");

        let foreign = parse_item_stream(
            r#"extern "C" { pub fn puts(s: *const u8) -> i32; static ERRNO: i32; }"#
                .parse()
                .unwrap(),
        )
        .unwrap();
        let ItemKind::ForeignMod(fm) = foreign.kind else {
            panic!()
        };
        assert_eq!(fm.abi.as_ref().unwrap().to_string(), "\"C\"");
        assert_eq!(fm.items.len(), 2);
        assert!(matches!(fm.items[0].kind, ForeignItemKind::Fn(_)));
        assert!(matches!(fm.items[1].kind, ForeignItemKind::Static(_)));

        let bare = parse_item_stream("extern { fn tick(); }".parse().unwrap()).unwrap();
        let ItemKind::ForeignMod(fm) = bare.kind else {
            panic!()
        };
        assert!(fm.abi.is_none());
    }

    #[test]
    fn invisible_groups_in_an_extern_block_are_transparent() {
        let fragment = crate::test_support::invisible("fn a(); fn b();");
        let item = parse_item_stream(quote::quote! { extern "C" { #fragment } }).unwrap();
        let ItemKind::ForeignMod(fm) = item.kind else {
            panic!()
        };
        assert_eq!(fm.items.len(), 2);
    }

    #[test]
    fn invisible_groups_in_use_braces_are_transparent() {
        let fragment = crate::test_support::invisible("b, c::{d, e}");
        let item = parse_item_stream(quote::quote! { use a::{ #fragment }; }).unwrap();
        let ItemKind::Use(tree) = item.kind else {
            panic!()
        };
        let UseKind::Group { trees, .. } = tree.kind else {
            panic!()
        };
        assert_eq!(trees.len(), 2);
        assert!(matches!(trees[0].kind, UseKind::Path(_)));
        assert!(matches!(trees[1].kind, UseKind::Group { .. }));
    }

    #[test]
    fn fn_signatures() {
        let function = parse_item_stream(
            r#"
            pub async unsafe extern "C" fn process<'a, T: Clone>(
                &mut self,
                ref name: &'a str,
                (a, b): (u8, u8),
                _: T,
            ) -> Result<(), T>
            where
                T: Send,
            { Ok(()) }
            "#
            .parse()
            .unwrap(),
        )
        .unwrap();
        assert!(function.is_pub());
        let ItemKind::Fn(f) = function.kind else {
            panic!()
        };
        let sig = f.sig;
        assert!(sig.asyncness.is_some() && matches!(sig.safety, Some(Safety::Unsafe(_))));
        assert!(sig.constness.is_none());
        assert!(sig.async_token().is_some());
        assert!(sig.const_token().is_none());
        assert!(sig.unsafe_token().is_some());
        assert!(sig.safe_token().is_none());
        assert_eq!(sig.safety_token().is_some(), sig.unsafe_token().is_some());
        let fn_start = sig.fn_token().start();
        let item_start = sig.span.start();
        assert!(
            (fn_start.line, fn_start.column) > (item_start.line, item_start.column),
            "fn starts at {fn_start:?}, the item at {item_start:?}"
        );
        assert_eq!(sig.abi.unwrap().name.unwrap().to_string(), "\"C\"");
        assert_eq!(sig.ident.to_string(), "process");
        assert_eq!(sig.generics.params.len(), 2);
        assert_eq!(sig.generics.where_clause.unwrap().predicates.len(), 1);
        assert_eq!(sig.inputs.len(), 4);
        assert!(matches!(
            &sig.inputs[0],
            FnArg::Receiver(Receiver {
                reference: Some(_),
                mutability: Some(_),
                ..
            })
        ));
        assert!(matches!(&sig.inputs[1], FnArg::Typed(TypedArg { .. })));
        let FnArg::Typed(tuple_arg) = &sig.inputs[2] else {
            panic!()
        };
        assert_eq!(tuple_arg.pattern(), "(a , b)");
        assert!(sig.output.is_some());
        assert!(matches!(f.body, FnBody::Block(_)));

        let declaration = parse_item_stream(
            "extern \"C\" { fn variadic(fmt: *const u8, ...); }"
                .parse()
                .unwrap(),
        )
        .unwrap();
        let ItemKind::ForeignMod(fm) = declaration.kind else {
            panic!()
        };
        let ForeignItemKind::Fn(f) = &fm.items[0].kind else {
            panic!()
        };
        assert!(f.sig.is_variadic());
        assert_eq!(f.sig.inputs.len(), 1);
        assert!(f.sig.variadic.as_ref().unwrap().attrs.is_empty());
        assert!(matches!(f.body, FnBody::Semicolon));

        let attributed = parse_item_stream(
            "extern \"C\" { fn f(x: u8, #[cfg(y)] ...); }"
                .parse()
                .unwrap(),
        )
        .unwrap();
        let ItemKind::ForeignMod(fm) = attributed.kind else {
            panic!()
        };
        let ForeignItemKind::Fn(f) = &fm.items[0].kind else {
            panic!()
        };
        let variadic = f.sig.variadic.as_ref().unwrap();
        assert_eq!(variadic.attrs.len(), 1);
        assert_eq!(variadic.attrs[0].path(), "cfg");

        let c = parse_item_stream("const fn zero() -> u8 { 0 }".parse().unwrap()).unwrap();
        let ItemKind::Fn(f) = c.kind else { panic!() };
        assert!(f.sig.constness.is_some());
        assert!(f.sig.abi.is_none());
    }

    #[test]
    fn modifier_keywords_keep_their_spans() {
        use quote::ToTokens;
        let item = parse_item_stream("pub async unsafe fn f() {}".parse().unwrap()).unwrap();
        let ItemKind::Fn(f) = item.kind else { panic!() };
        let sig = f.sig;
        assert_eq!(sig.fn_keyword().text, "fn");
        assert_eq!(sig.async_keyword().unwrap().text, "async");
        assert_eq!(sig.safety_keyword().unwrap().text, "unsafe");
        assert_eq!(sig.unsafe_keyword().unwrap().text, "unsafe");
        assert!(sig.safe_keyword().is_none());
        assert!(sig.const_keyword().is_none());
        assert_eq!(sig.fn_keyword().span().source_text().as_deref(), Some("fn"));
        assert_eq!(
            sig.async_keyword().unwrap().span().source_text().as_deref(),
            Some("async")
        );
        assert_eq!(
            sig.async_keyword().unwrap().to_token_stream().to_string(),
            "async"
        );
    }

    #[test]
    fn patterns_in_params() {
        let f = parse_item_stream(
            "fn f(mut x: u8, ref y: &str, z @ 1..=5: u16, _: bool, self: Box<Self>) {}"
                .parse()
                .unwrap(),
        )
        .unwrap();
        let ItemKind::Fn(f) = f.kind else { panic!() };
        let args = f.sig.inputs;
        assert_eq!(args.len(), 5);
        let FnArg::Typed(t) = &args[0] else { panic!() };
        assert_eq!(t.pattern(), "mut x");
        assert_eq!(t.pat_ident().unwrap().to_string(), "x");
        assert!(matches!(
            &args[4],
            FnArg::Receiver(Receiver { ty: Some(_), .. })
        ));
    }

    #[test]
    fn trait_and_impl_blocks() {
        let tr = parse_item_stream(
            r#"
            pub unsafe trait Marker<'a>: Send + Sync where Self: 'a {
                const ID: u8;
                type Item: Clone;
                fn go(&self, x: u8) -> u8 { x }
            }
            "#
            .parse()
            .unwrap(),
        )
        .unwrap();
        let ItemKind::Trait(t) = tr.kind else {
            panic!()
        };
        assert!(t.unsafety.is_some());
        assert_eq!(t.supertraits.len(), 2);
        assert!(t.generics.where_clause.is_some());
        assert_eq!(t.items.len(), 3);
        assert!(t.items.iter().all(Item::is_associated));

        let inherent = parse_item_stream(
            "impl<T: Clone> Wrapper<T> where T: Send { fn new(v: T) -> Self { Self(v) } }"
                .parse()
                .unwrap(),
        )
        .unwrap();
        let ItemKind::Impl(im) = inherent.kind else {
            panic!()
        };
        assert!(im.trait_.is_none());
        assert!(im.generics.where_clause.is_some());
        assert_eq!(im.items.len(), 1);

        let trait_impl =
            parse_item_stream("unsafe impl !Send for Thing<u8> {}".parse().unwrap()).unwrap();
        let ItemKind::Impl(im) = trait_impl.kind else {
            panic!()
        };
        assert!(im.unsafety.is_some() && im.negative.is_some() && im.trait_.is_some());
        let assoc =
            parse_assoc_items("fn f() {} type A = u8; const C: u8 = 1;".parse().unwrap()).unwrap();
        assert_eq!(assoc.len(), 3);
    }

    #[test]
    fn type_const_static() {
        let alias = parse_item_stream(
            "type Result<T> = std::result::Result<T, E>;"
                .parse()
                .unwrap(),
        )
        .unwrap();
        let ItemKind::Type(t) = alias.kind else {
            panic!()
        };
        assert_eq!(t.ident.to_string(), "Result");
        assert!(t.ty.is_some());
        assert_eq!(t.generics.params.len(), 1);

        let generic_alias = parse_item_stream(
            "pub type Alias<T> = Vec<T> where T: Clone;"
                .parse()
                .unwrap(),
        )
        .unwrap();
        let ItemKind::Type(t) = generic_alias.kind else {
            panic!()
        };
        assert_eq!(t.generics.params.len(), 1);
        assert!(t.generics.where_clause.is_some());

        let c = parse_item_stream("const MAX: usize = 1 + 2;".parse().unwrap()).unwrap();
        let ItemKind::Const(c) = c.kind else { panic!() };
        assert_eq!(c.ident.to_string(), "MAX");
        assert!(matches!(
            c.expr_ast(),
            Ok(Some(crate::expr::Expr::Binary { .. }))
        ));

        let s = parse_item_stream("static mut COUNTER: u64 = 0;".parse().unwrap()).unwrap();
        let ItemKind::Static(s) = s.kind else {
            panic!()
        };
        assert!(s.mutability.is_some());
        assert!(s.expr.is_some());
    }

    #[test]
    fn bodies_parse_on_demand() {
        let item = parse_item_stream("fn f() { struct S; let x = S; x }".parse().unwrap()).unwrap();
        let ItemKind::Fn(f) = item.kind else { panic!() };
        let block = f.body.block().unwrap().unwrap();
        assert_eq!(block.stmts.len(), 3);
        assert!(matches!(
            block.stmts[0].kind.item(),
            Ok(Some(Item {
                kind: ItemKind::Derive(_),
                ..
            }))
        ));
        assert!(matches!(block.stmts[1].kind.item(), Ok(None)));
        // A body outside the grammar does not stop the item from parsing.
        let item = parse_item_stream("fn f() { a b }".parse().unwrap()).unwrap();
        let ItemKind::Fn(f) = item.kind else { panic!() };
        assert!(f.body.block().is_err());

        let generics = "<T = Vec<u8>, const N: usize = { 2 + 2 }>".parse().unwrap();
        let params = crate::generics::parse_generics(generics).unwrap().params;
        assert!(matches!(params[0].default_type(), Ok(Some(Type::Path(_)))));
        assert!(matches!(
            params[1].const_default(),
            Ok(Some(crate::expr::Expr::Block(_)))
        ));
    }

    #[test]
    fn macros() {
        let rules = parse_item_stream(
            "macro_rules! add { ($a:expr, $b:expr) => { $a + $b }; }"
                .parse()
                .unwrap(),
        )
        .unwrap();
        let ItemKind::Macro(m) = rules.kind else {
            panic!()
        };
        assert!(m.is_macro_rules());
        assert_eq!(m.path.segments[0].ident.to_string(), "macro_rules");
        assert!(m.args.to_string().contains("expr"));

        let item_macro = parse_item_stream("my::gen!{ struct X; }".parse().unwrap()).unwrap();
        let ItemKind::Macro(m) = item_macro.kind else {
            panic!()
        };
        assert!(!m.is_macro_rules());
        assert_eq!(m.path.segments.len(), 2);
        assert!(!m.semicolon);
    }

    #[test]
    fn many_items_and_spans() {
        let items = parse_items(
            "use a::b; fn f() {} const C: u8 = 1; mod m {} struct S;"
                .parse()
                .unwrap(),
        )
        .unwrap();
        assert_eq!(items.len(), 5);
        assert_eq!(items[0].ident(), None);
        assert_eq!(items[1].ident().unwrap().to_string(), "f");
        assert!(matches!(items[4].kind, ItemKind::Derive(_)));
        let macros = parse_items("macro_rules! m { () => {} } m! {}".parse().unwrap()).unwrap();
        assert_eq!(macros[0].ident().unwrap().to_string(), "m");
        assert_eq!(macros[1].ident(), None);

        // The item span is the span of its first token, not `call_site`.
        let src: TokenStream = "fn f() {}".parse().unwrap();
        let first = src.clone().into_iter().next().unwrap().span();
        let parsed = parse_item_stream(src).unwrap();
        assert_eq!(format!("{:?}", parsed.span()), format!("{:?}", first));
    }

    #[test]
    fn file_keeps_inner_attributes_and_items() {
        let file = parse_file(
            "#![no_std] #![allow(dead_code)] fn f() {} struct S;"
                .parse()
                .unwrap(),
        )
        .unwrap();
        assert!(file.shebang.is_none());
        assert_eq!(file.attrs.len(), 2);
        assert_eq!(file.attrs[0].path(), "no_std");
        assert_eq!(file.items.len(), 2);

        // An outer attribute belongs to the first item, not to the file.
        let file = parse_file("#[inline] fn f() {}".parse().unwrap()).unwrap();
        assert!(file.attrs.is_empty());
        assert_eq!(file.items[0].attrs.len(), 1);
    }

    #[test]
    fn file_str_keeps_the_shebang() {
        let file = parse_file_str("#!/usr/bin/env rust\nfn f() {}\n").unwrap();
        assert_eq!(file.shebang.as_deref(), Some("#!/usr/bin/env rust"));
        assert_eq!(file.items.len(), 1);

        let file = parse_file_str("#![no_std]\nfn f() {}\n").unwrap();
        assert!(file.shebang.is_none());
        assert_eq!(file.attrs.len(), 1);

        let file = parse_file_str("#!/usr/bin/env rust").unwrap();
        assert_eq!(file.shebang.as_deref(), Some("#!/usr/bin/env rust"));
        assert!(file.items.is_empty());
    }

    #[test]
    fn extra_use_forms() {
        let source = "use a::self; use b::c as _; use ::d::{self, e::{f, g as h}};"
            .parse()
            .unwrap();
        let all = crate::token_vec(source);
        let mut input: Input<'_> = &all;
        let first = parse_item(&mut input).unwrap();
        let ItemKind::Use(tree) = first.kind else {
            panic!()
        };
        assert!(matches!(tree.kind, UseKind::SelfAlias { alias: None, .. }));

        let second = parse_item(&mut input).unwrap();
        let ItemKind::Use(tree) = second.kind else {
            panic!()
        };
        let UseKind::Rename { alias, .. } = tree.kind else {
            panic!()
        };
        assert_eq!(alias.to_string(), "_");

        let third = parse_item(&mut input).unwrap();
        let ItemKind::Use(tree) = third.kind else {
            panic!()
        };
        let UseKind::Group { trees, .. } = tree.kind else {
            panic!()
        };
        assert_eq!(trees.len(), 2);
        assert!(matches!(trees[0].kind, UseKind::SelfAlias { .. }));
        let UseKind::Group { trees: nested, .. } = &trees[1].kind else {
            panic!()
        };
        assert_eq!(nested.len(), 2);
        assert!(matches!(nested[1].kind, UseKind::Rename { .. }));
        assert!(input.is_empty());
    }

    #[test]
    fn more_fn_forms() {
        let abi_fn = parse_item_stream(
            "pub extern \"system\" fn call(x: u32) -> u32;"
                .parse()
                .unwrap(),
        )
        .unwrap();
        let ItemKind::Fn(f) = abi_fn.kind else {
            panic!()
        };
        assert_eq!(f.sig.abi.unwrap().name.unwrap().to_string(), "\"system\"");
        assert!(matches!(f.body, FnBody::Semicolon));

        let qualifiers = parse_item_stream(
            "const unsafe extern fn combine(a: u8) -> u8 { a }"
                .parse()
                .unwrap(),
        )
        .unwrap();
        let ItemKind::Fn(f) = qualifiers.kind else {
            panic!()
        };
        assert!(f.sig.constness.is_some() && matches!(f.sig.safety, Some(Safety::Unsafe(_))));
        assert!(f.sig.abi.is_some());
        assert!(f.sig.abi.unwrap().name.is_none());

        let where_only =
            parse_item_stream("fn id<T>(x: T) where T: Copy { x }".parse().unwrap()).unwrap();
        let ItemKind::Fn(f) = where_only.kind else {
            panic!()
        };
        assert!(f.sig.output.is_none());
        assert_eq!(f.sig.generics.where_clause.unwrap().predicates.len(), 1);

        let receiver = parse_item_stream(
            "impl S { fn get(&'a self) -> &u8 { &self.0 } }"
                .parse()
                .unwrap(),
        )
        .unwrap();
        let ItemKind::Impl(im) = receiver.kind else {
            panic!()
        };
        let f = im.associated().next().unwrap().as_fn().unwrap();
        let FnArg::Receiver(r) = &f.sig.inputs[0] else {
            panic!()
        };
        assert!(r.reference.is_some() && r.mutability.is_none());
    }

    #[test]
    fn more_trait_impl_forms() {
        let tr = parse_item_stream(
            "auto trait Sendable { type Out: Clone = u8; const N: usize; fn f(); }"
                .parse()
                .unwrap(),
        )
        .unwrap();
        let ItemKind::Trait(t) = tr.kind else {
            panic!()
        };
        assert!(t.auto.is_some());
        assert_eq!(t.associated().count(), 3);
        let assoc = t.associated().collect::<Vec<_>>();
        assert!(matches!(assoc[0].kind, ItemKind::Type(_)));
        let ItemKind::Const(c) = &assoc[1].kind else {
            panic!()
        };
        assert!(c.expr.is_none());

        let negative_generic =
            parse_item_stream("impl<T> !Send for Wrapper<T> {}".parse().unwrap()).unwrap();
        let ItemKind::Impl(im) = negative_generic.kind else {
            panic!()
        };
        assert!(im.negative.is_some());
        assert!(im.trait_.is_some());
        assert_eq!(im.generics.params.len(), 1);
    }

    #[test]
    fn more_alias_const_static_forms() {
        let opaque_alias =
            parse_item_stream("type Opaque = impl Iterator<Item = u8>;".parse().unwrap()).unwrap();
        let ItemKind::Type(t) = opaque_alias.kind else {
            panic!()
        };
        assert!(matches!(t.ty, Some(Type::ImplTrait(_))));

        let s = parse_item_stream("static NAME: &'static str = \"hi\";".parse().unwrap()).unwrap();
        let ItemKind::Static(s) = s.kind else {
            panic!()
        };
        assert!(s.mutability.is_none());
        assert!(s.expr.is_some());

        let foreign = parse_item_stream(
            "extern \"C\" { type Opaque; macro_rules! inside {} fn f(x: i32, ...); }"
                .parse()
                .unwrap(),
        )
        .unwrap();
        let ItemKind::ForeignMod(fm) = foreign.kind else {
            panic!()
        };
        assert!(matches!(fm.items[0].kind, ForeignItemKind::Type(_)));
        assert!(matches!(fm.items[1].kind, ForeignItemKind::Macro(_)));
        let ForeignItemKind::Fn(f) = &fm.items[2].kind else {
            panic!()
        };
        assert!(f.sig.is_variadic());
    }

    #[test]
    fn macro_rules_forms_and_item_macro_semicolon() {
        let paren =
            parse_item_stream("macro_rules! value ( () => { 1 }; );".parse().unwrap()).unwrap();
        let ItemKind::Macro(m) = paren.kind else {
            panic!()
        };
        assert!(m.is_macro_rules());
        assert!(m.semicolon);

        let qualified = parse_item_stream("crate::mac!();".parse().unwrap()).unwrap();
        let ItemKind::Macro(m) = qualified.kind else {
            panic!()
        };
        assert!(!m.path.leading_colon);
        assert_eq!(m.path.segments.len(), 2);
        assert!(m.semicolon);
        assert!(!m.is_macro_rules());
    }

    #[test]
    fn invisible_groups_are_transparent() {
        // An `$i:item` fragment arrives as one invisible group.
        let item = parse_item_stream(crate::test_support::invisible(
            "pub fn f<T: Copy>(x: T) -> T { x }",
        ))
        .unwrap();
        assert_eq!(item.vis.to_string(), "pub");
        let ItemKind::Fn(function) = &item.kind else {
            panic!("expected a function, got {:?}", item.kind)
        };
        assert_eq!(function.sig.ident.to_string(), "f");

        // The same in a run of items: only the wrapped one is spliced, and the
        // interesting brace body is kept as one group.
        let mut tokens = crate::test_support::invisible("fn a() {}");
        tokens.extend(quote::quote! { fn b(x: (u8, u16)) {} });
        let items = parse_items(tokens).unwrap();
        assert_eq!(items.len(), 2);
        let ItemKind::Fn(b) = &items[1].kind else {
            panic!("expected a function")
        };
        let arg = &b.sig.inputs[0];
        assert!(
            matches!(arg, FnArg::Typed(TypedArg { ty: Type::Tuple { elems: parts, .. }, .. }) if parts.len() == 2)
        );
    }

    #[cfg(feature = "visit")]
    #[test]
    fn function_bodies_are_validated() {
        for good in [
            "fn f() { let x = 1; x + 1 }",
            "impl S { fn m() { 1 } }",
            "fn f();",
            "extern \"C\" { fn f(); }",
        ] {
            let item = parse_item_stream(good.parse().unwrap()).unwrap();
            assert!(validate_fn_bodies(&item).is_ok(), "{good}");
        }

        // An incomplete body ends the input: the error says so, and keeps the
        // token the block parser wanted.
        let item = parse_item_stream("fn f() { if 1 }".parse().unwrap()).unwrap();
        let error = validate_fn_bodies(&item).unwrap_err();
        assert!(error.at_end());
        assert_eq!(error.expected, "token");
    }

    #[cfg(feature = "visit")]
    #[test]
    fn function_bodies_are_validated_in_impls_traits_and_modules() {
        for src in [
            "impl S { fn m() { if 1 } }",
            "trait T { fn m() { if 1 } }",
            "mod m { fn f() { if 1 } }",
        ] {
            let item = parse_item_stream(src.parse().unwrap()).unwrap();
            assert!(validate_fn_bodies(&item).is_err(), "{src}");
        }
    }

    #[cfg(feature = "visit")]
    #[test]
    fn the_first_body_error_wins() {
        // `if 1` wants a token, `let` wants a pattern: the first function decides.
        let first =
            parse_item_stream("mod m { fn a() { if 1 } fn b() { let } }".parse().unwrap()).unwrap();
        assert_eq!(validate_fn_bodies(&first).unwrap_err().expected, "token");

        let second =
            parse_item_stream("mod m { fn a() { let } fn b() { if 1 } }".parse().unwrap()).unwrap();
        assert_eq!(validate_fn_bodies(&second).unwrap_err().expected, "pattern");
    }

    #[cfg(feature = "visit")]
    #[test]
    fn an_unsupported_body_is_opaque_not_an_error() {
        let item = parse_item_stream("fn f() { box vec![1] }".parse().unwrap()).unwrap();
        assert!(validate_fn_bodies(&item).is_ok());

        // It does not stop the walk: the next body is still checked.
        let item = parse_item_stream(
            "mod m { fn a() { box vec![1] } fn b() { if 1 } }"
                .parse()
                .unwrap(),
        )
        .unwrap();
        assert!(validate_fn_bodies(&item).unwrap_err().at_end());
    }

    #[cfg(feature = "visit")]
    #[test]
    fn a_lone_box_is_not_an_unsupported_body() {
        // With an operand, `box` is valid Rust outside the grammar and stays opaque.
        let accepted = parse_item_stream("fn f() { box vec![1] }".parse().unwrap()).unwrap();
        assert!(validate_fn_bodies(&accepted).is_ok());

        // Alone, it is a keyword without an expression, so the body is invalid.
        let rejected = parse_item_stream("fn f() { box }".parse().unwrap()).unwrap();
        let ItemKind::Fn(f) = rejected.kind else {
            panic!("expected a function")
        };
        let error = f.validate_body().unwrap_err();
        assert_eq!(error.expected, "expression");
        assert!(error.at_end());
    }

    #[test]
    fn a_fn_item_validates_its_own_body() {
        let item = parse_item_stream("fn f() { 1 + }".parse().unwrap()).unwrap();
        let ItemKind::Fn(f) = item.kind else { panic!() };
        let error = f.validate_body().unwrap_err();
        assert!(error.at_end());
        assert_eq!(error.expected, "expression");
    }
}
