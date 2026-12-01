//! The resolved view of a derive input for one direction.
//!
//! This is the layer code generation consumes: attributes are parsed and
//! validated, names have had `rename` / `rename_all` / `alias_all` / `repr`
//! applied, adapters have had `_` rewritten with the original spans, and
//! fields/variants that are skipped in this direction are marked.

use winnow::error::ErrMode;
use winnow_syn::Span;
use winnow_syn::derive::{DeriveInput, Field, Variant};
use winnow_syn::generics::WherePredicate;
use winnow_syn::{Ident, SharedStr, SpanError, TokenStream};

use crate::derive_levels::{FieldAttrs, ParsedInput, validate_all};
use crate::deser_attrs::{
    DeserAttrs, Diagnostic, Diagnostics, Direction, Name, RenameAll, VariantName,
    discriminant_names, ident_name, name_to_tokens,
};

/// A field with all names and values resolved for one direction.
pub struct ResolvedField<'a> {
    pub field: &'a Field,
    pub attrs: &'a DeserAttrs,
    pub name: Name,
    pub aliases: Vec<Name>,
    pub skipped: bool,
    /// `default = "text"` rewritten to `Into::into("text")`.
    pub default_tokens: Option<TokenStream>,
    /// Adapter type tokens after `_` rewriting.
    pub adapter_tokens: Option<TokenStream>,
    /// The style used for fields of a struct variant, if any.
    pub fields_style: Option<RenameAll>,
}

/// A variant with all names and values resolved for one direction.
pub struct ResolvedVariant<'a> {
    pub variant: &'a Variant,
    pub attrs: &'a DeserAttrs,
    pub name: VariantName,
    pub aliases: Vec<VariantName>,
    pub skipped: bool,
    /// `rename_all` of the variant overrides `rename_all_fields` of the enum.
    pub fields_style: Option<RenameAll>,
    pub fields: Vec<ResolvedField<'a>>,
}

/// The derive input after parsing, validation and name resolution.
pub struct ResolvedInput<'a> {
    pub parsed: ParsedInput<'a>,
    pub direction: Direction,
    pub discriminants: Option<Vec<(Ident, VariantName)>>,
    pub diagnostics: Diagnostics,
}

impl<'a> ResolvedInput<'a> {
    /// Parse, validate and resolve an input for one direction.  Errors are
    /// collected; use [`into_result`](Self::into_result) to require success.
    pub fn of(input: &'a DeriveInput, direction: Direction) -> Self {
        let parsed = ParsedInput::parse(input, direction);
        let mut diagnostics = Diagnostics::new();
        diagnostics.extend(parsed.diagnostics.clone());
        validate_all(&parsed, &mut diagnostics);

        let discriminants = if parsed.container.repr {
            let pairs: Vec<(Ident, Option<TokenStream>)> = input
                .data
                .variants()
                .unwrap_or(&[])
                .iter()
                .map(|variant| (variant.ident.clone(), variant.discriminant.clone()))
                .collect();
            match discriminant_names(&pairs) {
                Ok(names) => Some(names),
                Err(err) => {
                    diagnostics.push_span_error(match err {
                        ErrMode::Backtrack(e) | ErrMode::Cut(e) => e,
                        ErrMode::Incomplete(_) => {
                            Diagnostic::new(Span::call_site(), "more tokens").span_error()
                        }
                    });
                    None
                }
            }
        } else {
            None
        };
        ResolvedInput {
            parsed,
            direction,
            discriminants,
            diagnostics,
        }
    }

    pub fn into_result(self) -> Result<Self, Diagnostics> {
        if self.diagnostics.is_empty() {
            Ok(self)
        } else {
            Err(self.diagnostics)
        }
    }

    /// The name of the container in this direction.
    pub fn container_name(&self) -> Name {
        self.parsed
            .container
            .container_name(&self.parsed.input.ident, self.direction)
    }

    /// The message used for `expecting`, or the container name.
    pub fn expecting(&self) -> Name {
        self.parsed
            .container
            .expecting
            .clone()
            .unwrap_or_else(|| self.container_name())
    }

    /// The custom bounds for this direction.
    pub fn bounds(&self) -> Option<&[WherePredicate]> {
        self.parsed.container.bounds_for(self.direction)
    }

