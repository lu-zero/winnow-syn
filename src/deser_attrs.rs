//! Feature `deser-attrs`: the complete `#[deser(...)]` surface of deser 0.10.2.
//!
//! Mirrors the names and value forms in `deser-derive/src/attr.rs`: container,
//! variant, named-field and unnamed-field attributes, their directions, and
//! the hints for attributes deser deliberately does not have.  On top of the
//! grammar this module provides the *semantics* the grammar alone cannot:
//! direction resolution, span-preserving adapter rewriting, `Self` rejection,
//! default expression rewriting, `rename_all` styles and `repr` discriminants.

use std::collections::HashSet;

use quote::quote_spanned;

use crate::attrs::{meta_list, Attribute, MetaItem};
use crate::expr::{expr, Expr, Lit};
use crate::generics::{where_predicates, WherePredicate};
use crate::ty::{path_type, ty, PathType, Type};
use crate::*;

fn err_at(tokens: &[TokenTree], expected: &'static str) -> SpanError {
    SpanError::at(&tokens, expected)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Level {
    Container,
    Variant,
    NamedField,
    UnnamedField,
}

/// The direction of a derive.  Directional attributes are resolved for one
/// direction at a time, exactly like deser's `attr::Direction`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Direction {
    Serialize,
    Deserialize,
}

/// The codegen layer has its own direction enum; let it call our accessors
/// without forcing it to rename its public API.
#[cfg(feature = "codegen")]
impl From<crate::codegen::Direction> for Direction {
    fn from(direction: crate::codegen::Direction) -> Self {
        match direction {
            crate::codegen::Direction::Serialize => Direction::Serialize,
            crate::codegen::Direction::Deserialize => Direction::Deserialize,
        }
    }
}

impl Direction {
    pub fn other(self) -> Self {
        match self {
            Direction::Serialize => Direction::Deserialize,
            Direction::Deserialize => Direction::Serialize,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Direction::Serialize => "serialize",
            Direction::Deserialize => "deserialize",
        }
    }
}

/// `name = value` sets both directions; `name(serialize = value,
/// deserialize = value)` sets one of them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Directional<T> {
    pub ser: Option<T>,
    pub de: Option<T>,
}

impl<T> Default for Directional<T> {
    fn default() -> Self {
        Directional {
            ser: None,
            de: None,
        }
    }
}

impl<T> Directional<T> {
    pub fn get(&self, direction: Direction) -> Option<&T> {
        match direction {
            Direction::Serialize => self.ser.as_ref(),
            Direction::Deserialize => self.de.as_ref(),
        }
    }

    pub fn any(&self) -> bool {
        self.ser.is_some() || self.de.is_some()
    }
}

/// The eight `rename_all` styles of deser.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RenameAll {
    LowerCase,
    UpperCase,
    PascalCase,
    CamelCase,
    SnakeCase,
    ScreamingSnakeCase,
    KebabCase,
    ScreamingKebabCase,
}

impl RenameAll {
    pub fn from_str(value: &str) -> Option<Self> {
        Some(match value {
            "lowercase" => RenameAll::LowerCase,
            "UPPERCASE" => RenameAll::UpperCase,
            "PascalCase" => RenameAll::PascalCase,
            "camelCase" => RenameAll::CamelCase,
            "snake_case" => RenameAll::SnakeCase,
            "SCREAMING_SNAKE_CASE" => RenameAll::ScreamingSnakeCase,
            "kebab-case" => RenameAll::KebabCase,
            "SCREAMING-KEBAB-CASE" => RenameAll::ScreamingKebabCase,
            _ => return None,
        })
    }

    pub fn as_str(self) -> &'static str {
        match self {
            RenameAll::LowerCase => "lowercase",
            RenameAll::UpperCase => "UPPERCASE",
            RenameAll::PascalCase => "PascalCase",
            RenameAll::CamelCase => "camelCase",
            RenameAll::SnakeCase => "snake_case",
            RenameAll::ScreamingSnakeCase => "SCREAMING_SNAKE_CASE",
            RenameAll::KebabCase => "kebab-case",
            RenameAll::ScreamingKebabCase => "SCREAMING-KEBAB-CASE",
        }
    }

    /// Apply a style to a field name (written in `snake_case`).
    pub fn apply_to_field(self, name: &str) -> String {
        match self {
            RenameAll::LowerCase | RenameAll::SnakeCase => name.to_string(),
            RenameAll::UpperCase | RenameAll::ScreamingSnakeCase => name.to_uppercase(),
            RenameAll::PascalCase | RenameAll::CamelCase => {
                let mut rv = String::new();
                let mut capitalize = matches!(self, RenameAll::PascalCase);
                for ch in name.chars() {
                    if ch == '_' {
                        capitalize = true;
                    } else if capitalize {
                        rv.extend(ch.to_uppercase());
                        capitalize = false;
                    } else {
                        rv.push(ch);
                    }
                }
                rv
            }
            RenameAll::KebabCase => name.replace('_', "-"),
            RenameAll::ScreamingKebabCase => name.replace('_', "-").to_uppercase(),
        }
    }

    /// Apply a style to a variant name (written in `PascalCase`).
    pub fn apply_to_variant(self, name: &str) -> String {
        match self {
            RenameAll::PascalCase => name.to_string(),
            RenameAll::LowerCase => name.to_lowercase(),
            RenameAll::UpperCase => name.to_uppercase(),
            RenameAll::CamelCase => {
                let mut chars = name.chars();
                let mut rv = String::with_capacity(name.len());
                if let Some(first) = chars.next() {
                    rv.extend(first.to_lowercase());
                }
                rv.push_str(chars.as_str());
                rv
            }
            RenameAll::SnakeCase
            | RenameAll::ScreamingSnakeCase
            | RenameAll::KebabCase
            | RenameAll::ScreamingKebabCase => {
                let sep = if matches!(self, RenameAll::SnakeCase | RenameAll::ScreamingSnakeCase) {
                    '_'
                } else {
                    '-'
                };
                let upper = matches!(
                    self,
                    RenameAll::ScreamingKebabCase | RenameAll::ScreamingSnakeCase
                );
                let mut rv = String::new();
                for (i, ch) in name.char_indices() {
                    if i > 0 && ch.is_uppercase() {
                        rv.push(sep);
                    }
                    if upper {
                        rv.extend(ch.to_uppercase());
                    } else {
                        rv.extend(ch.to_lowercase());
                    }
                }
                rv
            }
        }
    }
}

/// A name used to identify a variant: strings, integers, booleans and
/// constant expressions (paths/macros), like deser's `attr::VariantName`.
#[derive(Debug, Clone)]
pub enum VariantName {
    Str(String),
    /// A path or macro invocation, kept verbatim with its spans.
    Expr(TokenStream),
    U64(u64),
    I64(i64),
    Bool(bool),
}

impl PartialEq for VariantName {
    fn eq(&self, other: &Self) -> bool {
        match (self, other) {
            (VariantName::Str(a), VariantName::Str(b)) => a == b,
            (VariantName::Expr(a), VariantName::Expr(b)) => a.to_string() == b.to_string(),
            (VariantName::U64(a), VariantName::U64(b)) => a == b,
            (VariantName::I64(a), VariantName::I64(b)) => a == b,
            (VariantName::Bool(a), VariantName::Bool(b)) => a == b,
            _ => false,
        }
    }
}

impl Eq for VariantName {}

impl VariantName {
    pub fn as_str(&self) -> Option<&str> {
        match self {
            VariantName::Str(s) => Some(s),
            _ => None,
        }
    }

    pub fn display(&self) -> String {
        match self {
            VariantName::Str(s) => s.clone(),
            VariantName::Expr(ts) => ts.to_string(),
            VariantName::U64(v) => v.to_string(),
            VariantName::I64(v) => v.to_string(),
            VariantName::Bool(v) => v.to_string(),
        }
    }
}

/// `rename`, `tag`, etc. accept a string or an expression that evaluates to
/// `&'static str` (a path or a macro call such as `concat!`).
#[derive(Debug, Clone)]
pub enum Name {
    Lit(String),
    Expr(Expr),
}

