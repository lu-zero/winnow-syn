//! Feature `derive`: the `DeriveInput` shape deser-derive actually consumes.
//!
//! The parser follows the grammar syn accepts for derive input (visibility,
//! generics, where clauses, fields, variants and discriminants).  Rust tokens
//! outside the subset stay opaque via `Type`, but the *item* shape is parsed
//! structurally: every token is accounted for and unexpected tokens are
//! reported with a span instead of being silently dropped.
//!
//! [`derive_input`] is the strict entry point.  [`derive_input_diagnostic`]
//! keeps parsing after a bad field or variant and returns every error it found
//! with its span, which is what a derive needs when several attributes are
//! wrong at once.

use crate::attrs::{attributes, Attribute};
use crate::generics::{generics, Generics};
use crate::ty::{ty, Type};
use crate::*;

#[cfg(feature = "deser-attrs")]
#[path = "derive_levels.rs"]
pub mod derive_levels;
#[cfg(feature = "deser-attrs")]
#[path = "deser_rules.rs"]
pub mod deser_rules;

#[derive(Debug, Clone)]
pub struct DeriveInput {
    pub span: Span,
    pub attrs: Vec<Attribute>,
    pub vis: TokenStream,
    pub ident: Ident,
    pub generics: Generics,
    pub data: Data,
}

#[derive(Debug, Clone)]
pub enum Data {
    Struct(Fields),
    Enum(Vec<Variant>),
    Union(Fields),
}

#[derive(Debug, Clone)]
pub enum Fields {
    Named(Vec<Field>),
    Unnamed(Vec<Field>),
    Unit,
}

#[derive(Debug, Clone)]
pub struct Field {
    pub span: Span,
    pub attrs: Vec<Attribute>,
    pub vis: TokenStream,
    pub ident: Option<Ident>,
    pub ty: Type,
}

#[derive(Debug, Clone)]
pub struct Variant {
    pub span: Span,
    pub attrs: Vec<Attribute>,
    pub ident: Ident,
    pub fields: Fields,
    pub discriminant: Option<TokenStream>,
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
    Enum,
    Union,
}

impl Data {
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

    pub fn is_enum(&self) -> bool {
        matches!(self, Data::Enum(_))
    }

    pub fn fields(&self) -> Option<&Fields> {
        match self {
            Data::Struct(f) | Data::Union(f) => Some(f),
            Data::Enum(_) => None,
        }
    }

    pub fn variants(&self) -> Option<&[Variant]> {
        match self {
            Data::Enum(v) => Some(v),
            _ => None,
        }
    }
}

impl Fields {
    pub fn len(&self) -> usize {
        match self {
            Fields::Named(f) | Fields::Unnamed(f) => f.len(),
            Fields::Unit => 0,
        }
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    pub fn iter(&self) -> impl Iterator<Item = &Field> {
        match self {
            Fields::Named(f) | Fields::Unnamed(f) => f.iter(),
            Fields::Unit => [].iter(),
        }
    }

    pub fn is_named(&self) -> bool {
        matches!(self, Fields::Named(_))
    }
}

/// A parsed visibility qualifier.  `vis` on the AST keeps the original
/// tokens; this type makes the qualifier inspectable for derives that care
/// about `pub` versus inherited visibility.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum VisibilityKind {
    #[default]
    Inherited,
    Public,
    Restricted,
}

#[derive(Debug, Clone)]
pub struct Visibility {
    pub kind: VisibilityKind,
    pub span: Span,
    pub tokens: TokenStream,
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
    SpanError::at(&tokens, expected)
}

