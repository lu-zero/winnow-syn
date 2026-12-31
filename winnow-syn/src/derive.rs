//! Feature `derive`: the item a derive is applied to, as [`DeriveInput`].
//!
//! The parser follows the grammar syn accepts for derive input (visibility,
//! generics, where clauses, fields, variants and discriminants).  Rust tokens
//! outside the subset stay opaque via `Type`, but the *item* shape is parsed
//! structurally: every token is accounted for and unexpected tokens are
//! reported with a span instead of being silently dropped.
//!
//! A derive calls [`derive_input_with_helpers`].  [`derive_input`] is stricter about other macros' attributes.  [`derive_input_diagnostic`]
//! keeps parsing after a bad field or variant and returns every error it found
//! with its span, which is what a derive needs when several attributes are
//! wrong at once.

use crate::attrs::{foreign_attribute, Attribute};
use crate::generics::Generics;
use crate::tokens::{advance, advance_tokens};
use crate::ty::{ty_tokens, Type};
use crate::*;
use quote::ToTokens;

/// A struct, enum or union, as `#[derive(...)]` receives it.
#[derive(Debug, Clone)]
pub struct DeriveInput {
    /// The name's span.
    pub span: Span,
    /// The span of the `struct`, `enum` or `union` keyword, which syn's
    /// `Spanned` underlines for the item.
    pub keyword_span: Span,
    /// The span of the item's last token as written: the closing `}` of its
    /// body, or the `;` of a unit or tuple struct.  [`DeriveInput::whole_span`]
    /// ends here.
    pub close_span: Span,
    /// Its outer attributes, doc comments included.
    pub attrs: Vec<Attribute>,
    /// The visibility as written, empty when inherited.  [`visibility`] reads it.
    pub vis: TokenStream,
    /// The item's name.
    pub ident: Ident,
    /// The parameters, and the `where` clause wherever it was written.
    pub generics: Generics,
    /// The fields or the variants.
    pub data: Data,
}

/// What kind of item it is, with its fields or variants.
#[derive(Debug, Clone)]
pub enum Data {
    /// `struct`, in any of its three forms.
    Struct(Fields),
    /// `enum`, with its variants in order.
    Enum(Vec<Variant>),
    /// `union`, whose fields are always named.
    Union(Fields),
}

/// The fields of a struct, a union or a variant.
#[derive(Debug, Clone)]
pub enum Fields {
    /// `{ a: A, b: B }`, possibly empty.
    Named(Vec<Field>),
    /// `(A, B)`, possibly empty.
    Unnamed(Vec<Field>),
    /// No fields and no delimiters.
    Unit,
}

/// One field.
#[derive(Debug, Clone)]
pub struct Field {
    /// The name's span, or the type's for an unnamed field.
    pub span: Span,
    /// Span of the enclosing `( ... )` group for an unnamed (tuple) field,
    /// when the input parser retained those tokens. `None` for named fields.
    /// This is additive: [`Field::span`] keeps its original meaning (the name
    /// for a named field, the type otherwise).
    pub delim_span: Option<Span>,
    /// The span of the field's last token as written: the closing delimiter of
    /// its type, or its last kept token when it has none.
    /// [`Field::whole_span`] ends here.
    pub close_span: Span,
    /// The span of the type's first token as written.  [`Type::span`] is not
    /// always it: a reference starts at its inner type, so `&'a u8` would
    /// start at `u8`.  [`Field::whole_span`] starts here.
    pub ty_span: Span,
    /// Its attributes, doc comments included.
    pub attrs: Vec<Attribute>,
    /// The visibility as written, empty when inherited.
    pub vis: TokenStream,
    /// The name, or `None` in a tuple.
    pub ident: Option<Ident>,
    /// The type, parsed.
    pub ty: Type,
    /// The type's tokens as written, before parsing.  Emission re-emits from
    /// [`Field::ty`] instead; this is for consumers that need the original
    /// tokens and their spans.
    pub ty_tokens: TokenStream,
}

/// One variant of an enum.
#[derive(Debug, Clone)]
pub struct Variant {
    /// The name's span.
    pub span: Span,
    /// The span of the variant's last token as written: the closing delimiter
    /// of its fields, or its discriminant or name.  [`Variant::whole_span`]
    /// ends here.
    pub close_span: Span,
    /// Its attributes, doc comments included.
    pub attrs: Vec<Attribute>,
    /// The name.
    pub ident: Ident,
    /// Its fields.
    pub fields: Fields,
    /// The expression after `=`, as written.
    pub discriminant: Option<TokenStream>,
    /// The whole variant as it was written, from its first attribute.
    pub tokens: TokenStream,
}

/// The kind of item a derive was applied to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ItemKind {
    /// A struct with named fields, e.g. `struct S { a: u8 }`.
    StructNamed,
    /// A tuple struct with at least one field.
    StructUnnamed,
    /// A unit struct.
    StructUnit,
    /// An enum.
    Enum,
    /// A union.
    Union,
}

impl Data {
    /// The kind of item.  A struct with no fields is a unit struct, whatever its delimiters.
    pub fn kind(&self) -> ItemKind {
        match self {
            Data::Struct(Fields::Named(f)) if !f.is_empty() => ItemKind::StructNamed,
            Data::Struct(Fields::Named(_)) => ItemKind::StructUnit,
            Data::Struct(Fields::Unnamed(f)) if !f.is_empty() => ItemKind::StructUnnamed,
            Data::Struct(Fields::Unnamed(_)) => ItemKind::StructUnit,
            Data::Struct(Fields::Unit) => ItemKind::StructUnit,
            Data::Enum(_) => ItemKind::Enum,
            Data::Union(_) => ItemKind::Union,
        }
    }

    /// Whether it is an enum.
    pub fn is_enum(&self) -> bool {
        matches!(self, Data::Enum(_))
    }

    /// The fields of a struct or a union; `None` for an enum.
    pub fn fields(&self) -> Option<&Fields> {
        match self {
            Data::Struct(f) | Data::Union(f) => Some(f),
            Data::Enum(_) => None,
        }
    }

    /// The variants of an enum; `None` for a struct or a union.
    pub fn variants(&self) -> Option<&[Variant]> {
        match self {
            Data::Enum(v) => Some(v),
            _ => None,
        }
    }

    /// The fields of a struct, as syn's `DataStruct` holds them; `None` for
    /// an enum.
    pub fn as_struct(&self) -> Option<&Fields> {
        match self {
            Data::Struct(fields) => Some(fields),
            _ => None,
        }
    }

    /// The variants of an enum, as syn's `DataEnum` holds them; `None` for a
    /// struct or a union.
    pub fn as_enum(&self) -> Option<&[Variant]> {
        match self {
            Data::Enum(variants) => Some(variants),
            _ => None,
        }
    }

    /// The fields of a union, as syn's `DataUnion` holds them; `None` for an
    /// enum or a struct.
    pub fn as_union(&self) -> Option<&Fields> {
        match self {
            Data::Union(fields) => Some(fields),
            _ => None,
        }
    }
}

impl Fields {
    /// How many fields there are.
    pub fn len(&self) -> usize {
        match self {
            Fields::Named(f) | Fields::Unnamed(f) => f.len(),
            Fields::Unit => 0,
        }
    }

