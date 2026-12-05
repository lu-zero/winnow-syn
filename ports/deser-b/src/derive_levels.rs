//! Derive semantics: where an attribute may appear, which item kinds support
//! it, conflicting attributes, and the `forward.rs` rule.
//!
//! The grammar layer accepts every `#[deser(...)]` form at every level so it
//! can stay tolerant and report spans.  This module supplies the rules that
//! deser enforces after parsing: an attribute that has no effect on an item
//! (or on the current direction) is an error, never silently ignored.

use winnow_syn::Span;
use winnow_syn::derive::{Data, DeriveInput, Field, ItemKind, Variant};

use crate::deser_attrs::{DeserAttrs, Diagnostic, Diagnostics, Direction, Level, serde_hint};

/// Attributes of one variant with the attributes of its fields.
pub struct VariantAttrs<'a> {
    pub variant: &'a Variant,
    pub attrs: DeserAttrs,
    pub fields: Vec<FieldAttrs<'a>>,
}

/// Attributes of one field.
pub struct FieldAttrs<'a> {
    pub field: &'a Field,
    pub attrs: DeserAttrs,
}

/// Every `#[deser(...)]` attribute of a derive input, parsed with diagnostics.
pub struct ParsedInput<'a> {
    pub input: &'a DeriveInput,
    pub direction: Direction,
    pub container: DeserAttrs,
    pub variants: Vec<VariantAttrs<'a>>,
    /// Fields of a struct or union (empty for enums).
    pub fields: Vec<FieldAttrs<'a>>,
    pub diagnostics: Diagnostics,
}

impl<'a> ParsedInput<'a> {
    /// Parse all attributes, including the per-level grammar checks.
    pub fn parse(input: &'a DeriveInput, direction: Direction) -> Self {
        let (mut container, mut diagnostics) =
            DeserAttrs::parse_attrs(&input.attrs, Level::Container);
        container.finalize_container(&input.ident, &mut diagnostics);
        check_level(&container, Level::Container, &mut diagnostics);

        let mut variants = Vec::new();
        let mut fields = Vec::new();
        match &input.data {
            Data::Struct(data) | Data::Union(data) => {
                for field in data.iter() {
                    let level = if field.ident.is_some() {
                        Level::NamedField
                    } else {
                        Level::UnnamedField
                    };
                    let (attrs, errors) = DeserAttrs::parse_attrs(&field.attrs, level);
                    diagnostics.extend(errors);
                    check_level(&attrs, level, &mut diagnostics);
                    fields.push(FieldAttrs { field, attrs });
                }
            }
            Data::Enum(items) => {
                for variant in items {
                    let (attrs, errors) = DeserAttrs::parse_attrs(&variant.attrs, Level::Variant);
                    diagnostics.extend(errors);
                    check_level(&attrs, Level::Variant, &mut diagnostics);
                    let mut variant_fields = Vec::new();
                    for field in variant.fields.iter() {
                        let level = if field.ident.is_some() {
                            Level::NamedField
                        } else {
                            Level::UnnamedField
                        };
                        let (attrs, errors) = DeserAttrs::parse_attrs(&field.attrs, level);
                        diagnostics.extend(errors);
                        check_level(&attrs, level, &mut diagnostics);
                        variant_fields.push(FieldAttrs { field, attrs });
                    }
                    variants.push(VariantAttrs {
                        variant,
                        attrs,
                        fields: variant_fields,
                    });
                }
            }
        }
        ParsedInput {
            input,
            direction,
            container,
            variants,
            fields,
            diagnostics,
        }
    }
}