/// Parse `pub`, `pub(crate)`, `pub(super)`, `pub(self)` or `pub(in path)`.
/// An inherited (empty) visibility is a successful parse of zero tokens.
pub fn visibility(input: &mut Input<'_>) -> PResult<Visibility> {
    if !input.first().is_some_and(|tt| is_kw(tt, "pub")) {
        return Ok(Visibility {
            kind: VisibilityKind::Inherited,
            span: Span::call_site(),
            tokens: TokenStream::new(),
        });
    }
    let span = input[0].span();
    let mut end = 1;
    let mut kind = VisibilityKind::Public;
    if let Some(TokenTree::Group(g)) = input.get(1) {
        if g.delimiter() == Delimiter::Parenthesis {
            let inner: Vec<TokenTree> = g.stream().into_iter().collect();
            let mut sub: Input<'_> = &inner;
            if sub.first().is_some_and(|tt| is_kw(tt, "in")) {
                sub = &sub[1..];
                let path = crate::ty::path_type(&mut sub)?;
                if path.segments.is_empty() || !sub.is_empty() {
                    return Err(ErrMode::Backtrack(err_at(&*sub, "end of visibility path")));
                }
            } else if sub.len() == 1
                && [sub[0].to_string()]
                    .iter()
                    .any(|s| s == "crate" || s == "super" || s == "self")
            {
                // `pub(crate)` etc. are a single identifier in proc_macro2.
            } else {
                return Err(ErrMode::Backtrack(err_at(&*sub, "visibility restriction")));
            }
            end = 2;
            kind = VisibilityKind::Restricted;
        }
    }
    let vis = Visibility {
        kind,
        span,
        tokens: tokens_to_stream(&input[..end]),
    };
    *input = &input[end..];
    Ok(vis)
}

/// Turn a parse error into a span-bearing diagnostic we can accumulate.
fn into_error(err: ErrMode<SpanError>) -> SpanError {
    match err {
        ErrMode::Backtrack(e) | ErrMode::Cut(e) => e,
        ErrMode::Incomplete(_) => SpanError::new(Span::call_site(), "more tokens"),
    }
}

/// Recoverable parse step.  In strict mode the first error is returned; in
/// diagnostic mode it is collected and the caller skips the bad fragment.
fn recover<T>(
    result: PResult<T>,
    errors: &mut Vec<SpanError>,
    tolerant: bool,
) -> PResult<Option<T>> {
    match result {
        Ok(value) => Ok(Some(value)),
        Err(err) => {
            let error = into_error(err);
            errors.push(error);
            if tolerant {
                Ok(None)
            } else {
                Err(ErrMode::Backtrack(errors.last().unwrap().clone()))
            }
        }
    }
}

/// Parse the leading attributes one at a time, so that one malformed
/// attribute does not hide the rest of the item.
fn attributes_recover(
    input: &mut Input<'_>,
    errors: &mut Vec<SpanError>,
    tolerant: bool,
) -> PResult<Vec<Attribute>> {
    let mut attrs = Vec::new();
    loop {
        if !input.first().is_some_and(|tt| is_punct(tt, '#')) {
            break;
        }
        let mut end = 1;
        if input.get(1).is_some_and(|tt| is_punct(tt, '!')) {
            end += 1;
        }
        if !matches!(input.get(end), Some(TokenTree::Group(g)) if g.delimiter() == Delimiter::Bracket)
        {
            let error = err_at(&input[end..], "attribute body");
            errors.push(error);
            if !tolerant {
                return Err(ErrMode::Backtrack(errors.last().unwrap().clone()));
            }
            *input = &input[end..];
            continue;
        }
        end += 1;
        let (part, rest) = input.split_at(end);
        let mut part_input: Input<'_> = part;
        let result = attributes(&mut part_input);
        match recover(result, errors, tolerant)? {
            Some(parsed) => attrs.extend(parsed),
            None => {
                let span = part
                    .first()
                    .map(TokenTree::span)
                    .unwrap_or_else(Span::call_site);
                errors.push(SpanError::new(span, "skipping malformed attribute"));
            }
        }
        *input = rest;
    }
    Ok(attrs)
}