    /// Whether there are none.
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// The fields in order.
    pub fn iter(&self) -> impl Iterator<Item = &Field> {
        match self {
            Fields::Named(f) | Fields::Unnamed(f) => f.iter(),
            Fields::Unit => [].iter(),
        }
    }

    /// Whether they are written `{ a: A }`.
    pub fn is_named(&self) -> bool {
        matches!(self, Fields::Named(_))
    }
}

impl Variant {
    /// Span covering the leading attributes and the variant itself.
    ///
    /// The `span` field is just the ident's span.  This helper starts at the
    /// first attribute's `#` instead, so a diagnostic points at the whole
    /// variant.  `Span::join` returns `None` when the spans come from
    /// different files (or from a stable proc-macro), in which case the
    /// ident's span is returned unchanged.
    pub fn full_span(&self) -> Span {
        join_with_attrs(self.attrs.first().map(|attr| attr.span()), self.span)
    }

    /// Span covering the leading attributes and the whole variant as written,
    /// closing delimiter included, as syn's `Spanned` gives it.
    ///
    /// [`Variant::full_span`] keeps its older, narrower meaning (the
    /// attributes and the name).  Joining fails on stable proc macros and
    /// across files, where the first token's span is returned.
    pub fn whole_span(&self) -> Span {
        let first = self
            .attrs
            .first()
            .map(|attr| attr.span())
            .unwrap_or(self.span);
        first.join(self.close_span).unwrap_or(first)
    }
}

impl DeriveInput {
    /// Span covering the attributes, visibility and whole item as written,
    /// closing delimiter included, as syn's `Spanned` gives it.
    ///
    /// Joining fails on stable proc macros and across files, where the first
    /// token's span is returned.
    pub fn whole_span(&self) -> Span {
        let first = self
            .attrs
            .first()
            .map(|attr| attr.span())
            .or_else(|| {
                self.vis
                    .clone()
                    .into_iter()
                    .next()
                    .map(|token| token.span())
            })
            .unwrap_or(self.keyword_span);
        first.join(self.close_span).unwrap_or(first)
    }
}

impl Field {
    /// Span covering the leading attributes and the field itself (its name
    /// for a named field, its type otherwise).
    ///
    /// See [`Variant::full_span`] for the fallback behaviour when spans cannot
    /// be joined.
    pub fn full_span(&self) -> Span {
        join_with_attrs(self.attrs.first().map(|attr| attr.span()), self.span)
    }

    /// Span covering the enclosing parentheses of a tuple field, when the
    /// input parser retained that group.  Falls back to [`Field::full_span`]
    /// for named fields and for parsed inputs without a retained group.
    pub fn tuple_span(&self) -> Span {
        self.delim_span.unwrap_or_else(|| self.full_span())
    }

    /// Span covering the field, as syn's `Spanned` gives it: from the first
    /// attribute, visibility, name or type token to the field's last token as
    /// written, closing delimiters of the type included.
    ///
    /// [`Field::full_span`] keeps its older, narrower meaning (the attributes
    /// and the name, or the type).  Joining fails on stable proc macros and
    /// across files, where the first token's span is returned.
    pub fn whole_span(&self) -> Span {
        let first = self
            .attrs
            .first()
            .map(|attr| attr.span())
            .or_else(|| {
                self.vis
                    .clone()
                    .into_iter()
                    .next()
                    .map(|token| token.span())
            })
            .or_else(|| self.ident.as_ref().map(Ident::span))
            .unwrap_or(self.ty_span);
        first.join(self.close_span).unwrap_or(first)
    }
}

/// Join a leading attribute span with the item's own span.  Failure to join
/// (different files, stable proc-macro) leaves the item span untouched.
fn join_with_attrs(first_attr: Option<Span>, item: Span) -> Span {
    first_attr.and_then(|attr| attr.join(item)).unwrap_or(item)
}

/// A parsed visibility qualifier.  `vis` on the AST keeps the original
/// tokens; this type makes the qualifier inspectable for derives that care
/// about `pub` versus inherited visibility.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum VisibilityKind {
    /// Nothing written.
    #[default]
    Inherited,
    /// `pub`.
    Public,
    /// `pub(crate)`, `pub(super)`, `pub(self)` or `pub(in path)`.
    Restricted,
}

/// A visibility, as [`visibility`] reads it, or from its tokens with
/// [`TryFrom<TokenStream>`](Visibility).
#[derive(Debug, Clone)]
pub struct Visibility {
    /// Which one it is.
    pub kind: VisibilityKind,
    /// The `pub`, or the call site when inherited.
    pub span: Span,
    /// As written.
    pub tokens: TokenStream,
    /// The path of a restricted visibility: `crate` in `pub(crate)`, or what
    /// follows `in` in `pub(in path)`.
    pub path: Option<crate::path::Path>,
    /// The `in` of `pub(in path)`, if it was written.
    pub in_token: Option<Span>,
}

impl Default for Visibility {
    fn default() -> Self {
        Self {
            kind: VisibilityKind::Inherited,
            span: Span::call_site(),
            tokens: TokenStream::new(),
            path: None,
            in_token: None,
        }
    }
}

impl Visibility {
    /// Whether nothing was written.
    pub fn is_inherited(&self) -> bool {
        matches!(self.kind, VisibilityKind::Inherited)
    }

    /// Whether it is exactly `pub`.
    pub fn is_public(&self) -> bool {
        matches!(self.kind, VisibilityKind::Public)
    }

    /// Whether it is `pub(...)`.
    pub fn is_restricted(&self) -> bool {
        matches!(self.kind, VisibilityKind::Restricted)
    }
}

impl ToTokens for Visibility {
    fn to_tokens(&self, tokens: &mut TokenStream) {
        tokens.extend(self.tokens.clone());
    }
}

impl TryFrom<TokenStream> for Visibility {
    type Error = SpanError;

    fn try_from(tokens: TokenStream) -> std::result::Result<Self, SpanError> {
        visibility_from_tokens(tokens)
    }
}

fn is_punct(tt: &TokenTree, c: char) -> bool {
    matches!(tt, TokenTree::Punct(p) if p.as_char() == c)
}

fn is_kw(tt: &TokenTree, kw: &str) -> bool {
    matches!(tt, TokenTree::Ident(i) if i == kw)
}

fn tokens_to_stream(tokens: &[TokenTree]) -> TokenStream {
    let mut out = TokenStream::new();
    for tt in tokens {
        out.extend(std::iter::once(tt.clone()));
    }
    out
}

/// `SpanError::at` takes a reference to the input slice; this helper accepts
/// the slice directly so call sites read naturally.
fn err_at(tokens: &[TokenTree], expected: &'static str) -> SpanError {
    SpanError::at(tokens, expected)
}

/// Parse `pub`, `pub(crate)`, `pub(super)`, `pub(self)` or `pub(in path)`.
/// An inherited (empty) visibility is a successful parse of zero tokens.
///
/// Any other parenthesis group after `pub` is the type of a tuple field.  A
/// `$vis:vis` fragment arrives in an invisible group, which may be empty.
pub fn visibility(input: &mut Input<'_>) -> Result<Visibility> {
    crate::tokens::borrowed(input, visibility_tokens)
}