/// Attribute names allowed at each level (deser's `AttrLevel::attrs`).
fn allowed(level: Level) -> &'static [&'static str] {
    match level {
        Level::Container => &[
            "rename",
            "rename_all",
            "rename_all_fields",
            "alias_all",
            "tag",
            "tag_alias",
            "content",
            "content_alias",
            "untagged",
            "repr",
            "default",
            "deny_unknown_fields",
            "skip_serializing_optionals",
            "transparent",
            "expecting",
            "as",
            "serialize_as",
            "deserialize_as",
            "bound",
            "serialize_bound",
            "deserialize_bound",
            "crate",
        ],
        Level::Variant => &[
            "rename",
            "rename_all",
            "alias",
            "other",
            "default",
            "untagged",
            "deny_unknown_fields",
            "skip",
            "skip_serializing",
            "skip_deserializing",
            "as",
            "serialize_as",
            "deserialize_as",
            "bound",
            "serialize_bound",
            "deserialize_bound",
        ],
        Level::NamedField => &[
            "rename",
            "alias",
            "default",
            "flatten",
            "required",
            "skip",
            "skip_serializing",
            "skip_deserializing",
            "skip_serializing_if",
            "as",
            "serialize_as",
            "deserialize_as",
            "bound",
            "serialize_bound",
            "deserialize_bound",
            "tag",
        ],
        Level::UnnamedField => &[
            "skip",
            "skip_serializing",
            "skip_deserializing",
            "default",
            "as",
            "serialize_as",
            "deserialize_as",
            "bound",
            "serialize_bound",
            "deserialize_bound",
            "tag",
        ],
    }
}

fn describe(level: Level) -> &'static str {
    match level {
        Level::Container => "types",
        Level::Variant => "variants",
        Level::NamedField => "named fields",
        Level::UnnamedField => "unnamed fields",
    }
}

/// Levenshtein distance, used to suggest a similar attribute for typos.
fn edit_distance(a: &str, b: &str) -> usize {
    let b: Vec<char> = b.chars().collect();
    let mut row: Vec<usize> = (0..=b.len()).collect();
    for (i, ca) in a.chars().enumerate() {
        let mut prev = row[0];
        row[0] = i + 1;
        for (j, cb) in b.iter().enumerate() {
            let current = row[j + 1];
            row[j + 1] = if ca == *cb {
                prev
            } else {
                1 + prev.min(row[j]).min(current)
            };
            prev = current;
        }
    }
    row[b.len()]
}

/// Reject attributes that are not supported at the level where they were
/// written.  Names known from other levels get a targeted message, and typos
/// get the closest supported name.
pub fn check_level(attrs: &DeserAttrs, level: Level, diagnostics: &mut Diagnostics) {
    let valid = allowed(level);
    for (name, span) in &attrs.seen {
        if valid.contains(&name.as_str()) {
            continue;
        }
        let message = if let Some(hint) = serde_hint(name) {
            format!("unsupported attribute `{name}`: {hint}")
        } else {
            let mut others = Vec::new();
            for other in [
                Level::Container,
                Level::Variant,
                Level::NamedField,
                Level::UnnamedField,
            ] {
                if allowed(other).contains(&name.as_str()) {
                    let label = describe(other);
                    if !others.contains(&label) {
                        others.push(label);
                    }
                }
            }
            if !others.is_empty() {
                format!(
                    "`{name}` is not supported on {}, it's supported on {}",
                    describe(level),
                    others.join(" and ")
                )
            } else {
                let similar = valid
                    .iter()
                    .filter(|candidate| edit_distance(name, candidate) <= 2)
                    .min_by_key(|candidate| edit_distance(name, candidate));
                match similar {
                    Some(similar) => {
                        format!("unknown attribute `{name}`, did you mean `{similar}`?")
                    }
                    None => format!(
                        "unknown attribute `{name}`, the attributes of {} are {}",
                        describe(level),
                        valid
                            .iter()
                            .map(|name| format!("`{name}`"))
                            .collect::<Vec<_>>()
                            .join(" and ")
                    ),
                }
            }
        };
        diagnostics.push(Diagnostic::new(*span, message));
    }
}