/// Find where the item body starts: a brace group, a tuple-struct parenthesis
/// group, or `;`.  A `where` clause may contain parenthesis groups of its own
/// (`Fn()`), so when the clause is present the *last* top-level parenthesis
/// group is the tuple struct body.
fn find_body_start(input: &[TokenTree]) -> usize {
    let mut i = 0;
    if input.first().is_some_and(|tt| is_punct(tt, '<')) {
        let mut depth = 0usize;
        while i < input.len() {
            if is_punct(&input[i], '<') {
                depth += 1;
            } else if is_punct(&input[i], '>') {
                if depth == 1 {
                    i += 1;
                    break;
                }
                depth = depth.saturating_sub(1);
            }
            i += 1;
        }
    }
    let in_where = input.get(i).is_some_and(|tt| is_kw(tt, "where"));
    let mut paren = None;
    let mut j = i;
    while j < input.len() {
        match &input[j] {
            TokenTree::Group(g) if g.delimiter() == Delimiter::Brace => return j,
            TokenTree::Group(g) if g.delimiter() == Delimiter::Parenthesis => {
                if in_where {
                    paren = Some(j);
                } else {
                    return j;
                }
            }
            TokenTree::Punct(p) if p.as_char() == ';' => return j,
            _ => {}
        }
        j += 1;
    }
    paren.unwrap_or(input.len())
}

/// Find a top-level `:` (used by named fields).  Colons inside generic
/// arguments or groups do not separate a field name from its type.
fn find_colon(tokens: &[TokenTree]) -> Option<usize> {
    let mut angles = 0usize;
    for (i, tt) in tokens.iter().enumerate() {
        if let TokenTree::Punct(p) = tt {
            match p.as_char() {
                '<' => angles += 1,
                '>' if angles > 0 => angles -= 1,
                ':' if angles == 0 => return Some(i),
                _ => {}
            }
        }
    }
    None
}

fn field_from_part(
    part: &[TokenTree],
    named: bool,
    errors: &mut Vec<SpanError>,
    tolerant: bool,
) -> PResult<Option<Field>> {
    let mut input = part;
    let attrs = attributes_recover(&mut input, errors, tolerant)?;
    let vis = visibility(&mut input)?;
    // Only named fields have a `name: Type` separator.  Looking for a colon
    // in unnamed fields would mistake `std::collections::HashMap` for one.
    let (name, after): (Option<Ident>, &[TokenTree]) = if named {
        let colon = find_colon(input).ok_or_else(|| ErrMode::Backtrack(err_at(&input, "`:")))?;
        let (before, after) = input.split_at(colon);
        let name_pos = before
            .iter()
            .rposition(|tt| matches!(tt, TokenTree::Ident(_)))
            .ok_or_else(|| ErrMode::Backtrack(err_at(&before, "field name")))?;
        let name = match &before[name_pos] {
            TokenTree::Ident(i) => i.clone(),
            _ => unreachable!(),
        };
        if name_pos > 0 {
            errors.push(err_at(&before, "unexpected tokens before field name"));
            if !tolerant {
                return Err(ErrMode::Backtrack(errors.last().unwrap().clone()));
            }
        }
        (Some(name), &after[1..])
    } else {
        (None, input)
    };
    let mut after = after;
    if after.is_empty() {
        errors.push(err_at(after, "field type"));
        if !tolerant {
            return Err(ErrMode::Backtrack(errors.last().unwrap().clone()));
        }
        return Ok(None);
    }
    let ty = ty(&mut after)?;
    if !after.is_empty() {
        errors.push(err_at(&after, "end of field type"));
        if !tolerant {
            return Err(ErrMode::Backtrack(errors.last().unwrap().clone()));
        }
    }
    let span = name.as_ref().map(Ident::span).unwrap_or_else(|| ty.span());
    Ok(Some(Field {
        span,
        attrs,
        vis: vis.tokens,
        ident: name,
        ty,
    }))
}

