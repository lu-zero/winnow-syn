//! WP6 — Rust items: `use`, `mod`, `extern`, `fn`, `trait`, `impl`, aliases,
//! constants, statics and macros.
//!
//! The parser works on the frozen `&[TokenTree]` input and delegates the
//! layers it does not own: attributes to `crate::attrs`, paths and patterns to
//! `crate::path` / `crate::pat`, types to `crate::ty`, generic parameters and
//! where clauses to `crate::generics`, and `struct` / `enum` / `union` to
//! `crate::derive::derive_input`.  Verbatim token streams are kept alongside
//! the parsed nodes wherever code generation needs the original spelling and
//! spans.

use crate::attrs::{attributes, Attribute};
use crate::derive::DeriveInput;
use crate::generics::{generics, where_predicates, Generics, WhereClause};
use crate::pat::{Pat, PatKind};
use crate::path::Path;
use crate::ty::{bounds, ty, Type};
use crate::*;
use proc_macro2::Spacing;

// ---------------------------------------------------------------------------
// AST
// ---------------------------------------------------------------------------

/// One Rust item, with the tokens of its attributes, visibility and body.
#[derive(Debug, Clone)]
pub struct Item {
    pub span: Span,
    pub attrs: Vec<Attribute>,
    /// `pub`, `pub(crate)`, `pub(in path)` … kept verbatim.
    pub vis: TokenStream,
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
    Impl(ImplItem),
    Type(TypeItem),
    Const(ConstItem),
    Static(StaticItem),
    Macro(MacroItem),
    /// `struct` / `enum` / `union` are parsed by WP7.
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
        self.segments
            .iter()
            .map(|i| i.to_string())
            .collect::<Vec<_>>()
            .join("::")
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
    pub constness: bool,
    pub asyncness: bool,
    pub unsafety: bool,
    pub abi: Option<Abi>,
    pub ident: Ident,
    pub generics: Generics,
    pub inputs: Vec<FnArg>,
    pub variadic: bool,
    pub output: Option<Type>,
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
    /// `...` in a foreign function.
    Variadic(Span),
}

#[derive(Debug, Clone)]
pub struct Receiver {
    pub span: Span,
    pub reference: bool,
    pub mutability: bool,
    pub ty: Option<Type>,
}

#[derive(Debug, Clone)]
pub struct TypedArg {
    pub span: Span,
    /// Pattern parsed by `crate::pat`; `PatKind::Opaque` keeps unknown forms.
    pub pat: Pat,
    /// The pattern tokens verbatim, with their original spans.
    pub pat_tokens: TokenStream,
    pub ty: Type,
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
    /// A `{ … }` body, tokens preserved.
    Block(TokenStream),
    /// A declaration ending in `;` (trait method or foreign fn).
    Semicolon,
}

#[derive(Debug, Clone)]
pub struct TraitItem {
    pub span: Span,
    pub unsafety: bool,
    pub auto: bool,
    pub ident: Ident,
    pub generics: Generics,
    pub supertraits: Vec<Type>,
    pub items: Vec<Item>,
}

#[derive(Debug, Clone)]
pub struct ImplItem {
    pub span: Span,
    pub unsafety: bool,
    /// `impl !Trait for T`
    pub negative: bool,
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
    /// `None` for an associated type without a default in a trait.
    pub ty: Option<Type>,
}

#[derive(Debug, Clone)]
pub struct ConstItem {
    pub span: Span,
    pub ident: Ident,
    pub ty: Type,
    /// Initializer tokens; empty for an associated const in a trait.
    pub expr: TokenStream,
}

impl ConstItem {
    /// Parse the leading expression with the expression layer.  The raw
    /// initializer tokens remain in `self.expr`; the expression layer may
    /// stop before the end of a complex expression, so trailing tokens are
    /// deliberately left unconsumed here.
    pub fn expr_ast(&self) -> crate::PResult<crate::expr::Expr> {
        let all = crate::token_vec(self.expr.clone());
        let mut input: crate::Input<'_> = &all;
        crate::expr::expr(&mut input)
    }
}