/// Validate item-kind restrictions and attribute combinations.
pub fn validate(parsed: &ParsedInput<'_>, diagnostics: &mut Diagnostics) {
    let input = parsed.input;
    let container = &parsed.container;
    let is_enum = input.data.is_enum();

    for name in [
        "tag",
        "tag_alias",
        "content",
        "content_alias",
        "untagged",
        "repr",
    ] {
        if container.used(name) && !is_enum {
            if let Some(span) = container.span_of(&[name]) {
                diagnostics.error(span, format!("`{name}` is only supported on enums"));
            }
        }
    }
    if container.transparent
        && !matches!(
            input.data.kind(),
            ItemKind::StructNamed | ItemKind::StructUnnamed
        )
    {
        if let Some(span) = container.span_of(&["transparent"]) {
            diagnostics.error(span, "transparent is only supported on structs with fields");
        }
    }
    if container.used("default") && is_enum {
        if let Some(span) = container.span_of(&["default"]) {
            diagnostics.error(
                span,
                "default is only supported on structs, on enums place it on a variant or a field",
            );
        }
    }
    if container.content.is_some() && container.tag.is_none() {
        diagnostics.error(
            container
                .span_of(&["content"])
                .unwrap_or_else(Span::call_site),
            "content requires a tag attribute",
        );
    }
    if container.untagged && container.tag.is_some() {
        diagnostics.error(
            container
                .span_of(&["untagged"])
                .unwrap_or_else(Span::call_site),
            "untagged cannot be combined with tag",
        );
    }
    if !container.tag_alias.is_empty() && container.tag.is_none() {
        diagnostics.error(
            container
                .span_of(&["tag_alias"])
                .unwrap_or_else(Span::call_site),
            "tag_alias requires a tag attribute",
        );
    }
    if !container.content_alias.is_empty() && container.content.is_none() {
        diagnostics.error(
            container
                .span_of(&["content_alias"])
                .unwrap_or_else(Span::call_site),
            "content_alias requires a content attribute",
        );
    }
    check_tag_keys(container, diagnostics);
    if container.repr {
        for name in ["rename_all", "alias_all", "untagged"] {
            if let Some(span) = container.span_of(&[name]) {
                diagnostics.error(span, format!("`{name}` has no effect together with `repr`"));
            }
        }
    }

    for variant in &parsed.variants {
        validate_variant(variant, container.repr, diagnostics);
    }
    for field in &parsed.fields {
        validate_field(field, diagnostics);
    }
}

fn check_tag_keys(attrs: &DeserAttrs, diagnostics: &mut Diagnostics) {
    let groups: [(&[crate::deser_attrs::Name], &str); 4] = [
        (attrs.tag.as_slice(), "tag"),
        (&attrs.tag_alias, "tag_alias"),
        (attrs.content.as_slice(), "content"),
        (&attrs.content_alias, "content_alias"),
    ];
    let mut seen: Vec<(&str, &str)> = Vec::new();
    for (names, attr) in groups {
        for name in names {
            let Some(lit) = name.as_lit() else { continue };
            if seen.iter().any(|(other, _)| *other == lit) {
                let span = attrs.span_of(&[attr]).unwrap_or_else(Span::call_site);
                diagnostics.error(
                    span,
                    format!("`{lit}` is used more than once as tag or content key"),
                );
            }
            seen.push((lit, attr));
        }
    }
}

fn check_conflict(attrs: &DeserAttrs, name: &str, others: &[&str], diagnostics: &mut Diagnostics) {
    for other in others {
        if let Some(span) = attrs.span_of(&[other]) {
            diagnostics.error(
                span,
                format!("`{other}` has no effect together with `{name}`"),
            );
        }
    }
}

/// The effective skip mode after the `skip` umbrella flag is accounted for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SkipMode {
    None,
    Serialize,
    Deserialize,
    Both,
}

fn skip_mode(attrs: &DeserAttrs) -> SkipMode {
    match (attrs.skip_serializing, attrs.skip_deserializing) {
        (true, true) => SkipMode::Both,
        (true, false) => SkipMode::Serialize,
        (false, true) => SkipMode::Deserialize,
        (false, false) => SkipMode::None,
    }
}

fn check_skip_redundancy(attrs: &DeserAttrs, span: Span, diagnostics: &mut Diagnostics) {
    if attrs.skip && skip_mode(attrs) != SkipMode::None {
        diagnostics.error(span, "skip already skips serialization and deserialization");
    }
}