    /// The container adapter tokens for this direction.
    pub fn adapter_tokens(&self) -> Option<&TokenStream> {
        self.parsed.container.adapter_tokens_for(self.direction)
    }

    /// True if the container forwards this direction to an adapter that does
    /// not wrap the derived implementation.
    pub fn forwards(&self) -> bool {
        self.adapter_tokens().is_some() && !self.parsed.container.uses_derived(self.direction)
    }

    /// Fields of a struct or union, including skipped ones.
    pub fn fields(&'a self) -> Vec<ResolvedField<'a>> {
        let container = &self.parsed.container;
        let style = container.rename_all_for(self.direction);
        self.parsed
            .fields
            .iter()
            .map(|field| self.resolve_field(field, style))
            .collect()
    }

    /// Variants of an enum, including skipped ones.
    pub fn variants(&'a self) -> Vec<ResolvedVariant<'a>> {
        let container = &self.parsed.container;
        self.parsed
            .variants
            .iter()
            .map(|variant| {
                let name = match variant.attrs.variant_name_for(self.direction) {
                    Some(name) => name.clone(),
                    None => match variant.attrs.rename_for(self.direction) {
                        Some(Name::Lit(lit)) => VariantName::Str(lit.clone()),
                        Some(name @ Name::Expr(_)) => VariantName::Expr(name_to_tokens(name)),
                        None => container.variant_name(
                            &variant.variant.ident,
                            self.direction,
                            self.discriminants.as_deref(),
                        ),
                    },
                };
                let mut aliases = variant.attrs.variant_aliases.clone();
                for alias in &variant.attrs.aliases {
                    let alias = match alias {
                        Name::Lit(lit) => VariantName::Str(lit.clone()),
                        name @ Name::Expr(_) => VariantName::Expr(name_to_tokens(name)),
                    };
                    if !aliases.contains(&alias) {
                        aliases.push(alias);
                    }
                }
                for alias in container.variant_aliases(&variant.variant.ident, &name) {
                    if !aliases.contains(&alias) {
                        aliases.push(alias);
                    }
                }
                let fields_style = variant
                    .attrs
                    .rename_all_for(self.direction)
                    .or_else(|| container.rename_all_fields_for(self.direction));
                let fields = variant
                    .fields
                    .iter()
                    .map(|field| self.resolve_field(field, fields_style))
                    .collect();
                ResolvedVariant {
                    variant: variant.variant,
                    attrs: &variant.attrs,
                    name,
                    aliases,
                    skipped: variant.attrs.skipped(self.direction),
                    fields_style,
                    fields,
                }
            })
            .collect()
    }

    fn resolve_field(
        &'a self,
        field: &'a FieldAttrs<'a>,
        style: Option<RenameAll>,
    ) -> ResolvedField<'a> {
        let name = match style {
            Some(style) => field
                .attrs
                .rename_for(self.direction)
                .cloned()
                .unwrap_or_else(|| {
                    let ident = ident_name(field.field.ident.as_ref().unwrap());
                    Name::Lit(SharedStr::Owned(style.apply_to_field(&ident)))
                }),
            None => field
                .attrs
                .field_name(field.field.ident.as_ref().unwrap(), self.direction),
        };
        let mut aliases = field.attrs.aliases.clone();
        if let Some(ident) = &field.field.ident {
            for alias in self.parsed.container.field_aliases(ident, &name) {
                if !aliases.iter().any(|a| a.as_lit() == alias.as_lit()) {
                    aliases.push(alias);
                }
            }
        }
        ResolvedField {
            field: field.field,
            attrs: &field.attrs,
            name,
            aliases,
            skipped: field.attrs.skipped(self.direction),
            default_tokens: field.attrs.default_value().cloned(),
            adapter_tokens: field.attrs.adapter_tokens_for(self.direction).cloned(),
            fields_style: style,
        }
    }
}

/// A small extension so the error conversion above reads well.
trait AsSpanError {
    fn span_error(self) -> SpanError;
}

impl AsSpanError for Diagnostic {
    fn span_error(self) -> SpanError {
        SpanError::new(self.span, "invalid discriminant")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use winnow_syn::derive::derive_input;

    fn resolve(text: &str, direction: Direction) -> ResolvedInput<'static> {
        // `derive_input` owns its tokens, so leak the parsed AST for tests;
        // the resolved view borrows it for the test's lifetime.
        let input: &'static DeriveInput =
            Box::leak(Box::new(derive_input(text.parse().unwrap()).unwrap()));
        ResolvedInput::of(input, direction)
    }