fn parse_fields(
    tokens: &[TokenTree],
    named: bool,
    errors: &mut Vec<SpanError>,
    tolerant: bool,
) -> PResult<Fields> {
    let parts = split_commas(tokens);
    if parts.len() == 1 && parts[0].is_empty() {
        return Ok(if named {
            Fields::Named(vec![])
        } else {
            Fields::Unnamed(vec![])
        });
    }
    let mut fields = Vec::new();
    for part in parts {
        if part.is_empty() {
            continue;
        }
        if let Some(field) = field_from_part(&part, named, errors, tolerant)? {
            fields.push(field);
        }
    }
    Ok(if named {
        Fields::Named(fields)
    } else {
        Fields::Unnamed(fields)
    })
}

fn variant_from_part(
    part: &[TokenTree],
    errors: &mut Vec<SpanError>,
    tolerant: bool,
) -> PResult<Option<Variant>> {
    let mut input = part;
    let attrs = attributes_recover(&mut input, errors, tolerant)?;
    let ident = ident(&mut input)?;
    let fields = match input.first() {
        Some(TokenTree::Group(g)) if g.delimiter() == Delimiter::Parenthesis => {
            let inner: Vec<TokenTree> = g.stream().into_iter().collect();
            input = &input[1..];
            parse_fields(&inner, false, errors, tolerant)?
        }
        Some(TokenTree::Group(g)) if g.delimiter() == Delimiter::Brace => {
            let inner: Vec<TokenTree> = g.stream().into_iter().collect();
            input = &input[1..];
            parse_fields(&inner, true, errors, tolerant)?
        }
        _ => Fields::Unit,
    };
    let discriminant = if input.first().is_some_and(|tt| is_punct(tt, '=')) {
        input = &input[1..];
        if input.is_empty() {
            return Err(ErrMode::Backtrack(err_at(&input, "discriminant")));
        }
        Some(tokens_to_stream(input))
    } else {
        None
    };
    let span = ident.span();
    Ok(Some(Variant {
        span,
        attrs,
        ident,
        fields,
        discriminant,
    }))
}

fn parse_variants(
    tokens: &[TokenTree],
    errors: &mut Vec<SpanError>,
    tolerant: bool,
) -> PResult<Vec<Variant>> {
    let mut out = Vec::new();
    for part in split_commas(tokens) {
        if part.is_empty() {
            continue;
        }
        if let Some(variant) = variant_from_part(&part, errors, tolerant)? {
            out.push(variant);
        }
    }
    Ok(out)
}