fn validate_variant(variant: &VariantAttrs<'_>, repr: bool, diagnostics: &mut Diagnostics) {
    let attrs = &variant.attrs;
    if attrs.used("rename_all") && !variant.variant.fields.is_named() {
        if let Some(span) = attrs.span_of(&["rename_all"]) {
            diagnostics.error(
                span,
                "rename_all on variants renames the fields of struct variants",
            );
        }
    }
    if repr && attrs.used("rename") {
        if let Some(span) = attrs.span_of(&["rename"]) {
            diagnostics.error(
                span,
                "variants are named by their discriminants with `repr`",
            );
        }
    }
    if attrs.skip {
        check_skip_redundancy(attrs, variant.variant.span, diagnostics);
        check_conflict(
            attrs,
            "skip",
            &[
                "rename",
                "rename_all",
                "alias",
                "other",
                "default",
                "deny_unknown_fields",
                "untagged",
                "as",
                "serialize_as",
                "deserialize_as",
            ],
            diagnostics,
        );
    } else {
        if attrs.skip_deserializing {
            check_conflict(
                attrs,
                "skip_deserializing",
                &[
                    "alias",
                    "other",
                    "default",
                    "deny_unknown_fields",
                    "deserialize_as",
                ],
                diagnostics,
            );
        }
        if attrs.skip_serializing {
            check_conflict(attrs, "skip_serializing", &["serialize_as"], diagnostics);
        }
    }
    if attrs.untagged {
        check_conflict(
            attrs,
            "untagged",
            &["rename", "alias", "other", "default"],
            diagnostics,
        );
    }
}

fn validate_field(field: &FieldAttrs<'_>, diagnostics: &mut Diagnostics) {
    let attrs = &field.attrs;
    let named = field.field.ident.is_some();
    if named {
        if attrs.skip {
            check_skip_redundancy(attrs, field.field.span, diagnostics);
            check_conflict(
                attrs,
                "skip",
                &[
                    "rename",
                    "alias",
                    "flatten",
                    "skip_serializing_if",
                    "required",
                    "as",
                    "serialize_as",
                    "deserialize_as",
                    "tag",
                ],
                diagnostics,
            );
        }
        if attrs.skip_serializing && !attrs.skip {
            check_conflict(
                attrs,
                "skip_serializing",
                &["skip_serializing_if", "serialize_as", "flatten", "tag"],
                diagnostics,
            );
        }
        if attrs.skip_deserializing && !attrs.skip {
            check_conflict(
                attrs,
                "skip_deserializing",
                &["alias", "required", "deserialize_as", "flatten", "tag"],
                diagnostics,
            );
        }
        if attrs.required {
            check_conflict(
                attrs,
                "required",
                &["default", "flatten", "tag"],
                diagnostics,
            );
        }
        if attrs.flatten && attrs.default.is_some() {
            diagnostics.error(field.field.span, "cannot combine flatten and default");
        }
        if attrs.flatten && attrs.any_adapter() {
            diagnostics.error(
                field.field.span,
                "cannot combine flatten with as, serialize_as or deserialize_as",
            );
        }
        if attrs.tag_flag
            && (attrs.rename_ser.is_some()
                || attrs.rename_de.is_some()
                || !attrs.aliases.is_empty()
                || attrs.default.is_some()
                || attrs.flatten
                || attrs.skip_serializing_if.is_some())
        {
            diagnostics.error(
                field.field.span,
                "tag fields only support the as, serialize_as and deserialize_as attributes",
            );
        }
    } else {
        if attrs.skip {
            check_skip_redundancy(attrs, field.field.span, diagnostics);
            check_conflict(
                attrs,
                "skip",
                &["as", "serialize_as", "deserialize_as", "tag"],
                diagnostics,
            );
        }
        if attrs.skip_serializing && !attrs.skip {
            check_conflict(
                attrs,
                "skip_serializing",
                &["serialize_as", "tag"],
                diagnostics,
            );
        }
        if attrs.skip_deserializing && !attrs.skip {
            check_conflict(
                attrs,
                "skip_deserializing",
                &["deserialize_as", "tag"],
                diagnostics,
            );
        }
        if attrs.default.is_some() && !attrs.skip_deserializing && !attrs.skip {
            diagnostics.error(
                attrs.span_of(&["default"]).unwrap_or(field.field.span),
                "`default` on unnamed fields requires `skip` or `skip_deserializing`",
            );
        }
    }
}