    #[test]
    fn field_names_and_direction_filtering() {
        let text = r#"#[deser(rename_all = "camelCase")]
            struct S {
                user_id: u8,
                #[deser(rename(serialize = "out", deserialize = "in"))] other: u8,
                #[deser(skip_serializing)] hidden: u8,
            }"#;
        let ser = resolve(text, Direction::Serialize);
        let names: Vec<String> = ser
            .fields()
            .iter()
            .map(|field| field.name.display())
            .collect();
        assert_eq!(names, ["userId", "out", "hidden"]);
        let active: Vec<_> = ser.fields().into_iter().filter(|f| !f.skipped).collect();
        assert_eq!(active.len(), 2);
        let de = resolve(text, Direction::Deserialize);
        let names: Vec<String> = de
            .fields()
            .iter()
            .map(|field| field.name.display())
            .collect();
        assert_eq!(names, ["userId", "in", "hidden"]);
        assert_eq!(de.fields().into_iter().filter(|f| f.skipped).count(), 0);
        assert_eq!(ser.fields().into_iter().filter(|f| f.skipped).count(), 1);
    }

    #[test]
    fn variant_names_and_repr_discriminants() {
        let text = r#"#[deser(rename_all = "snake_case")]
            enum E { FirstValue, #[deser(rename = "custom")] Second = 10, Third }"#;
        let resolved = resolve(text, Direction::Serialize);
        let names: Vec<String> = resolved
            .variants()
            .iter()
            .map(|variant| variant.name.display())
            .collect();
        assert_eq!(names, ["first_value", "custom", "third"]);

        let text = "enum E { #[deser(rename = 1)] A, #[deser(rename(deserialize = 2))] B }";
        let resolved = resolve(text, Direction::Serialize);
        let names: Vec<String> = resolved
            .variants()
            .iter()
            .map(|variant| variant.name.display())
            .collect();
        assert_eq!(names, ["1", "B"]);
        let resolved = resolve(text, Direction::Deserialize);
        let names: Vec<String> = resolved
            .variants()
            .iter()
            .map(|variant| variant.name.display())
            .collect();
        assert_eq!(names, ["1", "2"]);

        let text = "#[deser(repr)] enum E { A = 4, B, C = -2 }";
        let resolved = resolve(text, Direction::Serialize);
        let names: Vec<String> = resolved
            .variants()
            .iter()
            .map(|variant| variant.name.display())
            .collect();
        assert_eq!(names, ["4", "5", "-2"]);
    }

    #[test]
    fn aliases_style_and_defaults() {
        let text = r#"#[deser(alias_all = "UPPERCASE")]
            struct S { #[deser(rename = "name", alias = "old")] field: u8,
                       #[deser(default = "text")] other: String }"#;
        let resolved = resolve(text, Direction::Deserialize).into_result().unwrap();
        let fields = resolved.fields();
        let aliases: Vec<String> = fields[0]
            .aliases
            .iter()
            .map(|name| name.as_lit().unwrap().to_string())
            .collect();
        assert_eq!(aliases, ["old", "FIELD"]);
        assert_eq!(
            fields[1].default_tokens.as_ref().unwrap().to_string(),
            "__deser :: __derive :: Into :: into (\"text\")"
        );
    }

    #[test]
    fn adapters_and_validation_reach_the_resolved_view() {
        let text = r#"#[deser(as = adapters::Wrap<_>)] struct S { a: u8 }"#;
        let resolved = resolve(text, Direction::Serialize).into_result().unwrap();
        assert!(!resolved.forwards());
        assert!(
            resolved
                .adapter_tokens()
                .unwrap()
                .to_string()
                .contains("Derived")
        );

        let text = r#"#[deser(tag = "kind")] struct S { a: u8 }"#;
        assert!(!resolve(text, Direction::Serialize).into_result().is_ok());
    }
}