impl Name {
    pub fn as_lit(&self) -> Option<&str> {
        match self {
            Name::Lit(s) => Some(s),
            _ => None,
        }
    }

    pub fn display(&self) -> String {
        match self {
            Name::Lit(s) => s.clone(),
            Name::Expr(e) => format!("{e:?}"),
        }
    }
}

#[derive(Debug, Clone)]
pub enum TypeDefault {
    Implicit,
    Explicit(Expr),
    /// An expression outside the original attribute subset: codegen emits the
    /// original tokens verbatim instead of trying to reconstruct them.
    Verbatim(TokenStream),
}

/// One diagnostic with a full message and the token span it points at.
#[derive(Debug, Clone)]
pub struct Diagnostic {
    pub span: Span,
    pub message: String,
}

impl Diagnostic {
    pub fn new(span: Span, message: impl Into<String>) -> Self {
        Self {
            span,
            message: message.into(),
        }
    }
}

/// Errors are collected rather than returned one by one: a derive reports
/// every bad attribute, field and variant in one compiler run.
#[derive(Debug, Clone, Default)]
pub struct Diagnostics {
    pub items: Vec<Diagnostic>,
}

impl Diagnostics {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn push(&mut self, diagnostic: Diagnostic) {
        self.items.push(diagnostic);
    }

    pub fn error(&mut self, span: Span, message: impl Into<String>) {
        self.push(Diagnostic::new(span, message));
    }

    pub fn push_span_error(&mut self, error: SpanError) {
        self.error(error.span, error.expected);
    }

    pub fn extend(&mut self, other: Diagnostics) {
        self.items.extend(other.items);
    }

    pub fn items(&self) -> &[Diagnostic] {
        &self.items
    }

    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    pub fn len(&self) -> usize {
        self.items.len()
    }