/// Which directions an attribute affects as `(serialize, deserialize)`.
/// `None` marks attributes that apply to forwarding as well and therefore
/// never have "no effect".
fn affected_directions(level: Level, name: &str) -> Option<(bool, bool)> {
    const SER: (bool, bool) = (true, false);
    const DE: (bool, bool) = (false, true);
    const BOTH: (bool, bool) = (true, true);
    Some(match (level, name) {
        (
            Level::Container,
            "as" | "serialize_as" | "deserialize_as" | "bound" | "serialize_bound"
            | "deserialize_bound" | "crate" | "rename",
        ) => return None,
        (Level::Container, "default" | "deny_unknown_fields" | "expecting") => DE,
        (Level::Container, "skip_serializing_optionals") => SER,
        (Level::Container, _) => BOTH,
        (
            Level::Variant,
            "alias"
            | "default"
            | "skip_deserializing"
            | "deny_unknown_fields"
            | "deserialize_as"
            | "deserialize_bound",
        ) => DE,
        (Level::Variant, "skip_serializing" | "serialize_as" | "serialize_bound") => SER,
        (Level::Variant, _) => BOTH,
        (
            Level::NamedField,
            "alias" | "default" | "deserialize_as" | "skip_deserializing" | "required",
        ) => DE,
        (
            Level::NamedField,
            "skip_serializing_if" | "serialize_as" | "skip_serializing" | "serialize_bound",
        ) => SER,
        (Level::NamedField, "deserialize_bound") => DE,
        (Level::NamedField, _) => BOTH,
        (Level::UnnamedField, "default" | "deserialize_as" | "skip_deserializing") => DE,
        (Level::UnnamedField, "serialize_as" | "skip_serializing" | "serialize_bound") => SER,
        (Level::UnnamedField, "deserialize_bound") => DE,
        (Level::UnnamedField, _) => BOTH,
    })
}

/// Reject attributes that have no effect because the container forwards the
/// current direction to an adapter.  Adapters wrapping the derived impl do
/// not forward: the derived impl still uses the attributes.
pub fn check_forward(parsed: &ParsedInput<'_>, diagnostics: &mut Diagnostics) {
    let container = &parsed.container;
    let forwards = (
        container.adapter_tokens_for(Direction::Serialize).is_some()
            && !container.uses_derived(Direction::Serialize),
        container
            .adapter_tokens_for(Direction::Deserialize)
            .is_some()
            && !container.uses_derived(Direction::Deserialize),
    );
    let direction = parsed.direction;

    let mut check = |level: Level, attrs: &DeserAttrs| {
        for (name, span) in &attrs.seen {
            let Some((ser, de)) = affected_directions(level, name) else {
                continue;
            };
            let ignored = (!ser || forwards.0) && (!de || forwards.1);
            let relevant = match direction {
                Direction::Serialize => ser,
                Direction::Deserialize => de,
            };
            if !ignored || !relevant {
                continue;
            }
            let what = match (ser, de) {
                (true, true) => "serialized and deserialized",
                (true, false) => "serialized",
                _ => "deserialized",
            };
            let target = match level {
                Level::Container => "",
                Level::Variant => " (the variants are not used)",
                Level::NamedField | Level::UnnamedField => " (the fields are not used)",
            };
            diagnostics.error(
                *span,
                format!("`{name}` has no effect as the type is {what} with an adapter{target}"),
            );
        }
    };

    check(Level::Container, container);
    for variant in &parsed.variants {
        check(Level::Variant, &variant.attrs);
        for field in &variant.fields {
            let level = if field.field.ident.is_some() {
                Level::NamedField
            } else {
                Level::UnnamedField
            };
            check(level, &field.attrs);
        }
    }
    for field in &parsed.fields {
        let level = if field.field.ident.is_some() {
            Level::NamedField
        } else {
            Level::UnnamedField
        };
        check(level, &field.attrs);
    }
}

/// Run every rule in this module.
pub fn validate_all(parsed: &ParsedInput<'_>, diagnostics: &mut Diagnostics) {
    validate(parsed, diagnostics);
    check_forward(parsed, diagnostics);
}

#[cfg(test)]
mod tests {
    use super::*;
    use winnow_syn::derive::derive_input;

    fn parse(text: &str) -> DeriveInput {
        derive_input(text.parse().unwrap()).unwrap()
    }

    fn errors(text: &str, direction: Direction) -> Vec<String> {
        let input = parse(text);
        let parsed = ParsedInput::parse(&input, direction);
        let mut diagnostics = Diagnostics::new();
        diagnostics.extend(parsed.diagnostics.clone());
        validate_all(&parsed, &mut diagnostics);
        diagnostics
            .items
            .iter()
            .map(|d| d.message.to_string())
            .collect()
    }