fn derive_input_impl(
    input: TokenStream,
    errors: &mut Vec<SpanError>,
    tolerant: bool,
) -> PResult<DeriveInput> {
    let all: Vec<TokenTree> = input.into_iter().collect();
    let mut input: Input<'_> = &all;
    let attrs = attributes_recover(&mut input, errors, tolerant)?;

    let vis = visibility(&mut input)?;
    let kind_pos = input
        .iter()
        .position(|tt| is_kw(tt, "struct") || is_kw(tt, "enum") || is_kw(tt, "union"))
        .ok_or_else(|| ErrMode::Backtrack(err_at(&input, "struct/enum/union")))?;
    if kind_pos != 0 {
        errors.push(err_at(&input[..kind_pos], "unexpected tokens before item"));
        if !tolerant {
            return Err(ErrMode::Backtrack(errors.last().unwrap().clone()));
        }
    }
    input = &input[kind_pos..];
    let kind = match &input[0] {
        TokenTree::Ident(i) if i == "struct" => "struct",
        TokenTree::Ident(i) if i == "enum" => "enum",
        TokenTree::Ident(i) if i == "union" => "union",
        _ => unreachable!(),
    };
    input = &input[1..];
    let name = ident(&mut input)?;

    // Generics and the where clause end where the body starts.
    let body_pos = find_body_start(input);
    let mut head = &input[..body_pos];
    let mut generics = generics(&mut head)?;
    if !head.is_empty() {
        errors.push(err_at(&head, "end of generics"));
        if !tolerant {
            return Err(ErrMode::Backtrack(errors.last().unwrap().clone()));
        }
    }
    input = &input[body_pos..];

    let data = if input.first().is_some_and(|tt| is_punct(tt, ';')) {
        Data::Struct(Fields::Unit)
    } else {
        let group = match input.first() {
            Some(TokenTree::Group(g)) => g.clone(),
            _ => return Err(ErrMode::Backtrack(err_at(&input, "body"))),
        };
        let inner: Vec<TokenTree> = group.stream().into_iter().collect();
        input = &input[1..];
        match group.delimiter() {
            Delimiter::Brace if kind == "enum" => {
                Data::Enum(parse_variants(&inner, errors, tolerant)?)
            }
            Delimiter::Brace if kind == "union" => {
                Data::Union(parse_fields(&inner, true, errors, tolerant)?)
            }
            Delimiter::Brace => Data::Struct(parse_fields(&inner, true, errors, tolerant)?),
            Delimiter::Parenthesis => Data::Struct(parse_fields(&inner, false, errors, tolerant)?),
            _ => return Err(ErrMode::Backtrack(err_at(&input, "struct/enum body"))),
        }
    };
    // A tuple struct may place its `where` clause after the field list.
    if input.first().is_some_and(|tt| is_kw(tt, "where")) {
        let trailing = crate::generics::generics(&mut input)?;
        if let Some(clause) = trailing.where_clause {
            generics.where_clause = Some(clause);
        }
    }
    if input.first().is_some_and(|tt| is_punct(tt, ';')) {
        input = &input[1..];
    }
    if !input.is_empty() {
        errors.push(err_at(&input, "end of item"));
        if !tolerant {
            return Err(ErrMode::Backtrack(errors.last().unwrap().clone()));
        }
    }
    let span = name.span();
    Ok(DeriveInput {
        span,
        attrs,
        vis: vis.tokens,
        ident: name,
        generics,
        data,
    })
}

/// Parse a `struct` / `enum` / `union` item into the derive input subset.
pub fn derive_input(input: TokenStream) -> PResult<DeriveInput> {
    let mut errors = Vec::new();
    match derive_input_impl(input, &mut errors, false) {
        Ok(item) if errors.is_empty() => Ok(item),
        Ok(_) => Err(ErrMode::Backtrack(errors.remove(0))),
        Err(err) => Err(err),
    }
}

/// Tolerant variant: returns the item (with bad fields/variants skipped) and
/// every diagnostic found, so a derive can report all problems at once.
pub fn derive_input_diagnostic(input: TokenStream) -> (Option<DeriveInput>, Vec<SpanError>) {
    let mut errors = Vec::new();
    let item = derive_input_impl(input, &mut errors, true).ok();
    (item, errors)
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
        for (text, kind) in [
            ("pub struct A;", VisibilityKind::Public),
            ("pub(crate) struct B;", VisibilityKind::Restricted),
            ("pub(in crate::inner) struct C;", VisibilityKind::Restricted),
            ("pub(super) struct D;", VisibilityKind::Restricted),
            ("struct E;", VisibilityKind::Inherited),
        ] {
            let all = token_vec(text.parse().unwrap());
            let mut input: Input<'_> = &all;
            let vis = visibility(&mut input).unwrap();
            assert_eq!(vis.kind, kind, "{text}");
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
    fn union_and_tuple_where_clause() {
        let union = derive_input("union Bits { a: u64, b: f64 }".parse().unwrap()).unwrap();
        assert!(matches!(union.data, Data::Union(Fields::Named(ref f)) if f.len() == 2));
        let tuple =
            derive_input("struct Wrap<T>(T) where T: Fn() -> u8;".parse().unwrap()).unwrap();
        assert!(matches!(tuple.data, Data::Struct(Fields::Unnamed(ref f)) if f.len() == 1));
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
}