    /// Render `compile_error!` invocations at the original spans.
    pub fn to_compile_error(&self) -> TokenStream {
        let mut out = TokenStream::new();
        for diagnostic in &self.items {
            let span = diagnostic.span;
            let message = &diagnostic.message;
            out.extend(quote_spanned! {span=> compile_error!(#message); });
        }
        out
    }

    pub fn into_result(self) -> Result<(), Self> {
        if self.is_empty() {
            Ok(())
        } else {
            Err(self)
        }
    }
}

/// Attributes after grammar parsing, with the values resolved for both
/// directions.  Direction-specific values are kept in extra slots so the
/// existing public fields stay unchanged for consumers of the grammar layer.
#[derive(Debug, Clone, Default)]
pub struct DeserAttrs {
    // names and naming styles
    pub rename: Option<Name>,
    pub rename_all: Option<String>,
    pub rename_all_fields: Option<String>,
    pub aliases: Vec<Name>,
    pub alias_all: Vec<String>,
    pub tag: Option<Name>,
    /// On fields, `tag` is a flag rather than a name.
    pub tag_flag: bool,
    pub tag_alias: Vec<Name>,
    pub content: Option<Name>,
    pub content_alias: Vec<Name>,
    pub repr: bool,
    pub expecting: Option<Name>,
    pub untagged: bool,
    pub other: bool,
    // flags
    pub default: Option<TypeDefault>,
    pub skip_serializing_optionals: bool,
    pub deny_unknown_fields: bool,
    pub transparent: bool,
    pub flatten: bool,
    pub required: bool,
    pub skip: bool,
    pub skip_serializing: bool,
    pub skip_deserializing: bool,
    // adapters and bounds
    pub adapter: Option<Type>,
    pub serialize_as: Option<Type>,
    pub deserialize_as: Option<Type>,
    pub bound: Vec<WherePredicate>,
    pub serialize_bound: Vec<WherePredicate>,
    pub deserialize_bound: Vec<WherePredicate>,
    /// Whether the bound attributes were present (an explicit empty list
    /// overrides inferred bounds, unlike an absent attribute).
    pub bound_present: bool,
    pub serialize_bound_present: bool,
    pub deserialize_bound_present: bool,
    pub crate_path: Option<PathType>,
    /// Original tokens of `crate`, preserving qselfs such as `<T as Trait>::X`.
    pub crate_path_raw: Option<TokenStream>,
    // functions (see serde_hint for the rejected ones)
    pub skip_serializing_if: Option<PathType>,
    /// Original tokens of `skip_serializing_if`, preserving qselfs such as
    /// `<[u8]>::is_empty` which the `PathType` view cannot represent.
    pub skip_serializing_if_raw: Option<TokenStream>,
    /// Variant names can be integers or booleans as well as strings.
    pub variant_rename: Option<VariantName>,
    pub variant_rename_ser: Option<VariantName>,
    pub variant_rename_de: Option<VariantName>,
    pub variant_aliases: Vec<VariantName>,
    /// Direction-specific names (`rename(serialize = ...)`).
    pub rename_ser: Option<Name>,
    pub rename_de: Option<Name>,
    pub rename_all_ser: Option<String>,
    pub rename_all_de: Option<String>,
    pub rename_all_fields_ser: Option<String>,
    pub rename_all_fields_de: Option<String>,
    /// The adapter tokens after `_` has been replaced, per direction.  These
    /// keep the original spans for `quote_spanned!` in code generation.
    pub adapter_tokens: Option<TokenStream>,
    pub serialize_as_tokens: Option<TokenStream>,
    pub deserialize_as_tokens: Option<TokenStream>,
    /// The adapter tokens before rewriting, used to finalise container
    /// adapters once the name of the type is known.
    pub adapter_raw: Option<TokenStream>,
    pub serialize_as_raw: Option<TokenStream>,
    pub deserialize_as_raw: Option<TokenStream>,
    /// `default = "text"` rewritten to `Into::into("text")`.
    pub default_tokens: Option<TokenStream>,
    /// Names that were used, in order — needed by `forward.rs` to reject
    /// attributes that have no effect on the forwarding direction.
    pub seen: Vec<(String, Span)>,
    /// Attributes that deser does not have, with the hint it prints.
    pub rejected: Vec<(String, String)>,
}

impl DeserAttrs {
    /// Parse a `#[deser(...)]` inner token stream at the given level.
    pub fn parse(tokens: TokenStream, level: Level) -> PResult<Self> {
        let all = token_vec(tokens);
        let mut input: Input<'_> = &all;
        let items = meta_list(&mut input)?;
        if !input.is_empty() {
            return Err(ErrMode::Backtrack(err_at(&input, "end of attribute")));
        }
        let mut parser = AttrParser::default();
        for item in items {
            parser.apply(item, level)?;
        }
        Ok(parser.attrs)
    }

    /// Parse every `#[deser(...)]` attribute of an item, collecting errors
    /// instead of stopping at the first one.
    pub fn parse_attrs(attrs: &[Attribute], level: Level) -> (Self, Diagnostics) {
        let mut parser = AttrParser::default();
        let mut diagnostics = Diagnostics::new();
        for attr in attrs {
            if attr.path != "deser" && !attr.path.ends_with("::deser") {
                continue;
            }
            for item in &attr.meta {
                if let Err(err) = parser.apply(item.clone(), level) {
                    diagnostics.push_span_error(err_into(err));
                }
            }
        }
        (parser.attrs, diagnostics)
    }

    /// Finish container adapters now that the name of the type is known.
    /// This applies the cycle checks and rewrites `_` to `Derived` where the
    /// adapter wraps the derived implementation.
    pub fn finalize_container(&mut self, ident: &Ident, diagnostics: &mut Diagnostics) {
        for (raw, slot) in [
            (self.adapter_raw.clone(), &mut self.adapter_tokens),
            (self.serialize_as_raw.clone(), &mut self.serialize_as_tokens),
            (
                self.deserialize_as_raw.clone(),
                &mut self.deserialize_as_tokens,
            ),
        ] {
            if let Some(raw) = raw {
                match rewrite_container_adapter(&raw, ident) {
                    Ok(tokens) => *slot = Some(tokens),
                    Err(err) => diagnostics.push_span_error(err_into(err)),
                }
            }
        }
    }

    /// The name for a direction.  The direction-specific slots are filled for
    /// both plain and directional `rename`; the shared `rename` slot mirrors
    /// the serialize half and must not be used as a fallback, otherwise a
    /// `rename(serialize = ...)` would leak into deserialization.
    pub fn rename_for(&self, direction: Direction) -> Option<&Name> {
        match direction {
            Direction::Serialize => self.rename_ser.as_ref(),
            Direction::Deserialize => self.rename_de.as_ref(),
        }
    }

    /// The variant name for a direction, including integer/boolean names.
    /// Both direction slots are populated for plain renames; the shared slot
    /// only mirrors serialize and must not be a deserialize fallback.
    pub fn variant_name_for(&self, direction: Direction) -> Option<&VariantName> {
        match direction {
            Direction::Serialize => self.variant_rename_ser.as_ref(),
            Direction::Deserialize => self.variant_rename_de.as_ref(),
        }
    }

    /// The field name style for a direction.  The shared `rename_all` slot
    /// mirrors serialize, so it must not be used as a fallback for a style
    /// that was only given for deserialization (and vice versa).
    pub fn rename_all_for(&self, direction: Direction) -> Option<RenameAll> {
        let value = match direction {
            Direction::Serialize => self.rename_all_ser.as_ref(),
            Direction::Deserialize => self.rename_all_de.as_ref(),
        };
        value.and_then(|s| RenameAll::from_str(s))
    }

    /// The style for fields of struct variants for a direction.
    pub fn rename_all_fields_for(&self, direction: Direction) -> Option<RenameAll> {
        let value = match direction {
            Direction::Serialize => self.rename_all_fields_ser.as_ref(),
            Direction::Deserialize => self.rename_all_fields_de.as_ref(),
        };
        value.and_then(|s| RenameAll::from_str(s))
    }

    /// The adapter for a direction: the directional one takes precedence.
    pub fn adapter_for(&self, direction: Direction) -> Option<&Type> {
        match direction {
            Direction::Serialize => self.serialize_as.as_ref().or(self.adapter.as_ref()),
            Direction::Deserialize => self.deserialize_as.as_ref().or(self.adapter.as_ref()),
        }
    }

    /// The rewritten adapter tokens for a direction, with spans intact.
    /// Accepts either this module's `Direction` or the codegen layer's.
    pub fn adapter_tokens_for(&self, direction: impl Into<Direction>) -> Option<&TokenStream> {
        let direction = direction.into();
        match direction {
            Direction::Serialize => self
                .serialize_as_tokens
                .as_ref()
                .or(self.adapter_tokens.as_ref()),
            Direction::Deserialize => self
                .deserialize_as_tokens
                .as_ref()
                .or(self.adapter_tokens.as_ref()),
        }
    }

    /// Original `skip_serializing_if` tokens, including a qself if present.
    pub fn skip_serializing_if_tokens(&self) -> Option<&TokenStream> {
        self.skip_serializing_if_raw.as_ref()
    }

    /// Original `crate` path tokens, including a qself if present.
    pub fn crate_path_tokens(&self) -> Option<&TokenStream> {
        self.crate_path_raw.as_ref()
    }

    /// Custom bounds for a direction; custom bounds replace inferred ones.
    pub fn bounds_for(&self, direction: Direction) -> Option<&[WherePredicate]> {
        let specific = match direction {
            Direction::Serialize => self.serialize_bound_present,
            Direction::Deserialize => self.deserialize_bound_present,
        };
        if specific {
            return match direction {
                Direction::Serialize => Some(self.serialize_bound.as_slice()),
                Direction::Deserialize => Some(self.deserialize_bound.as_slice()),
            };
        }
        if self.bound_present {
            Some(self.bound.as_slice())
        } else {
            None
        }
    }

    /// True when an adapter wraps the derived implementation in a direction.
    pub fn uses_derived(&self, direction: Direction) -> bool {
        self.adapter_tokens_for(direction)
            .is_some_and(|tokens| contains_ident(tokens, "Derived"))
    }

    pub fn any_adapter(&self) -> bool {
        self.adapter.is_some() || self.serialize_as.is_some() || self.deserialize_as.is_some()
    }

    /// True if the item is not produced in this direction.
    pub fn skipped(&self, direction: Direction) -> bool {
        self.skip
            || match direction {
                Direction::Serialize => self.skip_serializing,
                Direction::Deserialize => self.skip_deserializing,
            }
    }

    /// The expression to use as a default, with strings converted with
    /// `Into::into` as deser does.
    pub fn default_value(&self) -> Option<&TokenStream> {
        self.default_tokens.as_ref()
    }

    /// The span of the first attribute with one of the names, if it was used.
    pub fn span_of(&self, names: &[&str]) -> Option<Span> {
        self.seen
            .iter()
            .find(|(name, _)| names.contains(&name.as_str()))
            .map(|(_, span)| *span)
    }

    pub fn used(&self, name: &str) -> bool {
        self.seen.iter().any(|(seen, _)| seen == name)
    }

    /// The name of a container after applying `rename` and `rename_all`
    /// (the latter styles the type name for `expecting` messages only in
    /// deser; `rename` is authoritative).
    pub fn container_name(&self, ident: &Ident, direction: Direction) -> Name {
        self.rename_for(direction)
            .cloned()
            .unwrap_or_else(|| Name::Lit(ident_name(ident)))
    }

    /// The name of a named field after applying `rename` / `rename_all`.
    pub fn field_name(&self, ident: &Ident, direction: Direction) -> Name {
        self.rename_for(direction).cloned().unwrap_or_else(|| {
            let name = ident_name(ident);
            Name::Lit(
                self.rename_all_for(direction)
                    .map(|style| style.apply_to_field(&name))
                    .unwrap_or(name),
            )
        })
    }

    /// The name of a variant after applying `rename` / `rename_all` or a
    /// discriminant from `#[deser(repr)]`.
    pub fn variant_name(
        &self,
        ident: &Ident,
        direction: Direction,
        discriminants: Option<&[(Ident, VariantName)]>,
    ) -> VariantName {
        if let Some(discriminants) = discriminants {
            if let Some((_, name)) = discriminants.iter().find(|(name, _)| name == ident) {
                return name.clone();
            }
        }
        self.rename_for(direction).cloned().map_or_else(
            || {
                let name = ident_name(ident);
                VariantName::Str(
                    self.rename_all_for(direction)
                        .map(|style| style.apply_to_variant(&name))
                        .unwrap_or(name),
                )
            },
            |name| match name {
                Name::Lit(s) => VariantName::Str(s),
                Name::Expr(_) => VariantName::Expr(name_to_tokens(&name)),
            },
        )
    }

    /// Aliases of a field, including the styles from `alias_all`.
    pub fn field_aliases(&self, ident: &Ident, name: &Name) -> Vec<Name> {
        let ident = ident_name(ident);
        let mut rv = self.aliases.clone();
        for style in &self.alias_all {
            let style = match RenameAll::from_str(style) {
                Some(style) => style,
                None => continue,
            };
            let alias = Name::Lit(style.apply_to_field(&ident));
            if alias.as_lit() != name.as_lit() && !rv.iter().any(|a| a.as_lit() == alias.as_lit()) {
                rv.push(alias);
            }
        }
        rv
    }

    /// Aliases of a variant, including the styles from `alias_all`.
    pub fn variant_aliases(&self, ident: &Ident, name: &VariantName) -> Vec<VariantName> {
        let ident = ident_name(ident);
        let mut rv = Vec::new();
        for style in &self.alias_all {
            let style = match RenameAll::from_str(style) {
                Some(style) => style,
                None => continue,
            };
            let alias = VariantName::Str(style.apply_to_variant(&ident));
            if alias != *name && !rv.contains(&alias) {
                rv.push(alias);
            }
        }
        rv
    }
}

/// State shared by strict and tolerant attribute parsing.
#[derive(Default)]
struct AttrParser {
    attrs: DeserAttrs,
    once: HashSet<String>,
}

impl AttrParser {
    fn apply(&mut self, item: MetaItem, level: Level) -> PResult<()> {
        let attrs = &mut self.attrs;
        let name = item.name.to_string();
        let span = item.name.span();
        attrs.seen.push((name.clone(), span));
        if let Some(hint) = serde_hint(&name) {
            attrs.rejected.push((name, hint.to_string()));
            return Ok(());
        }
        let repeatable = matches!(
            name.as_str(),
            "alias" | "alias_all" | "tag_alias" | "content_alias"
        );
        if !repeatable {
            set_once(&mut self.once, &name, span)?;
        }
        match name.as_str() {
            "rename" if level == Level::Variant => {
                let values = parse_directional(&item, parse_variant_name)?;
                attrs.rename = variant_to_name(values.ser.as_ref())?;
                attrs.rename_ser = attrs.rename.clone();
                attrs.rename_de = variant_to_name(values.de.as_ref())?;
                attrs.variant_rename = values.ser.clone();
                attrs.variant_rename_ser = values.ser;
                attrs.variant_rename_de = values.de;
            }
            "rename" => {
                let values = parse_directional(&item, parse_name_item)?;
                attrs.rename = values.ser.clone();
                attrs.rename_ser = values.ser;
                attrs.rename_de = values.de;
            }
            "rename_all" | "rename_all_fields" => {
                let values = parse_directional(&item, parse_style_item)?;
                if name == "rename_all" {
                    attrs.rename_all = values.ser.clone();
                    attrs.rename_all_ser = values.ser;
                    attrs.rename_all_de = values.de;
                } else {
                    attrs.rename_all_fields = values.ser.clone();
                    attrs.rename_all_fields_ser = values.ser;
                    attrs.rename_all_fields_de = values.de;
                }
            }
            "alias" if level == Level::Variant => {
                let value = parse_variant_name(value(&item)?)?;
                if let Some(name) = variant_to_name(Some(&value))? {
                    attrs.aliases.push(name);
                }
                attrs.variant_aliases.push(value);
            }
            "alias" | "tag_alias" | "content_alias" => {
                let value = parse_name_item(value(&item)?)?;
                match name.as_str() {
                    "alias" => attrs.aliases.push(value),
                    "tag_alias" => attrs.tag_alias.push(value),
                    _ => attrs.content_alias.push(value),
                }
            }
            "alias_all" => attrs.alias_all.push(parse_string_item(value(&item)?)?),
            "tag" if matches!(level, Level::NamedField | Level::UnnamedField) => {
                flag(&item, &mut attrs.tag_flag)?
            }
            "tag" => attrs.tag = Some(parse_name_item(value(&item)?)?),
            "content" => attrs.content = Some(parse_name_item(value(&item)?)?),
            "repr" => flag(&item, &mut attrs.repr)?,
            "expecting" => attrs.expecting = Some(parse_name_item(value(&item)?)?),
            "untagged" => flag(&item, &mut attrs.untagged)?,
            "other" => flag(&item, &mut attrs.other)?,
            "default" => {
                let (value, tokens) = parse_default_item(&item)?;
                attrs.default = Some(value);
                attrs.default_tokens = tokens;
            }
            "skip_serializing_optionals" => flag(&item, &mut attrs.skip_serializing_optionals)?,
            "deny_unknown_fields" => flag(&item, &mut attrs.deny_unknown_fields)?,
            "transparent" => flag(&item, &mut attrs.transparent)?,
            "flatten" => flag(&item, &mut attrs.flatten)?,
            "required" => flag(&item, &mut attrs.required)?,
            "skip" => flag(&item, &mut attrs.skip)?,
            "skip_serializing" => flag(&item, &mut attrs.skip_serializing)?,
            "skip_deserializing" => flag(&item, &mut attrs.skip_deserializing)?,
            "as" | "serialize_as" | "deserialize_as" => {
                let raw = value(&item)?.clone();
                reject_self(&raw)?;
                let tokens = rewrite_field_adapter(&raw);
                let ty = parse_type_tokens(&tokens)?;
                match name.as_str() {
                    "as" => {
                        attrs.adapter = Some(ty);
                        attrs.adapter_tokens = Some(tokens);
                        attrs.adapter_raw = Some(raw);
                    }
                    "serialize_as" => {
                        attrs.serialize_as = Some(ty);
                        attrs.serialize_as_tokens = Some(tokens);
                        attrs.serialize_as_raw = Some(raw);
                    }
                    _ => {
                        attrs.deserialize_as = Some(ty);
                        attrs.deserialize_as_tokens = Some(tokens);
                        attrs.deserialize_as_raw = Some(raw);
                    }
                }
            }
            "bound" => {
                attrs.bound = parse_bound_item(&item)?;
                attrs.bound_present = true;
            }
            "serialize_bound" => {
                attrs.serialize_bound = parse_bound_item(&item)?;
                attrs.serialize_bound_present = true;
            }
            "deserialize_bound" => {
                attrs.deserialize_bound = parse_bound_item(&item)?;
                attrs.deserialize_bound_present = true;
            }
            "crate" => {
                attrs.crate_path = Some(parse_path_item(&item)?);
                attrs.crate_path_raw = item.value.clone();
            }
            "skip_serializing_if" => {
                attrs.skip_serializing_if = Some(parse_path_item(&item)?);
                attrs.skip_serializing_if_raw = item.value.clone();
            }
            _ => {
                return Err(ErrMode::Backtrack(SpanError::new(
                    span,
                    "unsupported deser attribute",
                )));
            }
        }
        let _ = level;
        Ok(())
    }
}

fn set_once(seen: &mut HashSet<String>, name: &str, span: Span) -> PResult<()> {
    if !seen.insert(name.to_string()) {
        return Err(ErrMode::Backtrack(SpanError::new(
            span,
            "duplicate attribute",
        )));
    }
    Ok(())
}

fn flag(item: &MetaItem, slot: &mut bool) -> PResult<()> {
    if item.value.is_some() {
        return Err(ErrMode::Backtrack(SpanError::new(
            item.name.span(),
            "unexpected value",
        )));
    }
    *slot = true;
    Ok(())
}

fn value(item: &MetaItem) -> PResult<&TokenStream> {
    item.value
        .as_ref()
        .ok_or_else(|| ErrMode::Backtrack(SpanError::new(item.name.span(), "expected a value")))
}

fn into_error(err: ErrMode<SpanError>) -> SpanError {
    match err {
        ErrMode::Backtrack(e) | ErrMode::Cut(e) => e,
        ErrMode::Incomplete(_) => SpanError::new(Span::call_site(), "more tokens"),
    }
}

fn err_into(err: ErrMode<SpanError>) -> SpanError {
    into_error(err)
}

/// Parse a value shared by both directions or split into
/// `serialize = ...` / `deserialize = ...`.
fn parse_directional<T: Clone, F>(item: &MetaItem, parse_value: F) -> PResult<Directional<T>>
where
    F: Fn(&TokenStream) -> PResult<T> + Copy,
{
    let tokens = value(item)?;
    let all = token_vec(tokens.clone());
    if let [TokenTree::Group(group)] = all.as_slice() {
        if group.delimiter() == Delimiter::Parenthesis {
            let inner = token_vec(group.stream());
            let items = {
                let mut input: Input<'_> = &inner;
                meta_list(&mut input)?
            };
            let mut rv = Directional::default();
            for entry in items {
                let tokens = value(&entry)?;
                match entry.name.to_string().as_str() {
                    "serialize" if rv.ser.is_none() => rv.ser = Some(parse_value(tokens)?),
                    "deserialize" if rv.de.is_none() => rv.de = Some(parse_value(tokens)?),
                    "serialize" | "deserialize" => {
                        return Err(ErrMode::Backtrack(SpanError::new(
                            entry.name.span(),
                            "duplicate directional attribute",
                        )));
                    }
                    _ => {
                        return Err(ErrMode::Backtrack(SpanError::new(
                            entry.name.span(),
                            "expected `serialize` or `deserialize`",
                        )));
                    }
                }
            }
            return Ok(rv);
        }
    }
    let both = parse_value(tokens)?;
    Ok(Directional {
        ser: Some(both.clone()),
        de: Some(both),
    })
}

fn parse_expr_tokens(tokens: &TokenStream) -> PResult<Expr> {
    let all = token_vec(tokens.clone());
    let mut input: Input<'_> = &all;
    let out = expr(&mut input)?;
    if !input.is_empty() {
        return Err(ErrMode::Backtrack(err_at(&input, "end of expression")));
    }
    Ok(out)
}

fn parse_name_item(tokens: &TokenStream) -> PResult<Name> {
    let parsed = parse_expr_tokens(tokens)?;
    match parsed {
        Expr::Lit(Lit::Str(s)) => Ok(Name::Lit(s)),
        Expr::Path(_) | Expr::Macro { .. } => {
            reject_self(tokens)?;
            Ok(Name::Expr(parsed))
        }
        _ => Err(ErrMode::Backtrack(SpanError::new(
            parsed.span(),
            "expected a string, a path or a macro invocation",
        ))),
    }
}

fn parse_style_item(tokens: &TokenStream) -> PResult<String> {
    let parsed = parse_expr_tokens(tokens)?;
    match parsed {
        Expr::Lit(Lit::Str(s)) if RenameAll::from_str(&s).is_some() => Ok(s),
        _ => Err(ErrMode::Backtrack(SpanError::new(
            parsed.span(),
            "unknown rename_all style",
        ))),
    }
}

fn parse_string_item(tokens: &TokenStream) -> PResult<String> {
    match parse_expr_tokens(tokens)? {
        Expr::Lit(Lit::Str(s)) => Ok(s),
        other => Err(ErrMode::Backtrack(SpanError::new(
            other.span(),
            "expected a string",
        ))),
    }
}

fn parse_type_tokens(tokens: &TokenStream) -> PResult<Type> {
    let all = token_vec(tokens.clone());
    let mut input: Input<'_> = &all;
    let out = ty(&mut input)?;
    if !input.is_empty() {
        return Err(ErrMode::Backtrack(err_at(&input, "end of adapter type")));
    }
    Ok(out)
}

fn parse_path_item(item: &MetaItem) -> PResult<PathType> {
    let tokens = value(item)?;
    reject_self(tokens)?;
    let all = token_vec(tokens.clone());
    let mut input: Input<'_> = &all;
    let path = path_type(&mut input)?;
    if !input.is_empty() {
        return Err(ErrMode::Backtrack(err_at(&input, "end of path")));
    }
    Ok(path)
}

fn parse_bound_item(item: &MetaItem) -> PResult<Vec<WherePredicate>> {
    let tokens = value(item)?;
    reject_self(tokens)?;
    let all = token_vec(tokens.clone());
    let Some(TokenTree::Group(group)) = all.first() else {
        return Err(ErrMode::Backtrack(err_at(
            &all.as_slice(),
            "expected a bound list",
        )));
    };
    if group.delimiter() != Delimiter::Parenthesis {
        return Err(ErrMode::Backtrack(err_at(
            &all.as_slice(),
            "expected a bound list",
        )));
    }
    let inner = token_vec(group.stream());
    let mut input: Input<'_> = &inner;
    where_predicates(&mut input)
}

/// `default` with no value is implicit; a string literal is converted with
/// `Into::into` so it can be the default of `String` and friends.
fn parse_default_item(item: &MetaItem) -> PResult<(TypeDefault, Option<TokenStream>)> {
    let Some(tokens) = item.value.as_ref() else {
        return Ok((TypeDefault::Implicit, None));
    };
    reject_self(tokens)?;
    let parsed = parse_expr_tokens(tokens)?;
    if let Expr::Lit(Lit::Str(_)) = parsed {
        let all = token_vec(tokens.clone());
        if let [TokenTree::Literal(lit)] = all.as_slice() {
            let span = lit.span();
            let tokens = quote_spanned! {span=> __deser::__derive::Into::into(#lit) };
            return Ok((TypeDefault::Explicit(parsed), Some(tokens)));
        }
    }
    // Only the original attribute subset can be reconstructed by codegen;
    // richer expressions keep their source tokens for verbatim emission.
    if !matches!(
        parsed,
        Expr::Lit(_) | Expr::Path(_) | Expr::Macro { .. } | Expr::Unary { .. } | Expr::Opaque(_)
    ) {
        return Ok((TypeDefault::Verbatim(tokens.clone()), Some(tokens.clone())));
    }
    Ok((TypeDefault::Explicit(parsed), Some(tokens.clone())))
}

/// The attribute names deser does not support, with the hint it prints.
pub fn serde_hint(name: &str) -> Option<&'static str> {
    Some(match name {
        "validate" => {
            "validation moved into `deser-validate`: use `#[deser(as = Check<V>)]` on fields \
             and `#[deser(deserialize_as = Check<V, _>)]` on types"
        }
        "with" | "serialize_with" | "deserialize_with" => {
            "deser uses adapter types instead of functions; use `as`, `serialize_as` or \
             `deserialize_as` with an adapter"
        }
        "from" => "use `#[deser(deserialize_as = deser::adapters::FromInto<T>)]` instead",
        "try_from" => "use `#[deser(deserialize_as = deser::adapters::TryFromInto<T>)]` instead",
        "into" => "use `#[deser(serialize_as = deser::adapters::FromInto<T>)]` instead",
        "borrow" => {
            "references always borrow, `Cow` borrows with `#[deser(as = deser::adapters::Borrowed)]`"
        }
        "remote" | "getter" => "not supported; implement the traits for a local adapter type",
        "field_identifier" | "variant_identifier" => "not supported",
        _ => return None,
    })
}

/// Identifier without the `r#` prefix of a raw identifier.
pub fn ident_name(ident: &Ident) -> String {
    ident.to_string().trim_start_matches("r#").to_string()
}

fn is_ident_token(tt: &TokenTree, name: &str) -> bool {
    matches!(tt, TokenTree::Ident(i) if i == name)
}

fn is_underscore(tt: &TokenTree) -> bool {
    is_ident_token(tt, "_")
}

/// Recursively check for `Self` in attribute values.  Generated code for an
/// attribute lives in helper impls where `Self` does not name the item.
pub fn contains_self(tokens: &TokenStream) -> bool {
    tokens.clone().into_iter().any(|tt| match tt {
        TokenTree::Ident(i) if i == "Self" => true,
        TokenTree::Group(g) => contains_self(&g.stream()),
        _ => false,
    })
}

pub fn reject_self(tokens: &TokenStream) -> PResult<()> {
    if contains_self(tokens) {
        let span = tokens
            .clone()
            .into_iter()
            .find_map(|tt| match tt {
                TokenTree::Ident(i) if i == "Self" => Some(i.span()),
                TokenTree::Group(g) if contains_self(&g.stream()) => find_self_span(&g.stream()),
                _ => None,
            })
            .unwrap_or_else(Span::call_site);
        return Err(ErrMode::Backtrack(SpanError::new(
            span,
            "`Self` is not supported in deser attributes",
        )));
    }
    Ok(())
}

fn find_self_span(tokens: &TokenStream) -> Option<Span> {
    for tt in tokens.clone() {
        match tt {
            TokenTree::Ident(i) if i == "Self" => return Some(i.span()),
            TokenTree::Group(g) => {
                if let Some(span) = find_self_span(&g.stream()) {
                    return Some(span);
                }
            }
            _ => {}
        }
    }
    None
}

pub fn contains_ident(tokens: &TokenStream, name: &str) -> bool {
    tokens.clone().into_iter().any(|tt| match tt {
        TokenTree::Ident(i) if i == name => true,
        TokenTree::Group(g) => contains_ident(&g.stream(), name),
        _ => false,
    })
}

/// Render a name as tokens for variant names and diagnostics.
pub fn name_to_tokens(name: &Name) -> TokenStream {
    match name {
        Name::Lit(s) => {
            let lit = proc_macro2::Literal::string(s);
            let mut out = TokenStream::new();
            out.extend([TokenTree::Literal(lit)]);
            out
        }
        Name::Expr(Expr::Path(p)) => {
            let mut out = TokenStream::new();
            if p.leading_colon {
                out.extend([
                    TokenTree::Punct(proc_macro2::Punct::new(':', proc_macro2::Spacing::Joint)),
                    TokenTree::Punct(proc_macro2::Punct::new(':', proc_macro2::Spacing::Alone)),
                ]);
            }
            for (i, segment) in p.segments.iter().enumerate() {
                if i > 0 {
                    out.extend([
                        TokenTree::Punct(proc_macro2::Punct::new(':', proc_macro2::Spacing::Joint)),
                        TokenTree::Punct(proc_macro2::Punct::new(':', proc_macro2::Spacing::Alone)),
                    ]);
                }
                out.extend([TokenTree::Ident(segment.ident.clone())]);
            }
            out
        }
        Name::Expr(Expr::Macro { path, bang, args }) => {
            let mut out = name_to_tokens(&Name::Expr(Expr::Path(path.clone())));
            out.extend([
                TokenTree::Punct(proc_macro2::Punct::new('!', proc_macro2::Spacing::Alone)),
                TokenTree::Group(proc_macro2::Group::new(
                    proc_macro2::Delimiter::Parenthesis,
                    args.clone(),
                )),
            ]);
            let _ = bang;
            out
        }
        Name::Expr(_) => TokenStream::new(),
    }
}

/// Replace `_` in a *field* adapter with `__deser::adapters::Same`, keeping
/// the span of the underscore so diagnostics point at the attribute.
pub fn rewrite_field_adapter(value: &TokenStream) -> TokenStream {
    let tokens: Vec<TokenTree> = value.clone().into_iter().collect();
    rewrite_infer(&tokens)
}

fn rewrite_infer(tokens: &[TokenTree]) -> TokenStream {
    let mut out = TokenStream::new();
    for tt in tokens {
        match tt {
            TokenTree::Ident(id) if id == "_" => {
                let span = id.span();
                out.extend(quote_spanned! {span=> __deser::adapters::Same });
            }
            TokenTree::Group(group) => {
                let inner: Vec<TokenTree> = group.stream().into_iter().collect();
                let mut new_group = Group::new(group.delimiter(), rewrite_infer(&inner));
                new_group.set_span(group.span());
                out.extend([TokenTree::Group(new_group)]);
            }
            other => out.extend([other.clone()]),
        }
    }
    out
}

/// The container version: `_` as the adapter or a *direct* type argument is
/// the derived implementation (`Derived`); deeper uses remain `Same`.
/// `Same`, the type itself and `FromInto<Self>` would recurse forever and are
/// rejected.
pub fn rewrite_container_adapter(value: &TokenStream, ident: &Ident) -> PResult<TokenStream> {
    reject_self(value)?;
    let tokens: Vec<TokenTree> = value.clone().into_iter().collect();
    // Parenthesised adapters are transparent to the cycle check and to the
    // `_` rewrite, just as in syn's `Type::Paren`.
    if let [TokenTree::Group(group)] = tokens.as_slice() {
        if matches!(group.delimiter(), Delimiter::Parenthesis | Delimiter::None) {
            let inner = rewrite_container_adapter(&group.stream(), ident)?;
            let mut outer = Group::new(group.delimiter(), inner);
            outer.set_span(group.span());
            let mut out = TokenStream::new();
            out.extend([TokenTree::Group(outer)]);
            return Ok(out);
        }
    }
    let candidates = own_impl_candidates(&tokens);
    for candidate in candidates {
        if is_own_impl(&candidate, ident) {
            let span = candidate
                .first()
                .map(TokenTree::span)
                .unwrap_or_else(Span::call_site);
            return Err(ErrMode::Backtrack(SpanError::new(
                span,
                "adapter refers to the implementation of the type it forwards from",
            )));
        }
    }
    let mut derived_flags = vec![false; tokens.len()];
    for (start, end) in direct_generic_args(&tokens) {
        if end == start + 1 && is_underscore(&tokens[start]) {
            derived_flags[start] = true;
        }
    }
    if tokens.len() == 1 && is_underscore(&tokens[0]) {
        derived_flags[0] = true;
    }
    Ok(rewrite_infer_derived(&tokens, &derived_flags))
}

fn rewrite_infer_derived(tokens: &[TokenTree], derived: &[bool]) -> TokenStream {
    let mut out = TokenStream::new();
    for (idx, tt) in tokens.iter().enumerate() {
        match tt {
            TokenTree::Ident(id) if id == "_" => {
                let span = id.span();
                if derived.get(idx).copied().unwrap_or(false) {
                    out.extend(quote_spanned! {span=> __deser::adapters::Derived });
                } else {
                    out.extend(quote_spanned! {span=> __deser::adapters::Same });
                }
            }
            TokenTree::Group(group) => {
                let inner: Vec<TokenTree> = group.stream().into_iter().collect();
                let mut new_group = Group::new(group.delimiter(), rewrite_infer(&inner));
                new_group.set_span(group.span());
                out.extend([TokenTree::Group(new_group)]);
            }
            other => out.extend([other.clone()]),
        }
    }
    out
}

/// Attribute values are types, not expressions wrapped in groups, so the
/// token stream is already the outer shape we inspect.
fn strip_groups(tokens: &[TokenTree]) -> &[TokenTree] {
    tokens
}

fn path_segments(tokens: &[TokenTree]) -> Vec<String> {
    let mut out = Vec::new();
    let mut i = 0;
    while i < tokens.len() {
        if let TokenTree::Ident(name) = &tokens[i] {
            out.push(name.to_string());
            i += 1;
            if i + 1 < tokens.len()
                && matches!(&tokens[i], TokenTree::Punct(p) if p.as_char() == ':')
                && matches!(&tokens[i + 1], TokenTree::Punct(p) if p.as_char() == ':')
            {
                i += 2;
            } else {
                break;
            }
        } else {
            break;
        }
    }
    out
}

/// The candidate adapters which would refer to the type's own impl: the
/// adapter itself plus each direct type argument.
fn own_impl_candidates(tokens: &[TokenTree]) -> Vec<Vec<TokenTree>> {
    let mut rv = vec![tokens.to_vec()];
    for (start, end) in direct_generic_args(tokens) {
        rv.push(tokens[start..end].to_vec());
    }
    rv
}

fn is_own_impl(tokens: &[TokenTree], ident: &Ident) -> bool {
    let tokens = strip_groups(tokens);
    let segments = path_segments(tokens);
    segments.last().is_some_and(|s| s == "Same")
        || (segments.len() == 1 && segments[0] == ident.to_string())
}

/// Byte ranges (token indices) of each direct type argument of the outermost
/// generic argument list, if the adapter is a path ending in `<...>`.
fn direct_generic_args(tokens: &[TokenTree]) -> Vec<(usize, usize)> {
    let tokens = strip_groups(tokens);
    let mut open = None;
    let mut depth = 0usize;
    let mut segments_end = 0usize;
    for (i, tt) in tokens.iter().enumerate() {
        match tt {
            TokenTree::Punct(p) if p.as_char() == '<' => {
                if depth == 0 && open.is_none() {
                    // The `<` must follow the last path segment directly.
                    if i == segments_end {
                        open = Some(i + 1);
                    }
                    depth += 1;
                } else {
                    depth += 1;
                }
            }
            TokenTree::Punct(p) if p.as_char() == '>' => {
                depth = depth.saturating_sub(1);
                if depth == 0 {
                    let Some(start) = open else { break };
                    let mut rv = Vec::new();
                    let mut part = start;
                    let mut angles = 0usize;
                    for j in start..i {
                        match &tokens[j] {
                            TokenTree::Punct(p) if p.as_char() == '<' => angles += 1,
                            TokenTree::Punct(p) if p.as_char() == '>' => {
                                angles = angles.saturating_sub(1)
                            }
                            TokenTree::Punct(p) if p.as_char() == ',' && angles == 0 => {
                                if part < j {
                                    rv.push((part, j));
                                }
                                part = j + 1;
                            }
                            _ => {}
                        }
                    }
                    if part < i {
                        rv.push((part, i));
                    }
                    return rv;
                }
            }
            TokenTree::Ident(_) if depth == 0 && open.is_none() => {
                segments_end = i + 1;
            }
            TokenTree::Punct(p) if depth == 0 && open.is_none() && p.as_char() == ':' => {
                // `::` between path segments is consumed by path_segments;
                // leave segments_end at the last identifier.
            }
            _ => {}
        }
    }
    Vec::new()
}

/// Compute the names of enum variants from integer discriminants, following
/// Rust's rule that an omitted discriminant is the previous one plus one.
pub fn discriminant_names(
    variants: &[(Ident, Option<TokenStream>)],
) -> PResult<Vec<(Ident, VariantName)>> {
    let mut rv = Vec::new();
    let mut next = 0i128;
    for (ident, discriminant) in variants {
        let value = match discriminant {
            Some(tokens) => discriminant_value(tokens)?,
            None => next,
        };
        let name = match u64::try_from(value) {
            Ok(value) => VariantName::U64(value),
            Err(_) => match i64::try_from(value) {
                Ok(value) => VariantName::I64(value),
                Err(_) => {
                    return Err(ErrMode::Backtrack(SpanError::new(
                        ident.span(),
                        "discriminant is out of range",
                    )));
                }
            },
        };
        rv.push((ident.clone(), name));
        next = value + 1;
    }
    Ok(rv)
}

fn discriminant_value(tokens: &TokenStream) -> PResult<i128> {
    let all: Vec<TokenTree> = tokens.clone().into_iter().collect();
    let (negative, all) = match all.as_slice() {
        [TokenTree::Punct(p), rest @ ..] if p.as_char() == '-' => (true, rest.to_vec()),
        _ => (false, all.clone()),
    };
    let literal = match all.as_slice() {
        [TokenTree::Group(g), rest @ ..]
            if matches!(g.delimiter(), Delimiter::Parenthesis | Delimiter::None)
                && rest.is_empty() =>
        {
            let inner: TokenStream = g.stream();
            return discriminant_value(&inner).map(|v| if negative { -v } else { v });
        }
        [TokenTree::Literal(lit)] => lit.clone(),
        _ => {
            return Err(ErrMode::Backtrack(err_at(
                &all.as_slice(),
                "repr requires integer literals as discriminants",
            )));
        }
    };
    let text = literal.to_string().replace('_', "");
    let (radix, digits) = if let Some(rest) = text.strip_prefix("0x") {
        (16, rest)
    } else if let Some(rest) = text.strip_prefix("0o") {
        (8, rest)
    } else if let Some(rest) = text.strip_prefix("0b") {
        (2, rest)
    } else {
        (10, text.as_str())
    };
    let digits: String = digits.chars().take_while(|c| c.is_digit(radix)).collect();
    if digits.is_empty() {
        return Err(ErrMode::Backtrack(SpanError::new(
            literal.span(),
            "repr requires integer literals as discriminants",
        )));
    }
    let value = i128::from_str_radix(&digits, radix).map_err(|_| {
        ErrMode::Backtrack(SpanError::new(
            literal.span(),
            "discriminant is out of range",
        ))
    })?;
    Ok(if negative { -value } else { value })
}

/// Keep the grammar-level `Name` view for string/expression variant names.
/// Integer and boolean names live only in `VariantName`.
fn variant_to_name(name: Option<&VariantName>) -> PResult<Option<Name>> {
    match name {
        None => Ok(None),
        Some(VariantName::Str(s)) => Ok(Some(Name::Lit(s.clone()))),
        Some(VariantName::Expr(tokens)) => parse_name_item(tokens).map(Some),
        Some(VariantName::U64(_) | VariantName::I64(_) | VariantName::Bool(_)) => Ok(None),
    }
}

/// Parse the `rename = ...` / `alias = ...` of a variant.  Variants can be
/// named by strings, integers, booleans and constant expressions.
pub fn parse_variant_name(tokens: &TokenStream) -> PResult<VariantName> {
    let expr = parse_expr_tokens(tokens)?;
    match expr {
        Expr::Lit(Lit::Str(s)) => Ok(VariantName::Str(s)),
        Expr::Lit(Lit::Bool(b)) => Ok(VariantName::Bool(b)),
        Expr::Lit(Lit::Int(_)) => discriminant_value(tokens).map(VariantName::from_i128),
        Expr::Unary { op: '-', .. } => {
            let value = discriminant_value(tokens)?;
            Ok(VariantName::from_i128(value))
        }
        Expr::Path(_) | Expr::Macro { .. } => {
            reject_self(tokens)?;
            Ok(VariantName::Expr(tokens.clone()))
        }
        other => Err(ErrMode::Backtrack(SpanError::new(
            other.span(),
            "expected a string, an integer or a boolean as name of the variant",
        ))),
    }
}

impl VariantName {
    fn from_i128(value: i128) -> Self {
        match u64::try_from(value) {
            Ok(value) => VariantName::U64(value),
            Err(_) => match i64::try_from(value) {
                Ok(value) => VariantName::I64(value),
                Err(_) => VariantName::I64(i64::MAX),
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn container_surface() {
        let attrs = DeserAttrs::parse(
            r#"rename = "x", rename_all = "camelCase", alias_all = "lowercase",
                alias_all = "UPPERCASE", tag = TAG, tag_alias = "t2",
                content = "data", repr, untagged, default,
                skip_serializing_optionals, deny_unknown_fields, transparent,
                crate = my_deser, bound(T: Clone, U: Send),
                deserialize_bound(V: Eq),
                as = adapters::Wrap<_, T>"#
                .parse()
                .unwrap(),
            Level::Container,
        )
        .unwrap();
        assert_eq!(attrs.rename.unwrap().as_lit(), Some("x"));
        assert_eq!(attrs.rename_all.as_deref(), Some("camelCase"));
        assert!(matches!(attrs.tag, Some(Name::Expr(Expr::Path(_)))));
        assert!(attrs.untagged && attrs.transparent && attrs.deny_unknown_fields && attrs.repr);
        assert_eq!(attrs.alias_all.len(), 2);
        assert!(matches!(attrs.default, Some(TypeDefault::Implicit)));
        assert_eq!(attrs.bound.len(), 2);
        assert_eq!(attrs.deserialize_bound.len(), 1);
        let names: Vec<String> = attrs
            .adapter
            .unwrap()
            .idents()
            .into_iter()
            .map(|i| i.to_string())
            .collect();
        assert_eq!(
            names,
            ["adapters", "Wrap", "__deser", "adapters", "Same", "T"]
        );
    }

    #[test]
    fn field_and_variant_surface() {
        let attrs = DeserAttrs::parse(
            r#"rename = concat!("a", "b"), alias = "old", default = 42, flatten,
                skip_serializing_if = is_empty, required, tag, skip,
                serialize_as = adapters::A, deserialize_bound(T: 'static)"#
                .parse()
                .unwrap(),
            Level::NamedField,
        )
        .unwrap();
        assert!(matches!(attrs.rename, Some(Name::Expr(Expr::Macro { .. }))));
        assert_eq!(attrs.aliases.len(), 1);
        assert!(matches!(
            attrs.default,
            Some(TypeDefault::Explicit(Expr::Lit(_)))
        ));
        assert!(attrs.flatten && attrs.required && attrs.tag_flag && attrs.skip);
        assert!(attrs.serialize_as.is_some());
        assert_eq!(attrs.deserialize_bound.len(), 1);
    }

    #[test]
    fn serde_hints_and_duplicates() {
        let attrs = DeserAttrs::parse("with = foo, into = Bar".parse().unwrap(), Level::NamedField)
            .unwrap();
        assert_eq!(attrs.rejected.len(), 2);
        assert!(DeserAttrs::parse("skip, skip".parse().unwrap(), Level::NamedField).is_err());
        assert!(
            DeserAttrs::parse(r#"rename_all = "nope""#.parse().unwrap(), Level::Container).is_err()
        );
    }

    #[test]
    fn directional_names_styles_bounds() {
        let attrs = DeserAttrs::parse(
            r#"rename(serialize = "ser", deserialize = "de"),
                rename_all(serialize = "camelCase", deserialize = "snake_case"),
                rename_all_fields(serialize = "PascalCase", deserialize = "lowercase"),
                bound(T: Clone), serialize_bound(T: Send)"#
                .parse()
                .unwrap(),
            Level::Container,
        )
        .unwrap();
        assert_eq!(
            attrs.rename_for(Direction::Serialize).unwrap().as_lit(),
            Some("ser")
        );
        assert_eq!(
            attrs.rename_for(Direction::Deserialize).unwrap().as_lit(),
            Some("de")
        );
        assert_eq!(
            attrs.rename_all_for(Direction::Serialize).unwrap(),
            RenameAll::CamelCase
        );
        assert_eq!(
            attrs.rename_all_fields_for(Direction::Deserialize).unwrap(),
            RenameAll::LowerCase
        );
        assert_eq!(attrs.bounds_for(Direction::Serialize).unwrap().len(), 1);
        assert_eq!(attrs.bounds_for(Direction::Deserialize).unwrap().len(), 1);
        assert!(DeserAttrs::parse(
            r#"rename(serialize = "a", serialize = "b")"#.parse().unwrap(),
            Level::Container
        )
        .is_err());
    }

    #[test]
    fn integer_and_boolean_variant_names() {
        let attrs = DeserAttrs::parse(
            "rename = 1, alias = 2, alias = true".parse().unwrap(),
            Level::Variant,
        )
        .unwrap();
        assert_eq!(
            attrs.variant_name_for(Direction::Serialize),
            Some(&VariantName::U64(1))
        );
        assert_eq!(
            attrs.variant_aliases,
            [VariantName::U64(2), VariantName::Bool(true)]
        );
        let attrs = DeserAttrs::parse(
            "rename(serialize = \"a\", deserialize = -3)"
                .parse()
                .unwrap(),
            Level::Variant,
        )
        .unwrap();
        assert_eq!(
            attrs.variant_name_for(Direction::Serialize),
            Some(&VariantName::Str("a".to_string()))
        );
        assert_eq!(
            attrs.variant_name_for(Direction::Deserialize),
            Some(&VariantName::I64(-3))
        );
    }

    #[test]
    fn styles_apply_to_fields_and_variants() {
        let name = RenameAll::CamelCase.apply_to_field("user_id");
        assert_eq!(name, "userId");
        assert_eq!(
            RenameAll::SnakeCase.apply_to_variant("HttpRequest"),
            "http_request"
        );
        assert_eq!(
            RenameAll::ScreamingKebabCase.apply_to_field("user_id"),
            "USER-ID"
        );
    }

    #[test]
    fn adapters_rewrite_infer_with_spans() {
        let field = DeserAttrs::parse(
            "as = adapters::Wrap<_, Vec<_>>".parse().unwrap(),
            Level::NamedField,
        )
        .unwrap();
        let tokens = field.adapter_tokens.as_ref().unwrap().to_string();
        assert_eq!(
            tokens,
            "adapters :: Wrap < __deser :: adapters :: Same , Vec < __deser :: adapters :: Same >>"
        );
        let mut container = DeserAttrs::parse(
            "as = adapters::Wrap<_, T>".parse().unwrap(),
            Level::Container,
        )
        .unwrap();
        let ident = Ident::new("Node", Span::call_site());
        let mut diagnostics = Diagnostics::new();
        container.finalize_container(&ident, &mut diagnostics);
        assert!(diagnostics.is_empty());
        let tokens = container.adapter_tokens.as_ref().unwrap().to_string();
        assert_eq!(
            tokens,
            "adapters :: Wrap < __deser :: adapters :: Derived , T >"
        );
        assert!(container.uses_derived(Direction::Serialize));
        assert!(container.uses_derived(Direction::Deserialize));

        let mut parenthesised = DeserAttrs::parse(
            "as = (adapters::Wrap<_>)".parse().unwrap(),
            Level::Container,
        )
        .unwrap();
        parenthesised.finalize_container(&ident, &mut Diagnostics::new());
        assert!(parenthesised
            .adapter_tokens
            .as_ref()
            .unwrap()
            .to_string()
            .contains("Derived"));
    }

    #[test]
    fn container_adapter_cycles() {
        let ident = Ident::new("Node", Span::call_site());
        for source in [
            "as = Same",
            "as = Node",
            "as = FromInto<Node>",
            "as = (Same)",
        ] {
            let mut attrs = DeserAttrs::parse(source.parse().unwrap(), Level::Container).unwrap();
            let mut diagnostics = Diagnostics::new();
            attrs.finalize_container(&ident, &mut diagnostics);
            assert!(!diagnostics.is_empty(), "{source}");
        }
        // `Self` is rejected even before the cycle check can run.
        assert!(
            DeserAttrs::parse("as = FromInto<Self>".parse().unwrap(), Level::Container).is_err()
        );
    }

    #[test]
    fn reject_self_everywhere() {
        for source in [
            "rename = Self::NAME",
            "as = FromInto<Self>",
            "default = Self::default()",
            "skip_serializing_if = Self::empty",
            "bound(Self: Clone)",
        ] {
            assert!(
                DeserAttrs::parse(source.parse().unwrap(), Level::NamedField).is_err(),
                "{source}"
            );
        }
    }

    #[test]
    fn string_default_becomes_into() {
        let attrs =
            DeserAttrs::parse(r#"default = "hello""#.parse().unwrap(), Level::NamedField).unwrap();
        assert_eq!(
            attrs.default_value().unwrap().to_string(),
            "__deser :: __derive :: Into :: into (\"hello\")"
        );
    }

    #[test]
    fn complex_defaults_keep_verbatim_tokens() {
        let attrs = DeserAttrs::parse(
            r#"default = make_default(1 + 2)"#.parse().unwrap(),
            Level::NamedField,
        )
        .unwrap();
        assert!(matches!(attrs.default, Some(TypeDefault::Verbatim(_))));
        assert_eq!(
            attrs.default_value().unwrap().to_string(),
            "make_default (1 + 2)"
        );
    }

    #[test]
    fn discriminants_and_style_names() {
        let variants = vec![
            (Ident::new("A", Span::call_site()), None),
            (
                Ident::new("B", Span::call_site()),
                Some("10".parse().unwrap()),
            ),
            (Ident::new("C", Span::call_site()), None),
            (
                Ident::new("D", Span::call_site()),
                Some("-3".parse().unwrap()),
            ),
        ];
        let names = discriminant_names(&variants).unwrap();
        assert_eq!(names[0].1, VariantName::U64(0));
        assert_eq!(names[1].1, VariantName::U64(10));
        assert_eq!(names[2].1, VariantName::U64(11));
        assert_eq!(names[3].1, VariantName::I64(-3));
        assert!(discriminant_names(&[(
            Ident::new("X", Span::call_site()),
            Some("1 + 2".parse().unwrap())
        )])
        .is_err());
    }

    #[test]
    fn qualified_function_paths_keep_their_tokens() {
        let attrs = DeserAttrs::parse(
            r#"skip_serializing_if = <[u8]>::is_empty"#.parse().unwrap(),
            Level::NamedField,
        )
        .unwrap();
        assert_eq!(
            attrs.skip_serializing_if_tokens().unwrap().to_string(),
            "< [u8] >:: is_empty"
        );
        let attrs = DeserAttrs::parse(
            r#"crate = <MyLib as Trait>::Deser"#.parse().unwrap(),
            Level::Container,
        )
        .unwrap();
        assert_eq!(
            attrs.crate_path_tokens().unwrap().to_string(),
            "< MyLib as Trait >:: Deser"
        );
    }

    #[test]
    fn qualified_deser_path_is_read() {
        let attrs: Vec<Attribute> = crate::parse_stream(
            r#"#[my::deser(rename = "x")]"#.parse().unwrap(),
            crate::attrs::attributes,
        )
        .unwrap();
        let (parsed, diagnostics) = DeserAttrs::parse_attrs(&attrs, Level::NamedField);
        assert!(diagnostics.is_empty());
        assert_eq!(parsed.rename.unwrap().as_lit(), Some("x"));
    }

    #[test]
    fn tolerant_attribute_diagnostics() {
        let attrs: Vec<Attribute> = crate::parse_stream(
            r#"#[deser(skip, tag, rename_all = "nope", bogus)] #[deser(rename = "x")]"#
                .parse()
                .unwrap(),
            crate::attrs::attributes,
        )
        .unwrap();
        let (parsed, diagnostics) = DeserAttrs::parse_attrs(&attrs, Level::NamedField);
        assert_eq!(diagnostics.len(), 2);
        assert!(parsed.skip && parsed.tag_flag);
        assert!(!diagnostics.to_compile_error().is_empty());
    }
}