    #[test]
    fn enum_only_attributes() {
        // `rename_all_fields` is deliberately absent: the enum derive puts it
        // on generated `__Variant*` helper structs, so it is legal there.
        for attr in ["tag = \"kind\"", "untagged", "repr"] {
            let found = errors(
                &format!("#[deser({attr})] struct S {{ a: u8 }}"),
                Direction::Serialize,
            );
            assert!(
                found.iter().any(|m| m.contains("only supported on enums")),
                "{attr}: {found:?}"
            );
        }
        assert!(errors("#[deser(repr)] enum E { A, B }", Direction::Serialize).is_empty());
    }

    #[test]
    fn transparent_and_default_item_kinds() {
        let found = errors("#[deser(transparent)] enum E { A }", Direction::Serialize);
        assert!(
            found
                .iter()
                .any(|m| m.contains("transparent is only supported"))
        );
        let found = errors("#[deser(transparent)] struct S;", Direction::Serialize);
        assert!(
            found
                .iter()
                .any(|m| m.contains("transparent is only supported"))
        );
        assert!(errors("#[deser(transparent)] struct S(u8);", Direction::Serialize).is_empty());
        let found = errors("#[deser(default)] enum E { A }", Direction::Deserialize);
        assert!(
            found
                .iter()
                .any(|m| m.contains("default is only supported on structs"))
        );
    }

    #[test]
    fn field_tag_flag_and_repr_conflicts() {
        let found = errors(
            "#[deser(repr)] enum E { #[deser(rename = \"a\")] A = 1, B }",
            Direction::Serialize,
        );
        assert!(
            found
                .iter()
                .any(|m| m.contains("named by their discriminants"))
        );
        let found = errors(
            "struct S { #[deser(tag, rename = \"x\")] kind: u8 }",
            Direction::Serialize,
        );
        assert!(found.iter().any(|m| m.contains("tag fields only support")));
    }

    #[test]
    fn level_restrictions() {
        let found = errors("#[deser(flatten)] struct S { a: u8 }", Direction::Serialize);
        assert!(found.iter().any(|m| m.contains("not supported on types")));
        let found = errors(
            "struct S(#[deser(rename = \"x\")] u8);",
            Direction::Serialize,
        );
        assert!(
            found
                .iter()
                .any(|m| m.contains("not supported on unnamed fields"))
        );
        let found = errors(
            "enum E { #[deser(rename_all = \"camelCase\")] A(u8) }",
            Direction::Serialize,
        );
        assert!(found.iter().any(|m| m.contains("struct variants")));
    }

    #[test]
    fn conflicts() {
        let found = errors(
            "struct S { #[deser(skip, rename = \"x\")] a: u8 }",
            Direction::Serialize,
        );
        assert!(found.iter().any(|m| m.contains("has no effect together")));
        let found = errors(
            "struct S { #[deser(required, default)] a: Option<u8> }",
            Direction::Deserialize,
        );
        assert!(found.iter().any(|m| m.contains("has no effect together")));
        let found = errors(
            "struct S(#[deser(default = 1)] u8);",
            Direction::Deserialize,
        );
        assert!(found.iter().any(|m| m.contains("requires `skip`")));
    }

    #[test]
    fn forward_makes_attributes_useless() {
        let text = r#"#[deser(as = adapters::Wrap<T>)] struct S<T> {
            #[deser(default)] a: T,
        }"#;
        let found = errors(text, Direction::Deserialize);
        assert!(
            found
                .iter()
                .any(|m| m.contains("has no effect as the type is deserialized"))
        );
        // A wrapping adapter keeps the derived implementation, so the
        // attributes still apply.
        let text = r#"#[deser(as = adapters::Wrap<_>)] struct S<T> {
            #[deser(default)] a: T,
        }"#;
        assert!(errors(text, Direction::Deserialize).is_empty());
    }

    #[test]
    fn tag_key_duplicates() {
        let found = errors(
            r#"#[deser(tag = "kind", tag_alias = "kind")] enum E { A }"#,
            Direction::Deserialize,
        );
        assert!(found.iter().any(|m| m.contains("more than once")));
    }

    #[test]
    fn typo_suggestion() {
        let found = errors(
            "#[deser(rename_al = \"camelCase\")] struct S { a: u8 }",
            Direction::Serialize,
        );
        assert!(found.iter().any(|m| m.contains("did you mean")));
    }
}