fn visibility_tokens(input: &mut Tokens<'_>) -> Result<Visibility> {
    if let Some(TokenTree::Group(g)) = input.first() {
        if g.delimiter() == Delimiter::None {
            let inner = token_vec(g.stream());
            let mut sub = Tokens::new(&inner);
            let vis = visibility_tokens(&mut sub)?;
            if sub.is_empty() {
                advance(input);
                return Ok(vis);
            }
        }
    }
    if !matches!(input.first(), Some(tt) if is_kw(tt, "pub")) {
        return Ok(Visibility::default());
    }
    let span = input[0].span();
    let mut end = 1;
    let mut kind = VisibilityKind::Public;
    let mut path = None;
    let mut in_token = None;
    if let Some(TokenTree::Group(g)) = input.get(1) {
        if g.delimiter() == Delimiter::Parenthesis {
            let inner = token_vec(g.stream());
            let restricted = match inner.as_slice() {
                [TokenTree::Ident(i)] if i == "crate" || i == "super" || i == "self" => {
                    Some((crate::path::Path::ident(i.clone()), None))
                }
                [first, rest @ ..] if is_kw(first, "in") => {
                    let mut sub = Tokens::new(rest);
                    let path = crate::path::path_tokens(&mut sub)?;
                    if !sub.is_empty() {
                        return Err(err_at(&sub, "end of visibility path"));
                    }
                    Some((path, Some(first.span())))
                }
                _ => None,
            };
            if let Some((restricted_path, restricted_in)) = restricted {
                end = 2;
                kind = VisibilityKind::Restricted;
                path = Some(restricted_path);
                in_token = restricted_in;
            }
        }
    }
    let vis = Visibility {
        kind,
        span,
        tokens: tokens_to_stream(&input[..end]),
        path,
        in_token,
    };
    advance_tokens(input, end);
    Ok(vis)
}

/// Parses a visibility from its tokens and rejects anything after it.
///
/// This is [`visibility`] for a retained token stream, such as
/// [`DeriveInput::vis`] or [`Field::vis`].  `Visibility::try_from` is the same
/// parse through the `TryFrom` impl.
///
/// ```
/// use winnow_syn::derive::{visibility_from_tokens, VisibilityKind};
///
/// let vis = visibility_from_tokens("pub(crate)".parse().unwrap()).unwrap();
/// assert_eq!(vis.kind, VisibilityKind::Restricted);
/// assert!(visibility_from_tokens("pub(crate) extra".parse().unwrap()).is_err());
/// ```
pub fn visibility_from_tokens(tokens: TokenStream) -> Result<Visibility> {
    crate::parse_stream_tokens(tokens, visibility_tokens)
}

/// How to treat errors and other macros' attributes, and the errors so far.
struct Ctx<'h> {
    errors: Vec<SpanError>,
    tolerant: bool,
    helpers: Helpers<'h>,
}

/// Which attributes must be a meta list.
#[derive(Clone, Copy)]
enum Helpers<'h> {
    /// Every attribute must be a meta list.
    Strict,
    /// Foreign attributes are kept, unless a segment of their path is one of
    /// these names.
    Declared(&'h [&'h str]),
}

impl Ctx<'_> {
    /// Records `error`; in strict mode it is returned instead.
    fn fail(&mut self, error: SpanError) -> Result<()> {
        self.errors.push(error);
        if self.tolerant {
            Ok(())
        } else {
            Err(self.errors.last().expect("just pushed").clone())
        }
    }
}

/// Recoverable parse step.  In strict mode the first error is returned; in
/// diagnostic mode it is collected and the caller skips the bad fragment.
fn recover<T>(result: Result<T>, ctx: &mut Ctx<'_>) -> Result<Option<T>> {
    match result {
        Ok(value) => Ok(Some(value)),
        Err(error) => {
            ctx.fail(error)?;
            Ok(None)
        }
    }
}

/// Parse the leading attributes one at a time, so that one malformed
/// attribute does not hide the rest of the item.
fn attributes_recover(input: &mut Tokens<'_>, ctx: &mut Ctx<'_>) -> Result<Vec<Attribute>> {
    let mut attrs = Vec::new();
    loop {
        let all = input.peek_finish();
        if !matches!(all.first(), Some(TokenTree::Punct(p)) if p.as_char() == '#') {
            break;
        }
        let mut end = 1;
        if matches!(all.get(1), Some(TokenTree::Punct(p)) if p.as_char() == '!') {
            end += 1;
        }
        if !matches!(all.get(end), Some(TokenTree::Group(g)) if g.delimiter() == Delimiter::Bracket)
        {
            ctx.fail(err_at(&all[end..], "attribute body"))?;
            advance_tokens(input, end);
            continue;
        }
        end += 1;
        let part = &all[..end];
        let helper = match ctx.helpers {
            Helpers::Strict => false,
            Helpers::Declared(helpers) => crate::attrs::is_helper_attribute(part, helpers),
        };
        let mut result = if helper {
            // A helper attribute is the derive's own: keep it as tokens even
            // when it is not a meta list, so that its grammar reads it.
            foreign_attribute(part, &[])
                .map(|attr| vec![attr])
                .ok_or_else(|| SpanError::at(part, "attribute body"))
        } else {
            crate::attrs::attributes_tokens(&mut Tokens::new(part))
        };
        if result.is_err() && !helper {
            if let Helpers::Declared(helpers) = ctx.helpers {
                if let Some(attr) = foreign_attribute(part, helpers) {
                    result = Ok(vec![attr]);
                }
            }
        }
        match recover(result, ctx)? {
            Some(parsed) => attrs.extend(parsed),
            None => {
                let span = part
                    .first()
                    .map(TokenTree::span)
                    .unwrap_or_else(Span::call_site);
                ctx.errors
                    .push(SpanError::new(span, "skipping malformed attribute"));
            }
        }
        advance_tokens(input, end);
    }
    Ok(attrs)
}

/// Find where the item body starts: the first brace group, parenthesis group
/// or `;` outside angle brackets.  Inside a leading `where` clause, where
/// parentheses belong to bounds (`Fn()`), the last parenthesis group is used.
fn find_body_start(input: &[TokenTree]) -> usize {
    let mut angles = Angles::default();
    let mut in_where = false;
    let mut paren = None;
    for (i, tt) in input.iter().enumerate() {
        angles.step(tt);
        if angles.depth > 0 {
            continue;
        }
        match tt {
            TokenTree::Ident(kw) if kw == "where" => in_where = true,
            TokenTree::Group(g) if g.delimiter() == Delimiter::Brace => return i,
            TokenTree::Group(g) if g.delimiter() == Delimiter::Parenthesis => {
                if !in_where {
                    return i;
                }
                paren = Some(i);
            }
            TokenTree::Punct(p) if p.as_char() == ';' => return i,
            _ => {}
        }
    }
    paren.unwrap_or(input.len())
}

/// Where the first variant in `tokens` ends: its `,` or the end of the list.
/// Only a discriminant can contain `<`, where it is usually an operator; it
/// opens generic arguments only after `::`, `as` or another operator.
fn variant_end(tokens: &[TokenTree]) -> usize {
    let (end, unclosed) = scan_variant(tokens, &[]);
    // An unclosed `<` after `as` was a comparison, as in `x as u8 < y`: read
    // the ones that stayed open as comparisons and scan again.
    match unclosed.is_empty() {
        true => end,
        false => scan_variant(tokens, &unclosed).0,
    }
}