#[derive(Debug, Clone)]
pub struct StaticItem {
    pub span: Span,
    pub mutability: bool,
    pub ident: Ident,
    pub ty: Type,
    pub expr: Option<TokenStream>,
}

#[derive(Debug, Clone)]
pub struct MacroItem {
    pub span: Span,
    pub path: Path,
    pub bang: Span,
    pub args: TokenStream,
    pub semicolon: bool,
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
            ItemKind::Type(t) => Some(t.ident.clone()),
            ItemKind::Const(c) => Some(c.ident.clone()),
            ItemKind::Static(s) => Some(s.ident.clone()),
            ItemKind::Derive(d) => Some(d.ident.clone()),
            ItemKind::Macro(m) => m.path.segments.last().map(|s| s.ident.clone()),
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

fn eat_kw(input: &mut Input<'_>, kw: &str) -> bool {
    if is_kw(input.first(), kw) {
        *input = &input[1..];
        true
    } else {
        false
    }
}

fn eat_punct(input: &mut Input<'_>, c: char) -> bool {
    if is_punct(input.first(), c) {
        *input = &input[1..];
        true
    } else {
        false
    }
}

fn first_span(input: &Input<'_>) -> Span {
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

/// First top-level token matching `pred`; angle brackets and groups are
/// skipped so generic arguments do not hide separators.
fn top_pos(tokens: &[TokenTree], pred: impl Fn(&TokenTree) -> bool) -> Option<usize> {
    let mut angles = 0usize;
    for (i, tt) in tokens.iter().enumerate() {
        if let TokenTree::Punct(p) = tt {
            match p.as_char() {
                '<' => angles += 1,
                '>' if angles > 0 => angles -= 1,
                _ => {}
            }
        }
        if angles == 0 && pred(tt) {
            return Some(i);
        }
    }
    None
}

fn semi_pos(tokens: &[TokenTree]) -> Option<usize> {
    top_pos(tokens, |tt| is_punct(Some(tt), ';'))
}

/// End of an item whose body is a brace group or a semicolon.
fn body_end(tokens: &[TokenTree]) -> usize {
    top_pos(tokens, |tt| is_punct(Some(tt), ';') || is_brace(Some(tt))).unwrap_or(tokens.len())
}

fn expect_kw(input: &mut Input<'_>, kw: &'static str) -> PResult<Ident> {
    crate::keyword(kw)
        .parse_next(input)
        .map_err(|_| ErrMode::Backtrack(SpanError::at(&*input, kw)))
}

fn expect_brace(input: &mut Input<'_>) -> PResult<Group> {
    if is_brace(input.first()) {
        let g = match &input[0] {
            TokenTree::Group(g) => g.clone(),
            _ => unreachable!(),
        };
        *input = &input[1..];
        Ok(g)
    } else {
        Err(ErrMode::Backtrack(SpanError::at(&*input, "`{`")))
    }
}

/// `<…>` only; the `where` clause of an item comes later, after its signature.
fn angle_generics(input: &mut Input<'_>) -> PResult<Generics> {
    if !is_punct(input.first(), '<') {
        return Ok(Generics::default());
    }
    let inner = crate::angle_args(input)?;
    let mut toks = vec![TokenTree::Punct(proc_macro2::Punct::new(
        '<',
        Spacing::Alone,
    ))];
    toks.extend(inner);
    toks.push(TokenTree::Punct(proc_macro2::Punct::new(
        '>',
        Spacing::Alone,
    )));
    let mut sub: Input<'_> = &toks;
    generics(&mut sub)
}

/// Parse a trailing `where …` out of an item head.
fn where_from(head: &[TokenTree]) -> PResult<Option<WhereClause>> {
    let Some(w) = top_pos(head, |tt| is_kw(Some(tt), "where")) else {
        return Ok(None);
    };
    let mut sub: Input<'_> = &head[w + 1..];
    let predicates = where_predicates(&mut sub)?;
    Ok(Some(WhereClause { predicates }))
}

fn visibility(input: &mut Input<'_>) -> PResult<TokenStream> {
    let mut out = TokenStream::new();
    if is_kw(input.first(), "pub") {
        out.extend(std::iter::once(input[0].clone()));
        *input = &input[1..];
        if matches!(input.first(), Some(TokenTree::Group(_))) {
            out.extend(std::iter::once(input[0].clone()));
            *input = &input[1..];
        }
    }
    Ok(out)
}

fn underscore_ident(span: Span) -> Ident {
    Ident::new("_", span)
}

fn ident_or_underscore(input: &mut Input<'_>) -> PResult<Ident> {
    match input.first() {
        Some(TokenTree::Ident(i)) => {
            let out = i.clone();
            *input = &input[1..];
            Ok(out)
        }
        Some(TokenTree::Punct(p)) if p.as_char() == '_' => {
            let out = underscore_ident(p.span());
            *input = &input[1..];
            Ok(out)
        }
        _ => Err(ErrMode::Backtrack(SpanError::at(&*input, "identifier"))),
    }
}

/// Does this token sequence start a trait declaration?
fn trait_ahead(input: &Input<'_>) -> bool {
    let mut i = 0;
    while is_kw(input.get(i), "unsafe") || is_kw(input.get(i), "auto") {
        i += 1;
    }
    is_kw(input.get(i), "trait")
}

/// Does this token sequence start a function (possibly qualified)?
fn fn_ahead(input: &Input<'_>) -> bool {
    let mut i = 0;
    while i < input.len() {
        if is_kw(input.get(i), "const")
            || is_kw(input.get(i), "async")
            || is_kw(input.get(i), "unsafe")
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

fn parse_use_tree(input: &mut Input<'_>) -> PResult<UseTree> {
    let span = first_span(input);
    let leading_colon = is_punct(input.first(), ':') && is_punct(input.get(1), ':');
    if leading_colon {
        *input = &input[2..];
    }

    let mut segments: Vec<Ident> = Vec::new();
    let kind = loop {
        match input.first() {
            Some(TokenTree::Punct(p)) if p.as_char() == '*' => {
                *input = &input[1..];
                break UseKind::Glob(UsePath {
                    leading_colon,
                    segments: std::mem::take(&mut segments),
                });
            }
            Some(TokenTree::Group(g)) if g.delimiter() == Delimiter::Brace => {
                let inner: Vec<TokenTree> = g.stream().into_iter().collect();
                *input = &input[1..];
                let mut trees = Vec::new();
                for part in split_commas(&inner) {
                    if part.is_empty() {
                        continue;
                    }
                    let mut sub: Input<'_> = &part;
                    trees.push(parse_use_tree(&mut sub)?);
                    if !sub.is_empty() {
                        return Err(ErrMode::Backtrack(SpanError::at(&sub, "end of use tree")));
                    }
                }
                break UseKind::Group {
                    path: UsePath {
                        leading_colon,
                        segments: std::mem::take(&mut segments),
                    },
                    trees,
                };
            }
            _ => {}
        }
        let next = match input.first() {
            Some(TokenTree::Ident(i)) => Some(i.clone()),
            Some(TokenTree::Punct(p)) if p.as_char() == '_' => Some(underscore_ident(p.span())),
            _ => None,
        };
        let Some(name) = next else {
            return Err(ErrMode::Backtrack(SpanError::at(&*input, "use tree")));
        };
        *input = &input[1..];
        if name == "self" {
            let alias = if eat_kw(input, "as") {
                Some(ident_or_underscore(input)?)
            } else {
                None
            };
            break UseKind::SelfAlias {
                path: UsePath {
                    leading_colon,
                    segments: std::mem::take(&mut segments),
                },
                alias,
            };
        }
        segments.push(name);
        if is_punct(input.first(), ':') && is_punct(input.get(1), ':') {
            *input = &input[2..];
            continue;
        }
        let alias = if eat_kw(input, "as") {
            Some(ident_or_underscore(input)?)
        } else {
            None
        };
        let path = UsePath {
            leading_colon,
            segments: std::mem::take(&mut segments),
        };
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
pub fn parse_item(input: &mut Input<'_>) -> PResult<Item> {
    let original: Input<'_> = input;
    let attrs = attributes(input)?;
    let vis = visibility(input)?;
    let span = first_span(input);

    // WP7 owns struct / enum / union; delegate the whole item token stream.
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
        let derive = crate::derive::derive_input(tokens_to_stream(&original[..abs_end]))?;
        let span = derive.span;
        *input = &original[abs_end..];
        return Ok(Item {
            span,
            attrs,
            vis,
            kind: ItemKind::Derive(derive),
        });
    }

    let kind = if is_kw(input.first(), "extern") && !fn_ahead(input) {
        parse_extern(input)?
    } else if fn_ahead(input) {
        ItemKind::Fn(parse_fn(input)?)
    } else if eat_kw(input, "use") {
        ItemKind::Use(parse_use(input)?)
    } else if eat_kw(input, "mod") {
        ItemKind::Mod(parse_mod(input)?)
    } else if trait_ahead(input) {
        ItemKind::Trait(parse_trait(input)?)
    } else if is_kw(input.first(), "impl")
        || (is_kw(input.first(), "unsafe") && is_kw(input.get(1), "impl"))
    {
        ItemKind::Impl(parse_impl(input)?)
    } else if eat_kw(input, "type") {
        ItemKind::Type(parse_type_alias(input)?)
    } else if eat_kw(input, "const") {
        ItemKind::Const(parse_const(input)?)
    } else if eat_kw(input, "static") {
        ItemKind::Static(parse_static(input)?)
    } else if starts_macro(input) {
        ItemKind::Macro(parse_macro(input)?)
    } else {
        let end = body_end(input);
        let verbatim = tokens_to_stream(&input[..end]);
        *input = &input[end..];
        ItemKind::Verbatim(verbatim)
    };
    Ok(Item {
        span,
        attrs,
        vis,
        kind,
    })
}

/// Parse an entire token stream as a sequence of items (e.g. a `mod` body).
pub fn parse_items(tokens: TokenStream) -> PResult<Vec<Item>> {
    let all = crate::token_vec(tokens);
    let mut input: Input<'_> = &all;
    let mut out = Vec::new();
    while !input.is_empty() {
        let before = input.len();
        out.push(parse_item(&mut input)?);
        if input.len() >= before {
            return Err(ErrMode::Backtrack(SpanError::at(&input, "item progress")));
        }
    }
    Ok(out)
}

/// Associated items of a `trait` / `impl` body.  They share the item grammar;
/// this helper filters out anything that cannot appear there.
pub fn parse_assoc_items(tokens: TokenStream) -> PResult<Vec<Item>> {
    let mut items = parse_items(tokens)?;
    items.retain(|i| i.is_associated());
    Ok(items)
}

fn parse_use(input: &mut Input<'_>) -> PResult<UseTree> {
    let end = semi_pos(input).unwrap_or(input.len());
    let mut sub: Input<'_> = &input[..end];
    let tree = parse_use_tree(&mut sub)?;
    if !sub.is_empty() {
        return Err(ErrMode::Backtrack(SpanError::at(&sub, "end of use tree")));
    }
    *input = &input[end..];
    eat_punct(input, ';');
    Ok(tree)
}

fn parse_mod(input: &mut Input<'_>) -> PResult<ModItem> {
    let ident = crate::ident(input)?;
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

fn parse_extern(input: &mut Input<'_>) -> PResult<ItemKind> {
    let span = first_span(input);
    *input = &input[1..]; // `extern`
    if eat_kw(input, "crate") {
        let ident = crate::ident(input)?;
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
    let abi = match input.first() {
        Some(TokenTree::Literal(l)) => {
            let lit = l.clone();
            *input = &input[1..];
            Some(lit)
        }
        _ => None,
    };
    let inner = expect_brace(input)?.stream();
    Ok(ItemKind::ForeignMod(ForeignMod {
        span,
        abi,
        items: parse_foreign_items(inner)?,
    }))
}

fn parse_foreign_items(tokens: TokenStream) -> PResult<Vec<ForeignItem>> {
    let all = crate::token_vec(tokens);
    let mut input: Input<'_> = &all;
    let mut out = Vec::new();
    while !input.is_empty() {
        let before = input.len();
        let attrs = attributes(&mut input)?;
        let vis = visibility(&mut input)?;
        let span = first_span(&input);
        let kind = if fn_ahead(&input) {
            ForeignItemKind::Fn(parse_fn(&mut input)?)
        } else if is_kw(input.first(), "static") {
            input = &input[1..];
            ForeignItemKind::Static(parse_static(&mut input)?)
        } else if is_kw(input.first(), "type") {
            input = &input[1..];
            ForeignItemKind::Type(parse_type_alias(&mut input)?)
        } else if starts_macro(&input) {
            ForeignItemKind::Macro(parse_macro(&mut input)?)
        } else {
            let end = body_end(&input);
            let raw = tokens_to_stream(&input[..end]);
            input = &input[end..];
            eat_punct(&mut input, ';');
            ForeignItemKind::Verbatim(raw)
        };
        out.push(ForeignItem {
            span,
            attrs,
            vis,
            kind,
        });
        if input.len() >= before {
            return Err(ErrMode::Backtrack(SpanError::at(
                &input,
                "foreign item progress",
            )));
        }
    }
    Ok(out)
}

fn parse_fn(input: &mut Input<'_>) -> PResult<FnItem> {
    let span = first_span(input);
    let mut constness = false;
    let mut asyncness = false;
    let mut unsafety = false;
    let mut abi = None;
    loop {
        if eat_kw(input, "const") {
            constness = true;
        } else if eat_kw(input, "async") {
            asyncness = true;
        } else if eat_kw(input, "unsafe") {
            unsafety = true;
        } else if eat_kw(input, "extern") {
            let abi_span = match input.first() {
                Some(TokenTree::Literal(l)) => l.span(),
                _ => span,
            };
            let name = match input.first() {
                Some(TokenTree::Literal(l)) => {
                    let lit = l.clone();
                    *input = &input[1..];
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
            *input = &input[1..];
            abi = Some(Abi {
                span: abi_span,
                name: Some(lit),
            });
        } else {
            break;
        }
    }
    expect_kw(input, "fn")?;
    let ident = crate::ident(input)?;
    let mut generics = angle_generics(input)?;
    let mut variadic = false;
    let inputs = crate::group_with(Delimiter::Parenthesis, |sub: &mut Input<'_>| {
        parse_params(sub, &mut variadic)
    })(input)?;
    let output = if is_punct(input.first(), '-') && is_punct(input.get(1), '>') {
        *input = &input[2..];
        Some(ty(input)?)
    } else {
        None
    };
    generics.where_clause = where_from(&input[..body_end(input)])?;
    let end = body_end(input);
    *input = &input[end..];
    let body = match input.first() {
        Some(TokenTree::Punct(p)) if p.as_char() == ';' => {
            *input = &input[1..];
            FnBody::Semicolon
        }
        Some(TokenTree::Group(_)) => {
            let inner = expect_brace(input)?.stream();
            FnBody::Block(inner)
        }
        _ => return Err(ErrMode::Backtrack(SpanError::at(&*input, "function body"))),
    };
    Ok(FnItem {
        span,
        sig: Signature {
            span,
            constness,
            asyncness,
            unsafety,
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

fn parse_params(input: &mut Input<'_>, variadic: &mut bool) -> PResult<Vec<FnArg>> {
    let parts = split_commas(input);
    let mut out = Vec::new();
    for part in parts {
        if part.is_empty() {
            continue;
        }
        if part.len() >= 3
            && is_punct(part.get(0), '.')
            && is_punct(part.get(1), '.')
            && is_punct(part.get(2), '.')
        {
            *variadic = true;
            out.push(FnArg::Variadic(first_span(&part.as_slice())));
            continue;
        }
        let span = first_span(&part.as_slice());
        let mut idx = 0;
        let reference = is_punct(part.get(idx), '&');
        if reference {
            idx += 1;
            if is_punct(part.get(idx), '\'') {
                idx += 2; // named lifetime after `&`
            }
        }
        let mutability = is_kw(part.get(idx), "mut");
        if mutability {
            idx += 1;
        }
        if is_kw(part.get(idx), "self") {
            let ty = if is_punct(part.get(idx + 1), ':') {
                let mut sub: Input<'_> = &part[idx + 2..];
                Some(ty(&mut sub)?)
            } else {
                None
            };
            out.push(FnArg::Receiver(Receiver {
                span,
                reference,
                mutability,
                ty,
            }));
            continue;
        }
        let colon = top_pos(&part, |tt| is_punct(Some(tt), ':'))
            .ok_or_else(|| ErrMode::Backtrack(SpanError::at(&part.as_slice(), "`:")))?;
        let pat_tokens = tokens_to_stream(&part[..colon]);
        let mut pat_sub: Input<'_> = &part[..colon];
        let pattern = crate::pat::pat(&mut pat_sub).unwrap_or_else(|_| Pat {
            kind: PatKind::Opaque(pat_tokens.clone()),
            span,
        });
        let mut sub: Input<'_> = &part[colon + 1..];
        let arg_ty = ty(&mut sub)?;
        out.push(FnArg::Typed(TypedArg {
            span,
            pat: pattern,
            pat_tokens,
            ty: arg_ty,
        }));
    }
    *input = &[];
    Ok(out)
}

fn parse_trait(input: &mut Input<'_>) -> PResult<TraitItem> {
    let span = first_span(input);
    let unsafety = eat_kw(input, "unsafe");
    let auto = eat_kw(input, "auto");
    expect_kw(input, "trait")?;
    let ident = crate::ident(input)?;
    let mut generics = angle_generics(input)?;
    let supertraits = if eat_punct(input, ':') {
        bounds(input)?
    } else {
        Vec::new()
    };
    let end = body_end(input);
    generics.where_clause = where_from(&input[..end])?;
    *input = &input[end..];
    let inner = expect_brace(input)?.stream();
    Ok(TraitItem {
        span,
        unsafety,
        auto,
        ident,
        generics,
        supertraits,
        items: parse_items(inner)?,
    })
}

fn parse_impl(input: &mut Input<'_>) -> PResult<ImplItem> {
    let span = first_span(input);
    let unsafety = eat_kw(input, "unsafe");
    expect_kw(input, "impl")?;
    let mut negative = eat_punct(input, '!');
    let end = body_end(input);
    let mut head: Input<'_> = &input[..end];
    let generics = angle_generics(&mut head)?;
    // `impl<T> !Trait for T` puts the `!` after the generic parameters.
    negative |= eat_punct(&mut head, '!');
    let (trait_, self_ty, where_clause) =
        if let Some(pos) = top_pos(head, |tt| is_kw(Some(tt), "for")) {
            let mut trait_sub: Input<'_> = &head[..pos];
            let trait_ty = ty(&mut trait_sub)?;
            let after = &head[pos + 1..];
            let w = top_pos(after, |tt| is_kw(Some(tt), "where")).unwrap_or(after.len());
            let mut self_sub: Input<'_> = &after[..w];
            let self_ty = ty(&mut self_sub)?;
            let where_clause = where_from(&after[w..])?;
            (Some(trait_ty), self_ty, where_clause)
        } else {
            let w = top_pos(head, |tt| is_kw(Some(tt), "where")).unwrap_or(head.len());
            let mut self_sub: Input<'_> = &head[..w];
            let self_ty = ty(&mut self_sub)?;
            let where_clause = where_from(&head[w..])?;
            (None, self_ty, where_clause)
        };
    let mut generics = generics;
    generics.where_clause = where_clause;
    *input = &input[end..];
    let inner = expect_brace(input)?.stream();
    Ok(ImplItem {
        span,
        unsafety,
        negative,
        generics,
        trait_,
        self_ty,
        items: parse_items(inner)?,
    })
}

fn parse_type_alias(input: &mut Input<'_>) -> PResult<TypeItem> {
    let ident = crate::ident(input)?;
    let span = ident.span();
    let mut generics = angle_generics(input)?;
    let end = semi_pos(input).unwrap_or(input.len());
    let head = &input[..end];
    let eq = top_pos(head, |tt| is_punct(Some(tt), '='));
    let alias_ty = match eq {
        Some(e) if e + 1 < head.len() => {
            let mut sub: Input<'_> = &head[e + 1..];
            Some(ty(&mut sub)?)
        }
        _ => None,
    };
    generics.where_clause = where_from(head)?;
    *input = &input[end..];
    eat_punct(input, ';');
    Ok(TypeItem {
        span,
        ident,
        generics,
        ty: alias_ty,
    })
}

fn parse_const(input: &mut Input<'_>) -> PResult<ConstItem> {
    let ident = crate::ident(input)?;
    let span = ident.span();
    let end = semi_pos(input).unwrap_or(input.len());
    let head = &input[..end];
    let eq = top_pos(head, |tt| is_punct(Some(tt), '='));
    let type_part = match eq {
        Some(e) => &head[..e],
        None => head,
    };
    let mut type_sub = if is_punct(type_part.first(), ':') {
        &type_part[1..]
    } else {
        type_part
    };
    let ty = ty(&mut type_sub)?;
    let expr = match eq {
        Some(e) => tokens_to_stream(&head[e + 1..]),
        None => TokenStream::new(),
    };
    *input = &input[end..];
    eat_punct(input, ';');
    Ok(ConstItem {
        span,
        ident,
        ty,
        expr,
    })
}

fn parse_static(input: &mut Input<'_>) -> PResult<StaticItem> {
    let mutability = eat_kw(input, "mut");
    let ident = crate::ident(input)?;
    let span = ident.span();
    let end = semi_pos(input).unwrap_or(input.len());
    let head = &input[..end];
    let eq = top_pos(head, |tt| is_punct(Some(tt), '='));
    let type_part = match eq {
        Some(e) => &head[..e],
        None => head,
    };
    let mut type_sub = if is_punct(type_part.first(), ':') {
        &type_part[1..]
    } else {
        type_part
    };
    let ty = ty(&mut type_sub)?;
    let expr = eq.map(|e| tokens_to_stream(&head[e + 1..]));
    *input = &input[end..];
    eat_punct(input, ';');
    Ok(StaticItem {
        span,
        mutability,
        ident,
        ty,
        expr,
    })
}

fn starts_macro(input: &Input<'_>) -> bool {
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

fn parse_macro(input: &mut Input<'_>) -> PResult<MacroItem> {
    let span = first_span(input);
    let path = crate::path::path(input)?;
    let bang = if is_punct(input.first(), '!') {
        let s = input[0].span();
        *input = &input[1..];
        s
    } else {
        return Err(ErrMode::Backtrack(SpanError::at(&*input, "`!`")));
    };
    // `macro_rules! name { … }` has a rule name between `!` and the group.
    if path.segments.len() == 1
        && path.segments[0].ident == "macro_rules"
        && matches!(input.first(), Some(TokenTree::Ident(_)))
    {
        crate::ident(input)?;
    }
    let group = match input.first() {
        Some(TokenTree::Group(_)) => {
            let g = match &input[0] {
                TokenTree::Group(g) => g.clone(),
                _ => unreachable!(),
            };
            *input = &input[1..];
            g
        }
        _ => {
            return Err(ErrMode::Backtrack(SpanError::at(
                &*input,
                "macro arguments",
            )))
        }
    };
    let semicolon = eat_punct(input, ';');
    Ok(MacroItem {
        span,
        path,
        bang,
        args: group.stream(),
        semicolon,
    })
}

/// Parse a standalone item from a `TokenStream`.
pub fn parse_item_stream(tokens: TokenStream) -> PResult<Item> {
    crate::parse_stream(tokens, parse_item)
}

// ---------------------------------------------------------------------------
// Tests — one per item form, plus helpers
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;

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
        assert!(sig.asyncness && sig.unsafety);
        assert!(!sig.constness);
        assert_eq!(sig.abi.unwrap().name.unwrap().to_string(), "\"C\"");
        assert_eq!(sig.ident.to_string(), "process");
        assert_eq!(sig.generics.params.len(), 2);
        assert_eq!(sig.generics.where_clause.unwrap().predicates.len(), 1);
        assert_eq!(sig.inputs.len(), 4);
        assert!(matches!(
            &sig.inputs[0],
            FnArg::Receiver(Receiver {
                reference: true,
                mutability: true,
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
        assert!(f.sig.variadic);
        assert!(matches!(f.body, FnBody::Semicolon));

        let c = parse_item_stream("const fn zero() -> u8 { 0 }".parse().unwrap()).unwrap();
        let ItemKind::Fn(f) = c.kind else { panic!() };
        assert!(f.sig.constness);
        assert!(f.sig.abi.is_none());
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
        assert!(t.unsafety);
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
        assert!(im.unsafety && im.negative && im.trait_.is_some());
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
        assert_eq!(c.expr.to_string(), "1 + 2");
        assert!(c.expr_ast().is_ok());

        let s = parse_item_stream("static mut COUNTER: u64 = 0;".parse().unwrap()).unwrap();
        let ItemKind::Static(s) = s.kind else {
            panic!()
        };
        assert!(s.mutability);
        assert!(s.expr.is_some());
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

        // The item span is the span of its first token, not `call_site`.
        let src: TokenStream = "fn f() {}".parse().unwrap();
        let first = src.clone().into_iter().next().unwrap().span();
        let parsed = parse_item_stream(src).unwrap();
        assert_eq!(format!("{:?}", parsed.span()), format!("{:?}", first));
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
        assert!(f.sig.constness && f.sig.unsafety);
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
        assert!(r.reference && !r.mutability);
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
        assert!(t.auto);
        assert_eq!(t.associated().count(), 3);
        let assoc = t.associated().collect::<Vec<_>>();
        assert!(matches!(assoc[0].kind, ItemKind::Type(_)));
        let ItemKind::Const(c) = &assoc[1].kind else {
            panic!()
        };
        assert!(c.expr.is_empty());

        let negative_generic =
            parse_item_stream("impl<T> !Send for Wrapper<T> {}".parse().unwrap()).unwrap();
        let ItemKind::Impl(im) = negative_generic.kind else {
            panic!()
        };
        assert!(im.negative);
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
        assert!(!s.mutability);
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
        assert!(f.sig.variadic);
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
        assert!(m.path.leading_colon == false);
        assert_eq!(m.path.segments.len(), 2);
        assert!(m.semicolon);
        assert!(!m.is_macro_rules());
    }
}