/// The `,` that ends the variant, and the positions of the `<` still open there.
/// Opens listed in `comparisons` are read as comparisons.
fn scan_variant(tokens: &[TokenTree], comparisons: &[usize]) -> (usize, Vec<usize>) {
    let mut scan = VariantScan::default();
    let mut open = Vec::new();
    for (i, tt) in tokens.iter().enumerate() {
        if comparisons.binary_search(&i).is_ok() {
            continue;
        }
        let depth = scan.depth;
        if matches!(scan.step(tt), Step::End) {
            return (i, open);
        }
        match scan.depth.cmp(&depth) {
            std::cmp::Ordering::Greater => open.push(i),
            std::cmp::Ordering::Less => {
                open.pop();
            }
            std::cmp::Ordering::Equal => {}
        }
    }
    (tokens.len(), open)
}

/// What the scan saw last, which decides what the next `<` or `>` means.
#[derive(Default, Clone, Copy, PartialEq)]
enum Last {
    /// An identifier, literal or group ended an operand: `<` compares.
    #[default]
    Operand,
    /// An operator or `as` came before: `<` opens generic arguments.
    Operator,
    /// A `-` came before: the next `>` is the one of `->`.
    Dash,
    /// A type after `as` is being read: its path segments keep `<` opening.
    InType,
}

enum Step {
    Continue,
    End,
}

/// The state of a variant scan: the angle depth, and the token before.
#[derive(Default)]
struct VariantScan {
    depth: usize,
    last: Last,
}

impl VariantScan {
    fn step(&mut self, tt: &TokenTree) -> Step {
        let TokenTree::Punct(p) = tt else {
            self.last = match tt {
                TokenTree::Ident(word) if word == "as" => Last::InType,
                _ if self.last == Last::InType => Last::InType,
                _ => Last::Operand,
            };
            return Step::Continue;
        };
        match p.as_char() {
            ',' if self.depth == 0 => return Step::End,
            '>' if self.depth > 0 => {
                if self.last != Last::Dash {
                    self.depth -= 1;
                }
                if self.last != Last::InType {
                    self.last = Last::Operand;
                }
                return Step::Continue;
            }
            '<' if self.depth > 0 || self.last != Last::Operand => {
                self.depth += 1;
                if self.last != Last::InType {
                    self.last = Last::Operator;
                }
                return Step::Continue;
            }
            // The second half of `<<` is not a generic list either.
            '<' => {
                self.last = if p.spacing() == proc_macro2::Spacing::Alone {
                    Last::Operator
                } else {
                    Last::Operand
                };
                return Step::Continue;
            }
            ':' if self.last == Last::InType => return Step::Continue,
            _ => {}
        }
        self.last = if p.as_char() == '-' {
            Last::Dash
        } else {
            Last::Operator
        };
        Step::Continue
    }
}

/// The position of the field's top-level `:`, before the next top-level comma.
/// A `::` is a path separator, and a colon inside generic arguments or groups
/// does not separate a field name from its type.
fn field_colon(tokens: &[TokenTree]) -> Option<usize> {
    let mut angles = Angles::default();
    let mut i = 0;
    while i < tokens.len() {
        if let TokenTree::Punct(p) = &tokens[i] {
            let c = p.as_char();
            if angles.depth == 0 {
                if c == ',' {
                    return None;
                }
                if c == ':' {
                    // A `::` starts with a joint `:`; in `S: ::a::B` the lone `:` comes first.
                    if p.spacing() == proc_macro2::Spacing::Joint
                        && tokens.get(i + 1).is_some_and(|tt| is_punct(tt, ':'))
                    {
                        i += 2;
                        continue;
                    }
                    return Some(i);
                }
            }
        }
        angles.step(&tokens[i]);
        i += 1;
    }
    None
}

/// Skips the rest of a field, up to the next top-level comma.
fn skip_to_comma(input: &mut Tokens<'_>) {
    let mut angles = Angles::default();
    while let Some(tt) = input.first() {
        if angles.depth == 0 && crate::is_comma(tt) {
            break;
        }
        angles.step(tt);
        advance(input);
    }
}

/// Reads one field from `input`, up to the next top-level comma, which the
/// caller consumes.
fn field_from_stream(
    input: &mut Tokens<'_>,
    named: bool,
    ctx: &mut Ctx<'_>,
) -> Result<Option<Field>> {
    let attrs = attributes_recover(input, ctx)?;
    let vis = visibility_tokens(input)?;
    // Only named fields have a `name: Type` separator.  Looking for a colon
    // in unnamed fields would mistake `std::collections::HashMap` for one.
    let name = if named {
        let rest = input.peek_finish();
        let Some(colon) = field_colon(rest) else {
            return Err(err_at(rest, "`:"));
        };
        let before = &rest[..colon];
        let name_pos = before
            .iter()
            .rposition(|tt| matches!(tt, TokenTree::Ident(_)))
            .ok_or_else(|| err_at(before, "field name"))?;
        let name = match &before[name_pos] {
            TokenTree::Ident(i) => i.clone(),
            _ => unreachable!(),
        };
        if name_pos > 0 {
            ctx.fail(err_at(before, "unexpected tokens before field name"))?;
        }
        advance_tokens(input, colon + 1);
        Some(name)
    } else {
        None
    };
    if input.is_empty() || crate::is_comma(&input[0]) {
        ctx.fail(err_at(input.peek_finish(), "field type"))?;
        return Ok(None);
    }
    let before = input.clone();
    let ty_span = before.first().map_or_else(Span::call_site, TokenTree::span);
    let ty = ty_tokens(input)?;
    let consumed = before.len() - input.len();
    // The last token of the field, closing delimiters of the type included.
    let close_span = consumed
        .checked_sub(1)
        .map(|last| before[last].span())
        .unwrap_or_else(|| ty.span());
    let after = input.peek_finish();
    if !after.is_empty() && !crate::is_comma(&after[0]) {
        ctx.fail(err_at(after, "end of field type"))?;
    }
    let span = name.as_ref().map(Ident::span).unwrap_or_else(|| ty.span());
    Ok(Some(Field {
        span,
        delim_span: None,
        close_span,
        ty_span,
        attrs,
        vis: vis.tokens,
        ident: name,
        ty,
        ty_tokens: tokens_to_stream(&before[..consumed]),
    }))
}

fn parse_fields(
    tokens: &[TokenTree],
    named: bool,
    delim_span: Option<Span>,
    ctx: &mut Ctx<'_>,
) -> Result<Fields> {
    let mut input = Tokens::new(tokens);
    let mut fields = Vec::new();
    loop {
        // What the split on commas left empty between two of them.
        while matches!(input.first(), Some(tt) if crate::is_comma(tt)) {
            advance(&mut input);
        }
        if input.is_empty() {
            break;
        }
        if let Some(mut field) = field_from_stream(&mut input, named, ctx)? {
            field.delim_span = delim_span;
            fields.push(field);
        }
        skip_to_comma(&mut input);
        if !input.is_empty() {
            advance(&mut input);
        }
    }
    Ok(if named {
        Fields::Named(fields)
    } else {
        Fields::Unnamed(fields)
    })
}

/// The tokens of a group that a parser has just opened.  The outer flattening
/// already walked into parenthesis and bracket groups; a brace group is opaque
/// to it, so its contents are spliced here and they are walked once.
fn opened_group_tokens(group: &Group) -> Vec<TokenTree> {
    let tokens = token_vec(group.stream());
    if group.delimiter() == Delimiter::Brace {
        crate::flatten_invisible_owned(tokens)
    } else {
        tokens
    }
}

fn variant_from_part(part: &[TokenTree], ctx: &mut Ctx<'_>) -> Result<Option<Variant>> {
    let mut input = Tokens::new(part);
    let attrs = attributes_recover(&mut input, ctx)?;
    let ident = crate::tokens::ident(&mut input)?.clone();
    let fields = match input.first() {
        Some(TokenTree::Group(g)) if g.delimiter() == Delimiter::Parenthesis => {
            let paren_span = g.span();
            let inner = opened_group_tokens(g);
            advance(&mut input);
            parse_fields(&inner, false, Some(paren_span), ctx)?
        }
        Some(TokenTree::Group(g)) if g.delimiter() == Delimiter::Brace => {
            let inner = opened_group_tokens(g);
            advance(&mut input);
            parse_fields(&inner, true, None, ctx)?
        }
        _ => Fields::Unit,
    };
    let discriminant = if matches!(input.first(), Some(TokenTree::Punct(p)) if p.as_char() == '=') {
        advance(&mut input);
        if input.is_empty() {
            return Err(err_at(&input, "discriminant"));
        }
        Some(tokens_to_stream(input.peek_finish()))
    } else {
        None
    };
    let span = ident.span();
    let close_span = part.last().map(TokenTree::span).unwrap_or(span);
    Ok(Some(Variant {
        span,
        close_span,
        attrs,
        ident,
        fields,
        discriminant,
        tokens: tokens_to_stream(part),
    }))
}

fn parse_variants(tokens: &[TokenTree], ctx: &mut Ctx<'_>) -> Result<Vec<Variant>> {
    let mut out = Vec::new();
    let mut rest = tokens;
    while !rest.is_empty() {
        let (part, tail) = rest.split_at(variant_end(rest));
        rest = tail.get(1..).unwrap_or_default();
        if part.is_empty() {
            continue;
        }
        if let Some(variant) = variant_from_part(part, ctx)? {
            out.push(variant);
        }
    }
    Ok(out)
}

fn derive_input_impl(input: TokenStream, ctx: &mut Ctx<'_>) -> Result<DeriveInput> {
    let all = crate::flatten_invisible_vec(input);
    let mut input = Tokens::new(&all);
    let attrs = attributes_recover(&mut input, ctx)?;

    let vis = visibility_tokens(&mut input)?;
    let rest = input.peek_finish();
    let kind_pos = rest
        .iter()
        .position(|tt| is_kw(tt, "struct") || is_kw(tt, "enum") || is_kw(tt, "union"))
        .ok_or_else(|| err_at(rest, "struct/enum/union"))?;
    if kind_pos != 0 {
        ctx.fail(err_at(&rest[..kind_pos], "unexpected tokens before item"))?;
    }
    advance_tokens(&mut input, kind_pos);
    let keyword_span = rest[kind_pos].span();
    let kind = match &rest[kind_pos] {
        TokenTree::Ident(i) if i == "struct" => "struct",
        TokenTree::Ident(i) if i == "enum" => "enum",
        TokenTree::Ident(i) if i == "union" => "union",
        _ => unreachable!(),
    };
    advance(&mut input);
    let name = crate::tokens::ident(&mut input)?.clone();

    // Generics and the where clause end where the body starts.
    let rest = input.peek_finish();
    let body_pos = find_body_start(rest);
    let mut head = Tokens::new(&rest[..body_pos]);
    let mut generics = crate::generics::generics_tokens(&mut head)?;
    if !head.is_empty() {
        ctx.fail(err_at(&head, "end of generics"))?;
    }
    advance_tokens(&mut input, body_pos);

    let data = if kind == "struct"
        && matches!(input.first(), Some(TokenTree::Punct(p)) if p.as_char() == ';')
    {
        Data::Struct(Fields::Unit)
    } else {
        let group = match input.peek_token() {
            Some(TokenTree::Group(g)) => g.clone(),
            _ => return Err(err_at(&input, "body")),
        };
        // Its fields or variants are parsed here, so they are spliced once.
        let inner = opened_group_tokens(&group);
        advance(&mut input);
        match group.delimiter() {
            Delimiter::Brace if kind == "enum" => Data::Enum(parse_variants(&inner, ctx)?),
            Delimiter::Brace if kind == "union" => {
                Data::Union(parse_fields(&inner, true, None, ctx)?)
            }
            Delimiter::Brace => Data::Struct(parse_fields(&inner, true, None, ctx)?),
            Delimiter::Parenthesis if kind == "struct" => {
                let paren_span = group.span();
                Data::Struct(parse_fields(&inner, false, Some(paren_span), ctx)?)
            }
            _ => return Err(err_at(&input, "struct/enum body")),
        }
    };
    // A tuple struct may place its `where` clause after the field list.
    if matches!(input.first(), Some(TokenTree::Ident(i)) if i == "where") {
        let rest = input.peek_finish();
        let end = rest
            .iter()
            .position(|tt| is_punct(tt, ';'))
            .unwrap_or(rest.len());
        let mut clause = Tokens::new(&rest[..end]);
        let trailing = crate::generics::generics_tokens(&mut clause)?;
        generics.extend_where(trailing.where_clause);
        advance_tokens(&mut input, end);
    }
    if matches!(input.first(), Some(TokenTree::Punct(p)) if p.as_char() == ';') {
        advance(&mut input);
    }
    if !input.is_empty() {
        ctx.fail(err_at(&input, "end of item"))?;
    }
    let span = name.span();
    let consumed = all.len() - input.len();
    // The last token of the item, its body's closing delimiter included.
    let close_span = consumed
        .checked_sub(1)
        .map(|last| all[last].span())
        .unwrap_or(span);
    Ok(DeriveInput {
        span,
        keyword_span,
        close_span,
        attrs,
        vis: vis.tokens,
        ident: name,
        generics,
        data,
    })
}

/// Parse a `struct` / `enum` / `union` item into the derive input subset.
///
/// This is the `parse_quote!`-style entry point: build a `TokenStream` (with
/// `quote!`, `str::parse`, or retained tokens) and call this function.  The
/// only difference from `syn::parse_quote!` is that parse failures are
/// returned as a span-bearing [`SpanError`] instead of panicking, so a
/// synthetic input for a derive can be constructed without a separate
/// builder API.
///
/// Every attribute must be a meta list.  A derive should normally call
/// [`derive_input_with_helpers`], because the item can also carry attributes
/// of other macros.
pub fn derive_input(input: TokenStream) -> Result<DeriveInput> {
    strict_derive_input(input, Helpers::Strict)
}

/// Like [`derive_input`], but attributes whose first path segment is one of
/// `helpers` are kept as tokens instead of being read as meta lists: their
/// [`Attribute::meta`] is empty and the derive reads them with its own grammar
/// ([`Attribute::parse_args`], [`Attribute::args`] or
/// [`meta_list_tokens`](crate::attrs::meta_list_tokens)).  Pass the names from
/// `#[proc_macro_derive(..., attributes(...))]`.
///
/// An attribute of another macro that is not a meta list, such as
/// `#[error("...")]`, is also kept with an empty [`Attribute::meta`].
pub fn derive_input_with_helpers(input: TokenStream, helpers: &[&str]) -> Result<DeriveInput> {
    strict_derive_input(input, Helpers::Declared(helpers))
}

fn strict_derive_input(input: TokenStream, helpers: Helpers<'_>) -> Result<DeriveInput> {
    let mut ctx = Ctx {
        errors: Vec::new(),
        tolerant: false,
        helpers,
    };
    let item = derive_input_impl(input, &mut ctx)?;
    match ctx.errors.into_iter().next() {
        Some(error) => Err(error),
        None => Ok(item),
    }
}

/// Tolerant variant: returns the item (with bad fields/variants skipped) and
/// every diagnostic found, so a derive can report all problems at once.
pub fn derive_input_diagnostic(input: TokenStream) -> (Option<DeriveInput>, Vec<SpanError>) {
    let mut ctx = Ctx {
        errors: Vec::new(),
        tolerant: true,
        helpers: Helpers::Strict,
    };
    let item = derive_input_impl(input, &mut ctx).ok();
    (item, ctx.errors)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn named_struct() {
        let input: TokenStream = r#"
            #[derive(Debug, Serialize)]
            #[deser(rename_all = "camelCase")]
            pub struct Account<'a, T: Clone> where T: Send, T: Fn(u8) -> u8 {
                id: u64,
                #[deser(default)]
                holder: &'a str,
                extra: std::collections::HashMap<String, T>,
            }
        "#
        .parse()
        .unwrap();
        let parsed = derive_input(input).unwrap();
        assert_eq!(parsed.ident.to_string(), "Account");
        assert_eq!(parsed.attrs.len(), 2);
        assert_eq!(parsed.generics.params.len(), 2);
        assert!(parsed.generics.where_clause.is_some());
        let Data::Struct(Fields::Named(fields)) = parsed.data else {
            panic!()
        };
        assert_eq!(fields.len(), 3);
        assert_eq!(fields[1].attrs.len(), 1);
        assert!(matches!(fields[1].ty, Type::Ref { .. }));
    }

    #[test]
    fn field_type_tokens_cover_exactly_the_type() {
        let input: TokenStream = "struct S { a: Option<()>, b: u32 }".parse().unwrap();
        let parsed = derive_input(input).unwrap();
        let Data::Struct(Fields::Named(fields)) = parsed.data else {
            panic!()
        };
        let tokens: Vec<_> = fields[0].ty_tokens.clone().into_iter().collect();
        assert_eq!(tokens.len(), 4, "the name and the comma are excluded");
        assert_eq!(tokens[0].to_string(), "Option");
        assert_eq!(tokens[3].to_string(), ">");
        let Data::Struct(Fields::Unnamed(fields)) =
            derive_input("struct P(u32, String);".parse().unwrap())
                .unwrap()
                .data
        else {
            panic!()
        };
        assert_eq!(fields[1].ty_tokens.to_string(), "String");
    }

    #[test]
    fn tuple_and_unit_structs() {
        let pair = derive_input("pub(crate) struct Pair(u32, String);".parse().unwrap()).unwrap();
        assert!(matches!(pair.data, Data::Struct(Fields::Unnamed(ref f)) if f.len() == 2));
        assert!(pair.vis.to_string().contains("crate"));
        let marker = derive_input("struct Marker;".parse().unwrap()).unwrap();
        assert!(matches!(marker.data, Data::Struct(Fields::Unit)));
        assert_eq!(marker.data.kind(), ItemKind::StructUnit);
    }

    #[test]
    fn visibility_forms() {
        use quote::ToTokens;
        for (text, kind, path, has_in) in [
            ("pub struct A;", VisibilityKind::Public, &[][..], false),
            (
                "pub(crate) struct B;",
                VisibilityKind::Restricted,
                &["crate"][..],
                false,
            ),
            (
                "pub(in crate::inner) struct C;",
                VisibilityKind::Restricted,
                &["crate", "inner"][..],
                true,
            ),
            (
                "pub(super) struct D;",
                VisibilityKind::Restricted,
                &["super"][..],
                false,
            ),
            ("struct E;", VisibilityKind::Inherited, &[][..], false),
        ] {
            let all = token_vec(text.parse().unwrap());
            let mut input: Input<'_> = &all;
            let vis = visibility(&mut input).unwrap();
            assert_eq!(vis.kind, kind, "{text}");
            let names: Vec<String> = vis
                .path
                .iter()
                .flat_map(|path| path.idents())
                .map(|ident| ident.to_string())
                .collect();
            assert_eq!(names, path, "{text}");
            assert_eq!(vis.in_token.is_some(), has_in, "{text}");
            assert_eq!(vis.is_inherited(), kind == VisibilityKind::Inherited);
            assert_eq!(vis.is_public(), kind == VisibilityKind::Public);
            assert_eq!(vis.is_restricted(), kind == VisibilityKind::Restricted);

            let again = Visibility::try_from(vis.tokens.clone()).unwrap();
            assert_eq!(again.kind, kind, "{text}");
            assert_eq!(
                again.to_token_stream().to_string(),
                vis.tokens.to_string(),
                "{text}"
            );
        }

        assert!(Visibility::default().is_inherited());

        // A parenthesised type after `pub` is a tuple field, not a visibility.
        let all = token_vec("pub (u8)".parse().unwrap());
        let mut input: Input<'_> = &all;
        let vis = visibility(&mut input).unwrap();
        assert!(vis.is_public());
        assert_eq!(input.len(), 1);
    }

    #[test]
    fn visibility_from_tokens_reads_and_rejects() {
        let vis = visibility_from_tokens("pub(in crate::inner)".parse().unwrap()).unwrap();
        assert_eq!(vis.kind, VisibilityKind::Restricted);
        assert!(vis.in_token.is_some());
        assert_eq!(vis.tokens.to_string(), "pub (in crate :: inner)");

        // The empty stream is an inherited visibility, as it is for `visibility`.
        assert!(visibility_from_tokens(TokenStream::new())
            .unwrap()
            .is_inherited());

        // Leftovers are rejected.
        let error = visibility_from_tokens("pub extra".parse().unwrap()).unwrap_err();
        assert_eq!(error.expected, "end of input");

        // Invalid input fails with a message, not just an error.
        for (source, expected) in [
            ("pub(in)", "token"),
            ("pub(in a::)", "end of visibility path"),
        ] {
            let error = visibility_from_tokens(source.parse().unwrap()).unwrap_err();
            assert_eq!(error.message(), expected, "{source}");
        }
    }

    #[test]
    fn enum_representations() {
        let input: TokenStream = r#"
            #[deser(tag = "kind", content = "data")]
            enum Message<T> {
                Unit,
                Newtype(T),
                Tuple(u8, String),
                Struct { #[deser(skip)] id: u64, body: T },
                Code = 42,
                Negative = -7,
                Next,
            }
        "#
        .parse()
        .unwrap();
        let parsed = derive_input(input).unwrap();
        let Data::Enum(variants) = parsed.data else {
            panic!()
        };
        assert_eq!(variants.len(), 7);
        assert!(matches!(variants[0].fields, Fields::Unit));
        assert_eq!(variants[2].fields.len(), 2);
        assert!(matches!(variants[3].fields, Fields::Named(_)));
        assert_eq!(variants[4].discriminant.as_ref().unwrap().to_string(), "42");
        assert_eq!(
            variants[5].discriminant.as_ref().unwrap().to_string(),
            "- 7"
        );
        assert!(variants[6].discriminant.is_none());
    }

    #[test]
    fn variant_end_stops_after_a_discriminant() {
        let split = |source: &str| {
            let tokens: Vec<TokenTree> =
                source.parse::<TokenStream>().unwrap().into_iter().collect();
            let part: TokenStream = tokens[..variant_end(&tokens)].iter().cloned().collect();
            part.to_string().replace(' ', "")
        };
        for (source, want) in [
            ("A, B", "A"),
            ("A = 42, B", "A=42"),
            ("A = -7, B", "A=-7"),
            ("A = 1 << 2, B", "A=1<<2"),
            ("A = X << 2, B", "A=X<<2"),
            ("A = X < Y, B", "A=X<Y"),
            ("A = Foo::<u8, u16>::new(), B", "A=Foo::<u8,u16>::new()"),
            ("A = <A as Tr<B, C>>::T, B", "A=<AasTr<B,C>>::T"),
            ("A = F::<fn() -> A, B>::X, B", "A=F::<fn()->A,B>::X"),
            ("A = x as u8 < y, B", "A=xasu8<y"),
            ("A = x as Foo<u8, u16>, B", "A=xasFoo<u8,u16>"),
            ("A = x as Foo<u8, u16> + 1, B", "A=xasFoo<u8,u16>+1"),
        ] {
            assert_eq!(split(source), want, "{source}");
        }
    }

    #[test]
    fn union_and_tuple_where_clause() {
        let union = derive_input("union Bits { a: u64, b: f64 }".parse().unwrap()).unwrap();
        assert!(matches!(union.data, Data::Union(Fields::Named(ref f)) if f.len() == 2));
        let tuple =
            derive_input("struct Wrap<T>(T) where T: Fn() -> u8;".parse().unwrap()).unwrap();
        assert!(matches!(tuple.data, Data::Struct(Fields::Unnamed(ref f)) if f.len() == 1));
        // The `;` ends the item, not the last bound.
        let bounds = &tuple.generics.where_clause.unwrap().predicates[0].bounds;
        assert!(
            matches!(&bounds[0], crate::generics::Bound::Trait(ty) if !matches!(ty, crate::ty::Type::Opaque(_))),
            "{bounds:?}"
        );
    }

    #[test]
    fn whole_field_span_covers_the_field() {
        let parsed =
            derive_input("struct S { #[a] pub(crate) name: u8 }".parse().unwrap()).unwrap();
        let Data::Struct(Fields::Named(fields)) = parsed.data else {
            panic!()
        };
        assert_eq!(
            fields[0].whole_span().source_text().as_deref(),
            Some("#[a] pub(crate) name: u8")
        );

        let parsed = derive_input("struct T(pub u8);".parse().unwrap()).unwrap();
        let Data::Struct(Fields::Unnamed(fields)) = parsed.data else {
            panic!()
        };
        assert_eq!(
            fields[0].whole_span().source_text().as_deref(),
            Some("pub u8")
        );

        // A reference's Type span starts at its inner type.
        let parsed = derive_input("struct R(&'a u8);".parse().unwrap()).unwrap();
        let Data::Struct(Fields::Unnamed(fields)) = parsed.data else {
            panic!()
        };
        assert_eq!(
            fields[0].whole_span().source_text().as_deref(),
            Some("&'a u8")
        );
    }

    #[test]
    fn whole_field_span_covers_the_type_delimiters() {
        // The closing `>` of the generic arguments is not in the type AST, but
        // the field keeps the last token it was written with.
        let parsed = derive_input("struct S { name: Vec<u8> }".parse().unwrap()).unwrap();
        let Data::Struct(Fields::Named(fields)) = parsed.data else {
            panic!()
        };
        assert_eq!(
            fields[0].whole_span().source_text().as_deref(),
            Some("name: Vec<u8>")
        );

        let parsed = derive_input("struct T([(u8, u16); 2]);".parse().unwrap()).unwrap();
        let Data::Struct(Fields::Unnamed(fields)) = parsed.data else {
            panic!()
        };
        assert_eq!(
            fields[0].whole_span().source_text().as_deref(),
            Some("[(u8, u16); 2]")
        );
    }

    #[test]
    fn whole_spans_cover_the_closing_delimiters() {
        let parsed = derive_input("pub enum E { #[a] V(u8) }".parse().unwrap()).unwrap();
        assert_eq!(
            parsed.whole_span().source_text().as_deref(),
            Some("pub enum E { #[a] V(u8) }")
        );
        let Data::Enum(variants) = parsed.data else {
            panic!()
        };
        assert_eq!(
            variants[0].whole_span().source_text().as_deref(),
            Some("#[a] V(u8)")
        );

        // A unit struct ends at its `;`.
        let parsed = derive_input("struct U;".parse().unwrap()).unwrap();
        assert_eq!(
            parsed.whole_span().source_text().as_deref(),
            Some("struct U;")
        );
    }

    #[test]
    fn data_accessors_are_per_kind() {
        let unit = derive_input("struct U;".parse().unwrap()).unwrap();
        assert!(matches!(unit.data.as_struct(), Some(Fields::Unit)));
        assert!(unit.data.as_enum().is_none());
        assert!(unit.data.as_union().is_none());

        let en = derive_input("enum E { A, B(u8) }".parse().unwrap()).unwrap();
        assert_eq!(en.data.as_enum().unwrap().len(), 2);
        assert!(en.data.as_struct().is_none());
        assert!(en.data.as_union().is_none());

        let un = derive_input("union U { a: u8 }".parse().unwrap()).unwrap();
        assert!(matches!(un.data.as_union(), Some(Fields::Named(f)) if f.len() == 1));
        assert!(un.data.as_struct().is_none());
        assert!(un.data.as_enum().is_none());
    }

    #[test]
    fn diagnostics_collect_bad_fields() {
        let input: TokenStream = "struct S { good: u8, bad: , also: u32 }".parse().unwrap();
        let (item, errors) = derive_input_diagnostic(input);
        assert!(!errors.is_empty());
        let item = item.unwrap();
        let Data::Struct(Fields::Named(fields)) = item.data else {
            panic!()
        };
        assert_eq!(fields.len(), 2);
        assert_eq!(fields[0].ident.as_ref().unwrap().to_string(), "good");
        assert_eq!(fields[1].ident.as_ref().unwrap().to_string(), "also");
    }

    #[test]
    fn trailing_tokens_are_an_error() {
        let input: TokenStream = "struct S { a: u8 } trailing".parse().unwrap();
        assert!(derive_input(input).is_err());
    }

    #[test]
    fn strict_mode_returns_the_first_error() {
        let input: TokenStream = "struct S { a: , b: } trailing".parse().unwrap();
        let error = derive_input(input.clone()).unwrap_err();
        let (item, errors) = derive_input_diagnostic(input);
        assert!(item.is_some());
        assert!(errors.len() > 1, "{errors:?}");
        assert_eq!(format!("{error:?}"), format!("{:?}", errors[0]));
    }

    #[test]
    fn helpers_policy_decides_which_attributes_must_be_meta() {
        let input: TokenStream = r#"#[error("{0}", .x)] struct S;"#.parse().unwrap();
        assert!(derive_input(input.clone()).is_err());
        assert!(derive_input_with_helpers(input.clone(), &[]).is_ok());

        // A helper is the derive's own: it is kept as tokens, so the derive's
        // grammar reads it, and it need not be a meta list.
        let parsed = derive_input_with_helpers(input, &["error"]).unwrap();
        assert!(parsed.attrs[0].meta().is_empty());
        assert!(parsed.attrs[0].args().is_some());

        let input: TokenStream = r#"#[error(rename = "x")] struct S;"#.parse().unwrap();
        let parsed = derive_input_with_helpers(input, &["error"]).unwrap();
        assert!(parsed.attrs[0].meta().is_empty());
    }

    #[test]
    fn a_doc_helper_is_still_a_doc() {
        let input: TokenStream = "/// first\n#[doc = \" second\"] struct S;".parse().unwrap();
        let parsed = derive_input_with_helpers(input, &["doc"]).unwrap();
        assert_eq!(parsed.attrs.len(), 2);
        // Helpers keep their entries as tokens, but a doc is read from them anyway.
        assert!(parsed.attrs[0].meta().is_empty());
        assert_eq!(parsed.attrs[0].doc_text().as_deref(), Some(" first"));
        assert_eq!(parsed.attrs[1].doc_text().as_deref(), Some(" second"));
        #[cfg(feature = "meta")]
        assert!(matches!(
            parsed.attrs[0].form(&["doc"]).unwrap(),
            crate::meta::AttrForm::Doc(_)
        ));
    }

    #[test]
    fn full_span_covers_attributes() {
        let input: TokenStream = r#"
            enum E {
                #[first]
                #[second]
                V {
                    #[field_attr]
                    f: u8,
                },
                Plain,
            }
        "#
        .parse()
        .unwrap();
        let parsed = derive_input(input).unwrap();
        let Data::Enum(variants) = parsed.data else {
            panic!()
        };

        // The existing `span` fields still refer only to the ident/name.
        assert_eq!(variants[0].span.start(), variants[0].ident.span().start());
        assert_eq!(variants[0].span.start().line, 5);

        // `full_span` reaches back to the first attribute's `#`.
        assert_eq!(variants[0].full_span().start().line, 3);
        assert_eq!(variants[0].full_span().end(), variants[0].span.end());

        // A variant without attributes is unchanged.
        assert_eq!(variants[1].full_span().start(), variants[1].span.start());
        assert_eq!(variants[1].full_span().end(), variants[1].span.end());

        let Fields::Named(fields) = &variants[0].fields else {
            panic!()
        };
        assert_eq!(fields[0].span.start().line, 7);
        assert_eq!(fields[0].full_span().start().line, 6);
        assert_eq!(fields[0].full_span().end(), fields[0].span.end());
    }

    #[test]
    fn unnamed_fields_retain_paren_span() {
        let tuple =
            derive_input("struct Pair(\n    u8,\n    String,\n);".parse().unwrap()).unwrap();
        let Data::Struct(Fields::Unnamed(fields)) = tuple.data else {
            panic!()
        };
        assert_eq!(fields.len(), 2);
        // The existing `span` still points at each field's type only.
        assert_eq!(fields[0].span.start().line, 2);
        assert_eq!(fields[1].span.start().line, 3);
        for field in &fields {
            let paren = field.delim_span.expect("tuple field keeps its group span");
            assert_eq!(paren.start().line, 1);
            assert_eq!(paren.end().line, 4);
            assert_eq!(field.tuple_span().start(), paren.start());
            assert_eq!(field.tuple_span().end(), paren.end());
        }

        let named = derive_input("struct S { a: u8 }".parse().unwrap()).unwrap();
        let Data::Struct(Fields::Named(fields)) = named.data else {
            panic!()
        };
        assert!(fields[0].delim_span.is_none());
        assert_eq!(
            fields[0].tuple_span().start(),
            fields[0].full_span().start()
        );

        let en = derive_input("enum E { V(u8, u16), Other }".parse().unwrap()).unwrap();
        let Data::Enum(variants) = en.data else {
            panic!()
        };
        let Fields::Unnamed(vfields) = &variants[0].fields else {
            panic!()
        };
        assert!(vfields.iter().all(|f| f.delim_span.is_some()));
        let Fields::Unit = variants[1].fields else {
            panic!()
        };
    }

    #[test]
    #[cfg(feature = "expr")]
    fn synthetic_derive_input_from_variant_fields() {
        // `Type`'s `ToTokens` impl lives in `emit` (feature `expr`), which the
        // deser derive enables when it re-emits a variant's fields.
        use quote::ToTokens;

        let parsed = derive_input(
            "enum Cmd { Add { #[deser(short)] verbose: bool, count: u32 } }"
                .parse()
                .unwrap(),
        )
        .unwrap();
        let Data::Enum(variants) = parsed.data else {
            panic!()
        };
        let Fields::Named(fields) = &variants[0].fields else {
            panic!()
        };

        // `derive_input` is the `parse_quote!` equivalent: build a token
        // stream and parse it. No separate builder is needed; the only
        // difference is that failures are returned instead of panicking.
        let names: Vec<_> = fields.iter().map(|f| f.ident.as_ref().unwrap()).collect();
        let tys: Vec<_> = fields.iter().map(|f| &f.ty).collect();
        let tokens = quote::quote! { struct AddArgs { #(#names: #tys,)* } };
        let synthetic = derive_input(tokens).unwrap();

        let Data::Struct(Fields::Named(reparsed)) = synthetic.data else {
            panic!()
        };
        assert_eq!(reparsed.len(), 2);
        assert_eq!(reparsed[0].ident.as_ref().unwrap().to_string(), "verbose");
        assert_eq!(reparsed[1].ty.to_token_stream().to_string(), "u32");
    }

    #[test]
    fn invisible_groups_around_field_types_are_transparent() {
        // `$t:ty` = `&usize` inside the body, which is a brace group.
        use quote::ToTokens;

        let ty = crate::test_support::invisible("&usize");
        let parsed = derive_input(quote::quote! { struct S { field: #ty } }).unwrap();
        let Data::Struct(fields) = parsed.data else {
            panic!()
        };
        let field = fields.iter().next().unwrap();
        assert!(matches!(field.ty, Type::Ref { .. }));
        assert_eq!(field.ty.to_token_stream().to_string(), "& usize");
    }

    #[test]
    fn invisible_groups_in_a_struct_variant_are_transparent() {
        let ty = crate::test_support::invisible("&usize");
        let parsed = derive_input(quote::quote! { enum E { V { field: #ty } } }).unwrap();
        let Data::Enum(variants) = parsed.data else {
            panic!()
        };
        let Fields::Named(fields) = &variants[0].fields else {
            panic!()
        };
        let field = fields.iter().next().unwrap();
        assert!(matches!(field.ty, Type::Ref { .. }));
    }

    #[test]
    fn invisible_groups_in_a_tuple_variant_are_transparent() {
        // `$t:ty` = `&usize, String`: the parenthesis body is opened by the
        // variant parser, and the fragment inside it is already flattened.
        let fields = crate::test_support::invisible("&usize, String");
        let parsed = derive_input(quote::quote! { enum E { V(#fields) } }).unwrap();
        let Data::Enum(variants) = parsed.data else {
            panic!()
        };
        let Fields::Unnamed(fields) = &variants[0].fields else {
            panic!()
        };
        assert_eq!(fields.len(), 2);
        assert!(matches!(fields[0].ty, Type::Ref { .. }));
        assert_eq!(fields[1].ty.to_token_stream().to_string(), "String");
    }
}
