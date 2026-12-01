//! Native enum representation emission (no `syn`, no crate re-exports).
//!
//! The four serde-style representations are selected by the container
//! attributes: external (default), internal (`tag`), adjacent (`tag` +
//! `content`) and untagged.  `#[deser(other)]` variants receive unknown tags.
//!
//! Every generic Rust-syntax node and token primitive comes straight from
//! `winnow_syn`; only shared deser semantics come from `crate::codegen` and
//! `crate::deser_attrs`.

use quote::quote;
use winnow_syn::attrs::Attribute;
use winnow_syn::derive::{DeriveInput, Field, Fields, Variant};
use winnow_syn::generics::GenericParam;
use winnow_syn::ty::Type;
use winnow_syn::{Ident, Literal, SharedStr, Span, SpanError, TokenStream, TokenTree};

use crate::codegen::*;
use crate::deser_attrs::{
    DeserAttrs, Direction as AttrDirection, Name, RenameAll, TypeDefault, VariantName,
    discriminant_names, name_to_tokens,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Repr {
    External,
    Internal,
    Adjacent,
    Untagged,
}

fn repr_of(attrs: &DeserAttrs) -> Repr {
    if attrs.untagged {
        Repr::Untagged
    } else if attrs.tag.is_some() && attrs.content.is_some() {
        Repr::Adjacent
    } else if attrs.tag.is_some() {
        Repr::Internal
    } else {
        Repr::External
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Shape {
    Unit,
    Tuple,
    Named,
}

/// The content of a variant: all fields except the tag field.  This mirrors
/// `deser-derive`'s `enums::Content`; the direction determines which fields
/// are skipped and which adapter applies.
#[derive(Debug, Clone)]
enum Content {
    Unit,
    Newtype(usize),
    Tuple(Vec<usize>),
    Struct(Vec<usize>),
    Adapted(Vec<usize>),
}

struct FieldInfo<'a> {
    field: &'a Field,
    attrs: DeserAttrs,
    binding: Ident,
}

impl FieldInfo<'_> {
    fn ty(&self) -> &Type {
        &self.field.ty
    }

    /// The type the field is deserialized as, including a field adapter.
    fn de_ty(&self) -> TokenStream {
        let ty = type_tokens(self.ty());
        match field_adapter(&self.attrs, Direction::Deserialize) {
            Some(adapter) => {
                let adapter = type_tokens(&adapter);
                quote! { __deser::adapters::As<#ty, #adapter> }
            }
            None => ty,
        }
    }

    fn unwrap(&self, value: TokenStream) -> TokenStream {
        if field_adapter(&self.attrs, Direction::Deserialize).is_some() {
            quote! { #value.into_inner() }
        } else {
            value
        }
    }

    fn ser_ref(&self) -> TokenStream {
        let binding = &self.binding;
        serialize_ref(
            self.ty(),
            field_adapter(&self.attrs, Direction::Serialize).as_ref(),
            quote! { #binding },
        )
    }

    fn ser_handle(&self) -> TokenStream {
        let binding = &self.binding;
        serialize_handle(
            self.ty(),
            field_adapter(&self.attrs, Direction::Serialize).as_ref(),
            quote! { #binding },
        )
    }
}

struct VariantInfo<'a> {
    variant: &'a Variant,
    attrs: DeserAttrs,
    /// The resolved name, needed for atoms and tag handles.
    variant_name: VariantName,
    /// A `&'static str` for descriptions and error messages.
    name_str: TokenStream,
    /// All tags that select the variant; empty for untagged variants.
    names: Vec<VariantName>,
    shape: Shape,
    fields: Vec<FieldInfo<'a>>,
    content: Content,
    /// The adapter of the variant for this direction, if any.
    adapted: Option<Type>,
    repr: Repr,
    tag_field: Option<usize>,
    untagged: bool,
    other: bool,
    default: bool,
}

impl VariantInfo<'_> {
    fn content_fields(&self) -> Vec<&FieldInfo<'_>> {
        match &self.content {
            Content::Unit => Vec::new(),
            Content::Newtype(idx) => vec![&self.fields[*idx]],
            Content::Tuple(idxs) | Content::Struct(idxs) | Content::Adapted(idxs) => {
                idxs.iter().map(|idx| &self.fields[*idx]).collect()
            }
        }
    }

    fn tag_field(&self) -> Option<&FieldInfo<'_>> {
        self.tag_field.map(|idx| &self.fields[idx])
    }
}

/// Render a variant name as an expression for use in generated code.
fn variant_name_tokens(name: &VariantName, span: Span) -> TokenStream {
    let mut lit = match name {
        VariantName::Str(name) => Literal::string(name),
        VariantName::U64(value) => Literal::u64_unsuffixed(*value),
        VariantName::I64(value) if *value < 0 => {
            let mut lit = Literal::i64_unsuffixed(-*value);
            let mut out = punct_tokens('-', span);
            lit.set_span(span);
            out.extend(std::iter::once(TokenTree::Literal(lit)));
            return out;
        }
        VariantName::I64(value) => Literal::i64_unsuffixed(*value),
        VariantName::Bool(value) => {
            let mut ident = Ident::new(if *value { "true" } else { "false" }, span);
            ident.set_span(span);
            return std::iter::once(TokenTree::Ident(ident)).collect();
        }
        VariantName::Expr(tokens) => return tokens.clone(),
    };
    lit.set_span(span);
    std::iter::once(TokenTree::Literal(lit)).collect()
}

/// The name of a variant as a `&str` expression, for `Variants::names` and
/// `Describe`.  Constant and macro names are evaluated at runtime.
fn variant_name_str(name: &VariantName) -> TokenStream {
    match name {
        VariantName::Str(name) => {
            std::iter::once(TokenTree::Literal(Literal::string(name))).collect()
        }
        VariantName::Expr(tokens) => tokens.clone(),
        other => std::iter::once(TokenTree::Literal(Literal::string(&other.display()))).collect(),
    }
}

/// The atom a unit variant serializes to.
fn variant_atom(name: &VariantName, span: Span) -> TokenStream {
    match name {
        VariantName::Str(name) => {
            let lit = variant_name_tokens(&VariantName::Str(name.clone()), span);
            quote! { __deser::Atom::Str(__deser::Text::borrowed(#lit)) }
        }
        VariantName::U64(_) => {
            let value = variant_name_tokens(name, span);
            quote! { __deser::Atom::U64(#value) }
        }
        VariantName::I64(_) => {
            let value = variant_name_tokens(name, span);
            quote! { __deser::Atom::I64(#value) }
        }
        VariantName::Bool(_) => {
            let value = variant_name_tokens(name, span);
            quote! { __deser::Atom::Bool(#value) }
        }
        VariantName::Expr(tokens) => {
            quote! { __deser::Atom::Str(__deser::Text::borrowed(#tokens)) }
        }
    }
}

/// A `UnitName` for the fast path of an enum with only unit variants.
fn variant_unit_name(name: &VariantName, _span: Span) -> TokenStream {
    match name {
        VariantName::Str(name) => {
            let lit = Literal::string(name);
            quote! { __deser::__derive::UnitName::Str(#lit) }
        }
        VariantName::U64(value) => quote! { __deser::__derive::UnitName::U64(#value) },
        VariantName::I64(value) => quote! { __deser::__derive::UnitName::I64(#value) },
        VariantName::Bool(value) => quote! { __deser::__derive::UnitName::Bool(#value) },
        VariantName::Expr(tokens) => {
            quote! { __deser::__derive::UnitName::Str(#tokens) }
        }
    }
}

/// A serialization handle for a variant name used as a tag value.
fn variant_ser_handle(name: &VariantName, span: Span) -> TokenStream {
    let value = variant_name_tokens(name, span);
    quote! { __deser::ser::SerializeHandle::to(&#value) }
}

/// `rename_all` written as `rename_all(serialize = ...)` must not leak into
/// the other direction.  The grammar keeps both slots of a plain value.
fn rename_all_direction(attrs: &DeserAttrs, direction: Direction) -> Option<RenameAll> {
    let value = match direction {
        Direction::Serialize => attrs.rename_all_ser.as_deref(),
        Direction::Deserialize => attrs.rename_all_de.as_deref(),
    };
    value.and_then(RenameAll::from_str)
}

/// Resolve the name of a variant for one direction.
fn resolved_variant_name(
    variant: &Variant,
    attrs: &DeserAttrs,
    container: &DeserAttrs,
    direction: Direction,
    discriminants: Option<&[(Ident, VariantName)]>,
) -> VariantName {
    if let Some(name) = attrs.variant_name_for(direction.into()) {
        return name.clone();
    }
    if let Some(name) = attrs.rename_for(direction.into()) {
        return match name {
            Name::Lit(name) => VariantName::Str(name.clone()),
            Name::Expr(_) => VariantName::Expr(name_to_tokens(name)),
        };
    }
    if let Some(discriminants) = discriminants {
        if let Some((_, name)) = discriminants
            .iter()
            .find(|(ident, _)| ident == &variant.ident)
        {
            return name.clone();
        }
    }
    let raw_name = variant.ident.to_string();
    let name = unraw(&raw_name);
    VariantName::Str(SharedStr::Owned(
        rename_all_direction(container, direction)
            .map(|style| style.apply_to_variant(name))
            .unwrap_or_else(|| name.to_string()),
    ))
}

/// Match arms for `__deser::__derive::Tag` values.
fn tag_arms(names: &[VariantName], result: &TokenStream) -> TokenStream {
    let mut arms = Vec::new();
    for name in names {
        match name {
            VariantName::Str(name) => {
                let lit = Literal::string(name);
                arms.push(quote! { __deser::__derive::Tag::Str(#lit) => #result, });
            }
            VariantName::U64(value) => {
                arms.push(quote! { __deser::__derive::Tag::U64(#value) => #result, });
            }
            VariantName::I64(value) => {
                arms.push(quote! { __deser::__derive::Tag::I64(#value) => #result, });
            }
            VariantName::Bool(value) => {
                arms.push(quote! { __deser::__derive::Tag::Bool(#value) => #result, });
            }
            VariantName::Expr(name) => {
                arms.push(quote! {
                    __deser::__derive::Tag::Str(__name) if __name == (#name) => #result,
                });
            }
        }
    }
    quote! { #(#arms)* }
}

/// The representation and per-variant content plan for one direction.
/// Computed once so the Serialize and Deserialize emitters cannot disagree.
struct EnumPlan<'a> {
    repr: Repr,
    variants: Vec<VariantInfo<'a>>,
}

/// Collect the variants of an enum for one direction.
fn collect_variants<'a>(
    input: &DeriveInput,
    attrs: &DeserAttrs,
    variants: &'a [Variant],
    direction: Direction,
) -> CodegenResult<EnumPlan<'a>> {
    let discriminants = if attrs.repr {
        let pairs = variants
            .iter()
            .map(|variant| (variant.ident.clone(), variant.discriminant.clone()))
            .collect::<Vec<_>>();
        match discriminant_names(&pairs) {
            Ok(names) => Some(names),
            Err(_) => return Err(SpanError::new(input.span, "invalid discriminant")),
        }
    } else {
        None
    };
    let repr = repr_of(attrs);
    let mut out = Vec::new();
    for variant in variants {
        let variant_attrs = variant_attrs(variant)?;
        let name = resolved_variant_name(
            variant,
            &variant_attrs,
            attrs,
            direction,
            discriminants.as_deref(),
        );
        let name_str = variant_name_str(&name);
        let variant_repr = if variant_attrs.untagged {
            if repr == Repr::Untagged {
                return Err(SpanError::new(
                    variant.span,
                    "untagged has no effect on variants of untagged enums",
                ));
            }
            Repr::Untagged
        } else {
            repr
        };
        let untagged = variant_repr == Repr::Untagged;
        let mut names = Vec::new();
        if !untagged {
            names.push(name.clone());
            names.extend(variant_attrs.variant_aliases.iter().cloned());
            names.extend(variant_attrs.aliases.iter().map(|alias| match alias {
                Name::Lit(name) => VariantName::Str(name.clone()),
                Name::Expr(_) => VariantName::Expr(name_to_tokens(alias)),
            }));
            for style in &attrs.alias_all {
                if let Some(style) = RenameAll::from_str(style) {
                    let alias = VariantName::Str(SharedStr::Owned(
                        style.apply_to_variant(&unraw(&variant.ident.to_string())),
                    ));
                    if alias != name && !names.contains(&alias) {
                        names.push(alias);
                    }
                }
            }
        }
        let shape = match &variant.fields {
            Fields::Unit => Shape::Unit,
            Fields::Unnamed(_) => Shape::Tuple,
            Fields::Named(_) => Shape::Named,
        };
        let fields = all_fields(&variant.fields)
            .iter()
            .enumerate()
            .map(|(index, field)| {
                let attrs = field_attrs(field)?;
                Ok(FieldInfo {
                    field,
                    attrs,
                    binding: Ident::new(&format!("__f{}", index), field.span),
                })
            })
            .collect::<CodegenResult<Vec<_>>>()?;
        let mut tag_field = None;
        for (index, field) in fields.iter().enumerate() {
            if field.attrs.tag_flag {
                tag_field = Some(index);
            }
        }
        let active = fields
            .iter()
            .enumerate()
            .filter(|(index, field)| {
                Some(*index) != tag_field && !is_skipped(&field.attrs, direction)
            })
            .map(|(index, _)| index)
            .collect::<Vec<_>>();
        let content_idxs = fields
            .iter()
            .enumerate()
            .filter(|(index, _)| Some(*index) != tag_field)
            .map(|(index, _)| index)
            .collect::<Vec<_>>();
        let other = variant_attrs.other;
        let content = match shape {
            Shape::Unit => Content::Unit,
            Shape::Tuple => match active.len() {
                0 => Content::Unit,
                1 if variant_repr == Repr::Internal
                    && !other
                    && is_unit_type(fields[active[0]].ty())
                    && field_adapter(&fields[active[0]].attrs, direction).is_none() =>
                {
                    Content::Unit
                }
                1 => Content::Newtype(active[0]),
                _ => Content::Tuple(active.clone()),
            },
            Shape::Named if tag_field.is_some() && content_idxs.is_empty() => Content::Unit,
            Shape::Named => Content::Struct(content_idxs),
        };
        let has_default = variant_attrs.default.is_some();
        let adapted = field_adapter(&variant_attrs, direction);
        let content = if adapted.is_some() {
            Content::Adapted(active)
        } else {
            content
        };
        out.push(VariantInfo {
            variant,
            attrs: variant_attrs,
            variant_name: name,
            name_str,
            names,
            shape,
            fields,
            content,
            adapted,
            repr: variant_repr,
            tag_field,
            untagged,
            other,
            default: has_default,
        });
    }
    Ok(EnumPlan {
        repr,
        variants: out,
    })
}

fn is_unit_type(ty: &Type) -> bool {
    match ty {
        Type::Tuple(elems) => elems.is_empty(),
        Type::Paren(inner) => is_unit_type(inner),
        _ => false,
    }
}

fn is_unit_enum(variants: &[VariantInfo<'_>]) -> bool {
    variants.iter().all(|v| v.shape == Shape::Unit)
}

/// Pattern binding all fields by reference.
fn pattern(info: &VariantInfo<'_>, ident: &Ident) -> TokenStream {
    let var = &info.variant.ident;
    let bindings = info
        .fields
        .iter()
        .map(|field| &field.binding)
        .collect::<Vec<_>>();
    match info.shape {
        Shape::Unit => quote! { #ident::#var },
        Shape::Tuple => quote! { #ident::#var(#(ref #bindings),*) },
        Shape::Named => {
            let names = info
                .fields
                .iter()
                .map(|field| field.field.ident.as_ref().unwrap())
                .collect::<Vec<_>>();
            quote! { #ident::#var { #(#names: ref #bindings),* } }
        }
    }
}

fn wildcard_pattern(info: &VariantInfo<'_>, ident: &Ident) -> TokenStream {
    let var = &info.variant.ident;
    match info.shape {
        Shape::Unit => quote! { #ident::#var },
        Shape::Tuple => quote! { #ident::#var(..) },
        Shape::Named => quote! { #ident::#var { .. } },
    }
}

fn all_fields(fields: &Fields) -> &[Field] {
    match fields {
        Fields::Named(fields) | Fields::Unnamed(fields) => fields,
        Fields::Unit => &[],
    }
}

/// Returns the value that serializes with the adapter of a variant, and
/// whether it is owned (a tuple of the fields' references).
fn adapted_value(info: &VariantInfo<'_>) -> Option<(TokenStream, bool)> {
    let (Content::Adapted(idxs), Some(adapter)) = (&info.content, &info.adapted) else {
        return None;
    };
    let adapter = type_tokens(adapter);
    Some(match idxs[..] {
        [] => (
            quote! { __deser::ser::SerializeRef::serialize_as::<#adapter, ()>(&()) },
            false,
        ),
        [idx] => {
            let field = &info.fields[idx];
            let ty = type_tokens(field.ty());
            let binding = &field.binding;
            (
                quote! { __deser::ser::SerializeRef::serialize_as::<#adapter, #ty>(#binding) },
                false,
            )
        }
        _ => {
            let bindings = idxs.iter().map(|idx| &info.fields[*idx].binding);
            (
                quote! { __deser::adapters::As::<_, #adapter>::new((#(#bindings,)*)) },
                true,
            )
        }
    })
}

/// Builds a struct with the fields of a struct variant.  Flattened fields
/// push `FieldSer::Flatten`, so the resulting value is a `FlatFieldsSer`.
fn fields_ser(
    info: &VariantInfo<'_>,
    container: &DeserAttrs,
    tag: Option<(TokenStream, TokenStream)>,
) -> TokenStream {
    let content_fields = info.content_fields();
    let flatten = content_fields
        .iter()
        .any(|field| field.attrs.flatten && !is_skipped(&field.attrs, Direction::Serialize));
    let field_item = |name: TokenStream, handle: TokenStream| {
        if flatten {
            quote! { __deser::__derive::FieldSer::Field(#name, #handle) }
        } else {
            quote! { (#name, #handle) }
        }
    };
    let tag_push = tag.map(|(name, handle)| {
        let item = field_item(name, handle);
        quote! { __fields.push(#item); }
    });
    let mut pushes = Vec::new();
    for field in &content_fields {
        if is_skipped(&field.attrs, Direction::Serialize) {
            continue;
        }
        let binding = &field.binding;
        let mut conditions = Vec::new();
        if let Some(path) = skip_serializing_if(&field.attrs) {
            conditions.push(quote! { #path(#binding) });
        }
        let push = if field.attrs.flatten {
            quote! {
                __fields.push(__deser::__derive::FieldSer::Flatten(
                    __deser::ser::SerializeRef::new(#binding)
                ));
            }
        } else {
            if container.skip_serializing_optionals {
                conditions.push(is_optional(
                    field.ty(),
                    field_adapter(&field.attrs, Direction::Serialize).as_ref(),
                    quote! { #binding },
                ));
            }
            let name = field
                .field
                .ident
                .as_ref()
                .map(|ident| {
                    field_name_for(
                        ident,
                        &field.attrs,
                        container,
                        Some(&info.attrs),
                        Direction::Serialize,
                    )
                })
                .unwrap_or_default();
            let item = field_item(name, field.ser_handle());
            quote! { __fields.push(#item); }
        };
        pushes.push(if conditions.is_empty() {
            push
        } else {
            quote! {
                if !(#(#conditions)||*) {
                    #push
                }
            }
        });
    }
    let fields = if flatten {
        let skip_optionals = container.skip_serializing_optionals;
        quote! {
            __deser::__derive::FlatFieldsSer {
                fields: __fields,
                skip_optionals: #skip_optionals,
            }
        }
    } else {
        quote! { __deser::__derive::FieldsSer(__fields) }
    };
    quote! {
        {
            let mut __fields = __deser::__derive::Vec::new();
            #tag_push
            #(#pushes)*
            #fields
        }
    }
}

/// A serialization handle for the content of a variant.
fn content_handle(info: &VariantInfo<'_>, container: &DeserAttrs) -> TokenStream {
    match &info.content {
        Content::Unit => quote! { __deser::ser::SerializeHandle::to(&()) },
        Content::Newtype(idx) => info.fields[*idx].ser_handle(),
        Content::Tuple(_) => {
            let fields = info.content_fields();
            let handles = fields.iter().map(|field| field.ser_handle());
            quote! {
                __deser::ser::SerializeHandle::arena(
                    __deser::__derive::SeqSer(__deser::__derive::Vec::from([#(#handles),*])),
                    __state)
            }
        }
        Content::Struct(_) => {
            let fields = fields_ser(info, container, None);
            quote! { __deser::ser::SerializeHandle::arena(#fields, __state) }
        }
        Content::Adapted(_) => match adapted_value(info).unwrap() {
            (value, true) => quote! { __deser::ser::SerializeHandle::arena(#value, __state) },
            (value, false) => quote! { __deser::ser::SerializeHandle::from(#value) },
        },
    }
}

/// Serialize a data-carrying enum.
pub fn derive_serialize(
    input: &DeriveInput,
    attrs: &DeserAttrs,
    variants: &[Variant],
) -> CodegenResult<TokenStream> {
    let plan = collect_variants(input, attrs, variants, Direction::Serialize)?;
    let infos = plan.variants;
    if is_unit_enum(&infos) {
        return unit_enum_serialize(input, attrs, &infos);
    }
    let ident = &input.ident;
    let generics = generics_tokens_for(input, Direction::Serialize, attrs);
    let (decl, ty_args, where_clause) =
        (&generics.decl, &generics.ty_args, generics.where_clause());
    let ser_trait = ser_trait(attrs);
    let type_name = container_name(input, attrs);
    let mut arms = Vec::new();
    let mut describe_arms = Vec::new();

    for info in &infos {
        let wild = wildcard_pattern(info, ident);
        let repr_for_variant = info.repr;
        let repr_tokens = match repr_for_variant {
            Repr::External => quote! { __deser::ser::VariantRepr::External },
            Repr::Internal => {
                let tag = name_tokens(attrs.tag.as_ref().ok_or_else(|| {
                    SpanError::new(input.span, "internal representation requires a tag")
                })?);
                quote! { __deser::ser::VariantRepr::Internal { tag: #tag } }
            }
            Repr::Adjacent => {
                let tag = name_tokens(attrs.tag.as_ref().ok_or_else(|| {
                    SpanError::new(input.span, "adjacent representation requires a tag")
                })?);
                let content = name_tokens(attrs.content.as_ref().ok_or_else(|| {
                    SpanError::new(input.span, "adjacent representation requires content")
                })?);
                quote! { __deser::ser::VariantRepr::Adjacent { tag: #tag, content: #content } }
            }
            Repr::Untagged => quote! { __deser::ser::VariantRepr::Untagged },
        };
        let name = &info.name_str;
        let kind = match &info.content {
            Content::Unit => quote! { __deser::ser::VariantKind::Unit },
            Content::Newtype(_) => quote! { __deser::ser::VariantKind::Newtype },
            Content::Tuple(_) => quote! { __deser::ser::VariantKind::Tuple },
            Content::Struct(_) => quote! { __deser::ser::VariantKind::Struct },
            Content::Adapted(_) => quote! { __deser::ser::VariantKind::Newtype },
        };
        let describe_variant = quote! {
            __d.variant(&__deser::ser::Variant::new(#type_name, #name, #kind, #repr_tokens));
        };
        if info.attrs.skipped(AttrDirection::Serialize) {
            describe_arms.push(quote! { #wild => {} });
            arms.push(quote! {
                #wild => return __deser::__derive::Err(
                    __deser::__derive::skipped_variant(#type_name, #name)),
            });
            continue;
        }
        let pat = pattern(info, ident);
        let tag = attrs.tag.as_ref().map(name_tokens).unwrap_or_default();
        let tag_handle = match info.tag_field() {
            Some(field) => field.ser_handle(),
            None => variant_ser_handle(&info.variant_name, info.variant.span),
        };
        let is_unit = matches!(&info.content, Content::Unit);

        // Newtypes of untagged and internally tagged enums serialize as their
        // content, which describes itself as well.
        let describe_arm = match (&repr_for_variant, &info.content) {
            (Repr::Untagged | Repr::Internal, Content::Newtype(idx)) => {
                let value = info.fields[*idx].ser_ref();
                quote! { #pat => { #describe_variant #value.describe(__d); } }
            }
            (Repr::Untagged | Repr::Internal, Content::Adapted(_)) => {
                let value = match adapted_value(info).unwrap() {
                    (value, true) => quote! { __deser::ser::SerializeRef::new(&#value) },
                    (value, false) => value,
                };
                quote! { #pat => { #describe_variant #value.describe(__d); } }
            }
            _ => quote! { #wild => { #describe_variant } },
        };
        describe_arms.push(describe_arm);

        let emit = match repr_for_variant {
            Repr::External if is_unit => match info.tag_field() {
                Some(_) => quote! { __deser::ser::Emit::Forward(#tag_handle) },
                None => {
                    let atom = variant_atom(&info.variant_name, info.variant.span);
                    quote! { __deser::ser::Emit::Atom(#atom) }
                }
            },
            Repr::External => {
                let content = content_handle(info, attrs);
                match info.tag_field().is_none() && info.variant_name.as_str().is_some() {
                    true => quote! {
                        __deser::__derive::FieldsSer(
                            __deser::__derive::Vec::from([(#name, #content)]))
                            .into_emit(__state)
                    },
                    false => quote! {
                        __deser::__derive::EntrySer::new(#tag_handle, #content)
                            .into_emit(__state)
                    },
                }
            }
            Repr::Internal => match &info.content {
                Content::Unit => quote! {
                    __deser::__derive::FieldsSer(
                        __deser::__derive::Vec::from([(#tag, #tag_handle)]))
                        .into_emit(__state)
                },
                Content::Struct(_) => {
                    let fields = fields_ser(info, attrs, Some((tag, tag_handle)));
                    quote! { #fields.into_emit(__state) }
                }
                Content::Newtype(idx) => {
                    let inner = info.fields[*idx].ser_ref();
                    quote! {
                        __deser::__derive::TaggedNewtype::new(#tag, #tag_handle, #inner)
                            .into_emit(__state)
                    }
                }
                Content::Adapted(_) => match adapted_value(info).unwrap() {
                    (value, true) => quote! {
                        __deser::__derive::TaggedContent::new(#tag, #tag_handle, #value)
                            .into_emit(__state)
                    },
                    (value, false) => quote! {
                        __deser::__derive::TaggedNewtype::new(#tag, #tag_handle, #value)
                            .into_emit(__state)
                    },
                },
                Content::Tuple(_) => {
                    let content = content_handle(info, attrs);
                    quote! { __deser::__derive::TaggedContent::new(#tag, #tag_handle, #content)
                    .into_emit(__state) }
                }
            },
            Repr::Adjacent if is_unit => {
                let tag = name_tokens(attrs.tag.as_ref().ok_or_else(|| {
                    SpanError::new(input.span, "adjacent representation requires a tag")
                })?);
                quote! {
                    __deser::__derive::FieldsSer(
                        __deser::__derive::Vec::from([(#tag, #tag_handle)]))
                        .into_emit(__state)
                }
            }
            Repr::Adjacent => {
                let tag = name_tokens(attrs.tag.as_ref().ok_or_else(|| {
                    SpanError::new(input.span, "adjacent representation requires a tag")
                })?);
                let content = name_tokens(attrs.content.as_ref().ok_or_else(|| {
                    SpanError::new(input.span, "adjacent representation requires content")
                })?);
                let value = content_handle(info, attrs);
                quote! {
                    __deser::__derive::FieldsSer(__deser::__derive::Vec::from([
                        (#tag, #tag_handle),
                        (#content, #value),
                    ])).into_emit(__state)
                }
            }
            Repr::Untagged => match &info.content {
                Content::Unit => quote! { __deser::ser::Emit::Atom(__deser::Atom::Null) },
                Content::Newtype(idx) => {
                    let value = info.fields[*idx].ser_ref();
                    quote! { #value.serialize(__state)? }
                }
                Content::Adapted(_) => match adapted_value(info).unwrap() {
                    (value, true) => quote! {
                        __deser::ser::Emit::Forward(
                            __deser::ser::SerializeHandle::arena(#value, __state))
                    },
                    (value, false) => quote! { #value.serialize(__state)? },
                },
                Content::Tuple(_) => {
                    let fields = info.content_fields();
                    let handles = fields.iter().map(|field| field.ser_handle());
                    quote! {
                        __deser::__derive::SeqSer(__deser::__derive::Vec::from([#(#handles),*]))
                            .into_emit(__state)
                    }
                }
                Content::Struct(_) => {
                    let fields = fields_ser(info, attrs, None);
                    quote! { #fields.into_emit(__state) }
                }
            },
        };
        arms.push(quote! { #pat => #emit, });
    }

    // The number of entries of the maps of externally and adjacently tagged
    // variants is known; for other representations it depends on the content.
    let len_of = |info: &VariantInfo<'_>| match info.repr {
        Repr::External => Some(1usize),
        Repr::Adjacent if matches!(&info.content, Content::Unit) => Some(1),
        Repr::Adjacent => Some(2),
        _ => None,
    };
    let mut all_one = true;
    let mut all_none = true;
    for info in &infos {
        let len = len_of(info);
        all_one &= len == Some(1);
        all_none &= len.is_none();
    }
    let container_shape = if all_one {
        quote! { __deser::ContainerShape::with_len(1) }
    } else if all_none {
        quote! { __deser::ContainerShape::new() }
    } else {
        let mut shape_arms = Vec::new();
        for info in &infos {
            let pat = wildcard_pattern(info, ident);
            let shape = match len_of(info) {
                Some(len) => quote! { __deser::ContainerShape::with_len(#len) },
                None => quote! { __deser::ContainerShape::new() },
            };
            shape_arms.push(quote! { #pat => #shape, });
        }
        quote! { match *__value { #(#shape_arms)* } }
    };
    Ok(quote! {
        const _: () = {
            #[automatically_derived]
            impl #decl #ser_trait for #ident #ty_args #where_clause {
                fn describe(__value: &Self, __d: &mut dyn __deser::ser::Describe) {
                    match *__value {
                        #(#describe_arms)*
                    }
                }

                fn container_shape(__value: &Self) -> __deser::ContainerShape {
                    #container_shape
                }

                fn serialize<'__a>(__value: &'__a Self, __state: &mut __deser::State)
                    -> __deser::__derive::Result<__deser::ser::Emit<'__a>>
                {
                    __deser::__derive::Ok(match *__value {
                        #(#arms)*
                    })
                }
            }
        };
    })
}

/// An enum with only unit variants: names, atoms and a variant index.
fn unit_enum_serialize(
    input: &DeriveInput,
    attrs: &DeserAttrs,
    infos: &[VariantInfo<'_>],
) -> CodegenResult<TokenStream> {
    let ident = &input.ident;
    let ser_trait = ser_trait(attrs);
    let type_name = container_name(input, attrs);
    let mut names = Vec::new();
    let mut atoms = Vec::new();
    let mut index_arms = Vec::new();
    for (index, info) in infos.iter().enumerate() {
        names.push(info.name_str.clone());
        let atom = if info.attrs.skipped(AttrDirection::Serialize) {
            let variant = Literal::string(&unraw(&info.variant.ident.to_string()));
            quote! { __deser::__derive::UnitName::Skipped(#variant) }
        } else {
            // `UnitName` is a typed enum: a string name is `Str`, numeric and
            // boolean variant names have their own variants.
            variant_unit_name(&info.variant_name, info.variant.span)
        };
        atoms.push(atom);
        let var = &info.variant.ident;
        index_arms.push(quote! { #ident::#var => #index, });
    }
    Ok(quote! {
        const _: () = {
            const __VARIANTS: __deser::__derive::UnitVariants = __deser::__derive::UnitVariants {
                type_name: #type_name,
                names: &[#(#names),*],
                atoms: &[#(#atoms),*],
            };

            fn __index(__value: &#ident) -> usize {
                match *__value {
                    #(#index_arms)*
                }
            }

            #[automatically_derived]
            impl #ser_trait for #ident {
                #[inline]
                fn __private_begin<'__a>(__value: &'__a Self, __state: &mut __deser::State)
                    -> __deser::__derive::Result<__deser::__derive::Begin<'__a>>
                {
                    __deser::__derive::begin_unit(&__VARIANTS, __index(__value))
                }

                fn describe(__value: &Self, __d: &mut dyn __deser::ser::Describe) {
                    __deser::__derive::describe_unit(__d, &__VARIANTS, __index(__value))
                }

                fn serialize<'__a>(__value: &'__a Self, __state: &mut __deser::State)
                    -> __deser::__derive::Result<__deser::ser::Emit<'__a>>
                {
                    __deser::__derive::serialize_unit(&__VARIANTS, __index(__value))
                }
            }
        };
    })
}

/// Re-render a parsed `#[deser(...)]` attribute for a helper struct field.
fn deser_attr_tokens(attr: &Attribute) -> TokenStream {
    let items = attr.meta.iter().map(|item| {
        let name = &item.name;
        match item.value.as_ref() {
            Some(value) => quote! { #name = #value },
            None => quote! { #name },
        }
    });
    quote! { #[deser(#(#items),*)] }
}

/// Generics of a helper struct for a variant: only parameters mentioned in
/// its field types are kept, with field-aware predicates from `generics`.
fn variant_helper_generics(
    input: &DeriveInput,
    generics: &GenericTokens,
    types: &[TokenStream],
    extra: &[TokenStream],
) -> (TokenStream, TokenStream, TokenStream) {
    let used = input
        .generics
        .params
        .iter()
        .filter(|param| {
            let name = match param {
                GenericParam::Lifetime(l) => l.to_string(),
                GenericParam::Type { ident, .. } | GenericParam::Const { ident, .. } => {
                    ident.to_string()
                }
            };
            types
                .iter()
                .chain(extra.iter())
                .any(|ty| contains_ident(ty, &name))
        })
        .collect::<Vec<_>>();
    let mut decl_params = Vec::new();
    let mut args = Vec::new();
    for param in &used {
        match param {
            GenericParam::Lifetime(l) => {
                let lt = lifetime_tokens(l);
                decl_params.push(lt.clone());
                args.push(lt);
            }
            GenericParam::Type { ident, bounds } => {
                let bounds = bounds.iter().map(type_tokens).collect::<Vec<_>>();
                decl_params.push(if bounds.is_empty() {
                    quote! { #ident }
                } else {
                    quote! { #ident : #(#bounds)+* }
                });
                args.push(quote! { #ident });
            }
            GenericParam::Const { ident, ty } => {
                let ty = type_tokens(ty);
                decl_params.push(quote! { const #ident : #ty });
                args.push(quote! { #ident });
            }
        }
    }
    let predicates = generics
        .where_preds
        .iter()
        .filter(|pred| {
            // The helper derive declares its own `'de`.
            !contains_ident(pred, "de")
                && used.iter().any(|param| {
                    let name = match param {
                        GenericParam::Lifetime(l) => l.to_string(),
                        GenericParam::Type { ident, .. } | GenericParam::Const { ident, .. } => {
                            ident.to_string()
                        }
                    };
                    contains_ident(pred, &name)
                })
        })
        .cloned()
        .collect::<Vec<_>>();
    (
        if decl_params.is_empty() {
            TokenStream::new()
        } else {
            quote! { < #(#decl_params),* > }
        },
        if args.is_empty() {
            TokenStream::new()
        } else {
            quote! { < #(#args),* > }
        },
        if predicates.is_empty() {
            TokenStream::new()
        } else {
            quote! { where #(#predicates),* }
        },
    )
}

/// Default expression for a skipped field, using the attribute's original
/// tokens (string defaults are rewritten to `Into::into("...")`).
fn de_skipped_value(
    ty: &Type,
    field_attrs: &DeserAttrs,
    container: Option<&DeserAttrs>,
    ident: &Ident,
) -> TokenStream {
    let ty_tokens = type_tokens(ty);
    let expr = match field_attrs.default.as_ref() {
        Some(TypeDefault::Explicit(expr)) => field_attrs
            .default_tokens
            .clone()
            .unwrap_or_else(|| expr_tokens(expr)),
        Some(TypeDefault::Verbatim(tokens)) => tokens.clone(),
        Some(TypeDefault::Implicit) | None => {
            if let Some(container) = container {
                if let Some(default) = container.default.as_ref() {
                    let expr = match default {
                        TypeDefault::Explicit(expr) => container
                            .default_tokens
                            .clone()
                            .unwrap_or_else(|| expr_tokens(expr)),
                        TypeDefault::Verbatim(tokens) => tokens.clone(),
                        TypeDefault::Implicit => TokenStream::new(),
                    };
                    if !expr.is_empty() {
                        return quote! { (#expr).#ident };
                    }
                }
            }
            quote! { < #ty_tokens as __deser::__derive::Default>::default() }
        }
    };
    expr
}

/// Deserialize a data-carrying enum.
pub fn derive_deserialize(
    input: &DeriveInput,
    attrs: &DeserAttrs,
    variants: &[Variant],
) -> CodegenResult<TokenStream> {
    let plan = collect_variants(input, attrs, variants, Direction::Deserialize)?;
    let repr = plan.repr;
    let mut infos = plan.variants;
    if let Some(info) = infos.iter().find(|i| i.attrs.other) {
        if infos.iter().filter(|i| i.attrs.other).count() > 1 {
            return Err(SpanError::new(
                info.variant.span,
                "only one variant can be marked as other",
            ));
        }
    }
    // Variants skipped for deserialization are unknown tags; they generate
    // no builder and contribute no field bounds.
    infos.retain(|info| !is_skipped(&info.attrs, Direction::Deserialize));
    if is_unit_enum(&infos) {
        return unit_enum_deserialize(input, attrs, &infos);
    }
    let ident = &input.ident;
    let generics = generics_tokens_for(input, Direction::Deserialize, attrs);
    let (decl, ty_args) = (&generics.decl, &generics.ty_args);
    // `generics_tokens_for` sees a variant adapter as if it were attached to
    // each field.  Replace those per-field predicates with the one predicate
    // for the tuple the adapter actually receives.
    let mut where_preds = generics.where_preds.clone();
    // A parameter used only by variants skipped for deserialization needs no
    // `Deserialize` bound.
    let active_ty_names = input
        .generics
        .params
        .iter()
        .filter_map(|param| match param {
            GenericParam::Type { ident, .. } => Some(ident.to_string()),
            _ => None,
        })
        .filter(|name| {
            infos.iter().any(|info| {
                info.fields
                    .iter()
                    .any(|field| field.ty().idents().iter().any(|i| i.to_string() == *name))
            })
        })
        .collect::<Vec<_>>();
    for param in &input.generics.params {
        if let GenericParam::Type { ident, .. } = param {
            if !active_ty_names.contains(&ident.to_string()) {
                let inferred = quote! { #ident : __deser::Deserialize<'de> };
                where_preds.retain(|pred| pred.to_string() != inferred.to_string());
                // The type is still stored in a skipped variant, so the
                // generated impl must be `Send`.
                where_preds.push(quote! { #ident : __deser::__derive::Send });
            }
        }
    }
    for info in &infos {
        let Some(adapter) = field_adapter(&info.attrs, Direction::Deserialize) else {
            continue;
        };
        let a = type_tokens(&adapter);
        let a_str = a.to_string();
        let types = info
            .fields
            .iter()
            .enumerate()
            .filter(|(idx, field)| {
                Some(*idx) != info.tag_field && !is_skipped(&field.attrs, Direction::Deserialize)
            })
            .map(|(_, field)| field.de_ty())
            .collect::<Vec<_>>();
        let bound_ty = if types.len() == 1 {
            types[0].clone()
        } else {
            quote! { (#(#types,)*) }
        };
        where_preds.retain(|pred| {
            let text = pred.to_string();
            !(text.starts_with(&a_str) && text.contains("Deserialize"))
        });
        where_preds.push(quote! { #a : __deser::Deserialize<'de, #bound_ty> });
    }
    // Skipped fields of generic types are filled with their default.
    if attrs.deserialize_bound.is_empty() && attrs.bound.is_empty() {
        for info in &infos {
            for field in &info.fields {
                if !is_skipped(&field.attrs, Direction::Deserialize) {
                    continue;
                }
                for param in &input.generics.params {
                    if let GenericParam::Type { ident, .. } = param {
                        if field.ty().idents().iter().any(|i| i == ident) {
                            let ty = type_tokens(field.ty());
                            where_preds.push(quote! { #ty : __deser::__derive::Default });
                        }
                    }
                }
            }
        }
    }

    let where_clause = if where_preds.is_empty() {
        TokenStream::new()
    } else {
        where_clause_tokens(&where_preds)
    };
    let de_trait = de_trait(attrs);
    let type_name = container_name(input, attrs);
    let mut lookup_arms = Vec::new();
    let mut names = Vec::new();
    let mut builders = Vec::new();
    let mut untagged_tries: Vec<Option<TokenStream>> = Vec::new();
    let mut candidates = Vec::new();
    let mut candidate_indexes = Vec::new();
    let mut helpers = Vec::new();
    let mut unit_arms = Vec::new();
    for info in &infos {
        let var = &info.variant.ident;
        let content_fields = info.content_fields();
        // Struct variants (and unit variants of internally tagged enums which
        // are maps) are deserialized through a helper struct that uses the
        // regular struct derive.
        let needs_helper = match &info.content {
            Content::Struct(_) => true,
            Content::Unit => repr == Repr::Internal && !info.other && !info.untagged,
            _ => false,
        };
        let mut helper_ty = TokenStream::new();
        if needs_helper {
            let var_name = var.to_string();
            let name = unraw(&var_name);
            let helper_ident = Ident::new(&format!("__Variant{}", name), Span::call_site());
            let de_types = content_fields
                .iter()
                .map(|field| field.de_ty())
                .collect::<Vec<_>>();
            let (helper_decl, helper_args, helper_where) =
                variant_helper_generics(input, &generics, &de_types, &[]);
            let helper_fields = content_fields.iter().map(|field| {
                let attrs = field
                    .field
                    .attrs
                    .iter()
                    .filter(|attr| attr.path == "deser")
                    .map(deser_attr_tokens)
                    .collect::<Vec<_>>();
                let name = field.field.ident.as_ref().unwrap();
                let ty = type_tokens(field.ty());
                quote! { #(#attrs)* #name: #ty, }
            });
            let rename = &info.name_str;
            let variant_style = rename_all_direction(&info.attrs, Direction::Deserialize)
                .map(|style| style.as_str());
            let rename_all = variant_style.map(|style| quote! { #[deser(rename_all = #style)] });
            // A variant's own `rename_all` overrides the container's
            // `rename_all_fields`; otherwise the helper struct must carry it.
            let rename_all_fields = if variant_style.is_none() {
                attrs
                    .rename_all_fields_de
                    .as_deref()
                    .map(|style| quote! { #[deser(rename_all_fields = #style)] })
            } else {
                None
            };
            let deny = if attrs.deny_unknown_fields || info.attrs.deny_unknown_fields {
                Some(quote! { #[deser(deny_unknown_fields)] })
            } else {
                None
            };
            // A custom bound on the container replaces the inferred ones;
            // pass the predicates relevant to the helper and make its type
            // parameters `Send` (required by `Deserialize`/`UpdateFields`).
            let custom = if !attrs.deserialize_bound.is_empty() {
                &attrs.deserialize_bound
            } else if !attrs.bound.is_empty() {
                &attrs.bound
            } else {
                &info.attrs.deserialize_bound
            };
            let custom = if custom.is_empty() {
                &info.attrs.bound
            } else {
                custom
            };
            let helper_bound = if custom.is_empty() {
                TokenStream::new()
            } else {
                let lifetimes = lifetime_names(Some(&input.generics));
                let used_names = input
                    .generics
                    .params
                    .iter()
                    .filter(|param| {
                        let name = match param {
                            GenericParam::Lifetime(l) => l.to_string(),
                            GenericParam::Type { ident, .. }
                            | GenericParam::Const { ident, .. } => ident.to_string(),
                        };
                        de_types.iter().any(|ty| contains_ident(ty, &name))
                    })
                    .map(|param| match param {
                        GenericParam::Lifetime(l) => l.to_string(),
                        GenericParam::Type { ident, .. } | GenericParam::Const { ident, .. } => {
                            ident.to_string()
                        }
                    })
                    .collect::<Vec<_>>();
                let mut preds = custom
                    .iter()
                    .map(|pred| where_predicate_tokens_with(pred, &lifetimes))
                    .filter(|pred| {
                        // Drop predicates mentioning parameters the helper
                        // does not carry (e.g. `V` on a variant without `V`).
                        input.generics.params.iter().all(|param| {
                            let name = match param {
                                GenericParam::Lifetime(l) => l.to_string(),
                                GenericParam::Type { ident, .. }
                                | GenericParam::Const { ident, .. } => ident.to_string(),
                            };
                            used_names.contains(&name) || !contains_ident(pred, &name)
                        })
                    })
                    .collect::<Vec<_>>();
                // `Deserialize<'de, T: Send>` requires each field's type to be
                // Send, not merely the type parameters that appear in it.
                for ty in &de_types {
                    preds.push(quote! { #ty : __deser::__derive::Send });
                }
                quote! { #[deser(deserialize_bound(#(#preds),*))] }
            };
            helpers.push(quote! {
                #[derive(__deser::Deserialize)]
                #[deser(rename = #rename)]
                #rename_all
                #rename_all_fields
                #deny
                #helper_bound
                struct #helper_ident #helper_decl #helper_where {
                    #(#helper_fields)*
                }
            });
            helper_ty = quote! { #helper_ident #helper_args };
        }

        // Values of every field of the variant.  The content bindings (or
        // the helper struct) fill the active fields, `__tag` fills a tag
        // field and skipped tuple fields get their defaults.
        let mut values = vec![TokenStream::new(); info.fields.len()];
        let mut destructure = None;
        let (content_ty, content_pattern) = match &info.content {
            Content::Adapted(idxs) => {
                let a = type_tokens(info.adapted.as_ref().unwrap());
                let types = idxs
                    .iter()
                    .map(|idx| type_tokens(info.fields[*idx].ty()))
                    .collect::<Vec<_>>();
                let adapted_ty = if types.len() == 1 {
                    types[0].clone()
                } else {
                    quote! { (#(#types,)*) }
                };
                let ty = quote! { __deser::adapters::As<#adapted_ty, #a> };
                match idxs[..] {
                    [] => (ty, quote! { _ }),
                    [idx] => {
                        values[idx] = quote! { __content.into_inner() };
                        (ty, quote! { __content })
                    }
                    _ => {
                        let bindings = idxs
                            .iter()
                            .map(|idx| &info.fields[*idx].binding)
                            .collect::<Vec<_>>();
                        for (pos, &idx) in idxs.iter().enumerate() {
                            let binding = bindings[pos];
                            values[idx] = quote! { #binding };
                        }
                        destructure = Some(quote! {
                            let (#(#bindings,)*) = __content.into_inner();
                        });
                        (ty, quote! { __content })
                    }
                }
            }
            Content::Unit if needs_helper => {
                // fields of unit variants are `()` (see `collect_variants`)
                for (idx, field) in info.fields.iter().enumerate() {
                    if !is_skipped(&field.attrs, Direction::Deserialize) {
                        values[idx] = quote! { () };
                    }
                }
                (helper_ty.clone(), quote! { _ })
            }
            Content::Unit if info.other => {
                (quote! { __deser::__derive::IgnoredContent }, quote! { _ })
            }
            Content::Unit => (quote! { () }, quote! { _ }),
            Content::Newtype(idx) => {
                values[*idx] = info.fields[*idx].unwrap(quote! { __content });
                (info.fields[*idx].de_ty(), quote! { __content })
            }
            Content::Tuple(idxs) => {
                let types = idxs.iter().map(|idx| info.fields[*idx].de_ty());
                let bindings = idxs
                    .iter()
                    .map(|idx| &info.fields[*idx].binding)
                    .collect::<Vec<_>>();
                for (pos, &idx) in idxs.iter().enumerate() {
                    let binding = &bindings[pos];
                    values[idx] = info.fields[idx].unwrap(quote! { #binding });
                }
                (quote! { (#(#types,)*) }, quote! { (#(#bindings,)*) })
            }
            Content::Struct(idxs) => {
                for &idx in idxs {
                    let name = info.fields[idx].field.ident.as_ref().unwrap();
                    values[idx] = quote! { __content.#name };
                }
                (helper_ty.clone(), quote! { __content })
            }
        };

        // Skipped tuple fields (and all skipped fields of variants with
        // adapters) are filled in with their default.
        if info.shape == Shape::Tuple || matches!(&info.content, Content::Adapted(_)) {
            for (idx, field) in info.fields.iter().enumerate() {
                if is_skipped(&field.attrs, Direction::Deserialize) {
                    let dummy = Ident::new("__unused", field.field.span);
                    values[idx] = de_skipped_value(field.ty(), &field.attrs, Some(attrs), &dummy);
                }
            }
        }
        // The tag field is filled from `__tag` rather than the content.
        if let Some(tag_index) = info.tag_field {
            values[tag_index] = info.fields[tag_index].unwrap(quote! { __tag });
        }
        let inner_construct = match info.shape {
            Shape::Unit => quote! { #ident::#var },
            Shape::Tuple => quote! { #ident::#var(#(#values),*) },
            Shape::Named => {
                let names = info
                    .fields
                    .iter()
                    .map(|field| field.field.ident.as_ref().unwrap())
                    .collect::<Vec<_>>();
                quote! { #ident::#var { #(#names: #values),* } }
            }
        };
        let construct = match destructure {
            Some(destructure) => quote! { { #destructure #inner_construct } },
            None => inner_construct,
        };
        let content_arg = quote! { #content_pattern: #content_ty };
        let builder = match info.tag_field() {
            Some(field) => {
                let tag_ty = field.de_ty();
                untagged_tries.push(None);
                quote! {
                    __deser::__derive::OtherVariant::<#tag_ty, #content_ty, #ident #ty_args>::arena(
                        |__tag: #tag_ty, #content_arg| #construct, __state)
                }
            }
            None if info.other && matches!(&info.content, Content::Unit) => {
                untagged_tries.push(None);
                quote! {
                    __deser::__derive::IgnoredVariant::<#ident #ty_args>::arena(
                        || #construct, __state)
                }
            }
            None => {
                untagged_tries.push(Some(quote! {
                    __try.variant::<#content_ty>(|#content_arg| #construct)
                }));
                quote! {
                    __deser::__derive::ValueVariant::<#content_ty, #ident #ty_args>::arena(
                        |#content_arg| #construct, __state)
                }
            }
        };
        builders.push(builder.clone());
        if info.other || info.untagged {
            continue;
        }
        let result = quote! { __deser::__derive::Some(#builder) };
        lookup_arms.extend(tag_arms(&info.names, &result));
        if repr == Repr::External && matches!(&info.content, Content::Unit) {
            let result = quote! { __deser::__derive::Some(#construct) };
            unit_arms.extend(tag_arms(&info.names, &result));
        }
        names.push(info.name_str.clone());
    }

    // Builder functions return `ArenaVariant<'__a, ..>`, so they carry the
    // additional `'__a` lifetime (and the bounds on it) like deser-derive's
    // `builder_generics`.
    let helper = generics.helper();
    let builder_decl = &helper.decl;
    // `ArenaVariant<'__a, 'de, E>` requires that the borrowed data outlive
    // the arena slot.
    let mut builder_preds = vec![quote! { 'de : '__a }];
    builder_preds.extend(
        helper
            .where_preds
            .iter()
            .filter(|pred| pred.to_string().contains("'__a"))
            .cloned(),
    );
    builder_preds.extend(where_preds.clone());
    let builder_where = where_clause_tokens(&builder_preds);
    // Lifetimes are inferred at the call site; only type and const parameters
    // go into the turbofish.
    let turbofish = {
        let args = input
            .generics
            .params
            .iter()
            .filter_map(|param| match param {
                GenericParam::Type { ident, .. } | GenericParam::Const { ident, .. } => {
                    Some(quote! { #ident })
                }
                GenericParam::Lifetime(_) => None,
            })
            .collect::<Vec<_>>();
        if args.is_empty() {
            TokenStream::new()
        } else {
            quote! { ::<#(#args),*> }
        }
    };
    // A function for a special variant (`other` or `default`).
    let special_variant = |fn_name: &str, predicate: fn(&VariantInfo<'_>) -> bool| {
        let fn_ident = Ident::new(fn_name, Span::call_site());
        let found = infos
            .iter()
            .enumerate()
            .find(|(_, info)| predicate(info))
            .map(|(idx, _)| builders[idx].clone());
        match found {
            Some(builder) => (
                quote! {
                    #[allow(clippy::type_complexity, clippy::multiple_bound_locations)]
                    fn #fn_ident #builder_decl(__state: &mut __deser::State)
                        -> __deser::__derive::ArenaVariant<'__a, 'de, #ident #ty_args> #builder_where
                    {
                        #builder
                    }
                },
                quote! {
                    __deser::__derive::Some(
                        #fn_ident #turbofish as __deser::__derive::VariantMaker<'_, 'de, #ident #ty_args>)
                },
            ),
            None => (TokenStream::new(), quote! { __deser::__derive::None }),
        }
    };
    let (other_fn, other) = special_variant("__other", |info| info.other);
    let (default_fn, default) = special_variant("__default", |info| info.default);

    let tag_key = |name: &Option<Name>| match name {
        Some(name) => {
            let name = name_tokens(name);
            let aliases = attrs.tag_alias.iter().map(name_tokens).collect::<Vec<_>>();
            quote! {
                __deser::__derive::EnumKey {
                    name: #name,
                    aliases: &[#(#aliases),*],
                }
            }
        }
        None => TokenStream::new(),
    };
    let content_key = match attrs.content.as_ref() {
        Some(name) => {
            let name = name_tokens(name);
            let aliases = attrs
                .content_alias
                .iter()
                .map(name_tokens)
                .collect::<Vec<_>>();
            quote! {
                __deser::__derive::EnumKey {
                    name: #name,
                    aliases: &[#(#aliases),*],
                }
            }
        }
        None => TokenStream::new(),
    };

    let variants_table = quote! {
        __deser::__derive::Variants {
            lookup: __lookup #turbofish,
            other: #other,
            default: #default,
            names: __deser::__derive::VariantNames::Static(&[#(#names),*]),
        }
    };
    let table_support = quote! {
        #[allow(clippy::type_complexity, clippy::multiple_bound_locations)]
        fn __lookup #builder_decl(
            __tag: __deser::__derive::Tag<'_>,
            __state: &mut __deser::State,
        ) -> __deser::__derive::Option<
            __deser::__derive::ArenaVariant<'__a, 'de, #ident #ty_args>
        > #builder_where
        {
            let _ = __state;
            match __tag {
                #(#lookup_arms)*
                _ => __deser::__derive::None,
            }
        }

        #other_fn
        #default_fn
    };
    let tag_key_tokens = tag_key(&attrs.tag);
    let deny = attrs.deny_unknown_fields;
    let unit_fn = quote! {
        #[allow(clippy::multiple_bound_locations)]
        fn __unit #decl(
            __tag: __deser::__derive::Tag<'_>,
        ) -> __deser::__derive::Option<#ident #ty_args> #where_clause {
            match __tag {
                #(#unit_arms)*
                _ => __deser::__derive::None,
            }
        }
    };
    let (support, handle) = match repr {
        Repr::External => (
            quote! { #table_support #unit_fn },
            quote! {
                __deser::__derive::ExternallyTaggedSink::handle(
                    __slot, #type_name, #variants_table, __unit #turbofish, __state)
            },
        ),
        Repr::Internal => (
            table_support,
            quote! {
                __deser::__derive::InternallyTaggedSink::handle(
                    __slot, #tag_key_tokens, #type_name, #variants_table, __state)
            },
        ),
        Repr::Adjacent => (
            table_support,
            quote! {
                __deser::__derive::AdjacentlyTaggedSink::handle(
                    __slot, #tag_key_tokens, #content_key, #type_name, #variants_table,
                    #deny, __state)
            },
        ),
        Repr::Untagged => (
            TokenStream::new(),
            quote! {
                __deser::__derive::untagged_handle(
                    __slot, #type_name, __candidate #turbofish, __state)
            },
        ),
    };
    for (idx, info) in infos.iter().enumerate() {
        if info.untagged {
            candidate_indexes.push(candidates.len());
            candidates.push(
                untagged_tries[idx]
                    .as_ref()
                    .ok_or_else(|| {
                        SpanError::new(
                            info.variant.span,
                            "untagged variant cannot be `other` or carry a tag",
                        )
                    })?
                    .clone(),
            );
        }
    }
    let candidate_support = if candidates.is_empty() {
        TokenStream::new()
    } else {
        quote! {
            #[allow(clippy::type_complexity, clippy::multiple_bound_locations)]
            fn __candidate #decl(
                __index: usize,
                __try: &mut __deser::__derive::UntaggedTry<'_, 'de, #ident #ty_args>,
            ) -> bool #where_clause {
                match __index {
                    #(#candidate_indexes => #candidates,)*
                    _ => return false,
                }
                true
            }
        }
    };
    let (support, handle) = if repr != Repr::Untagged && !candidates.is_empty() {
        let mut slot_params = vec![quote! { '__s }];
        slot_params.extend(generics.decl_original.iter().cloned());
        let slot_decl = quote! { < #(#slot_params),* > };
        (
            quote! {
                #support

                #[allow(clippy::type_complexity, clippy::multiple_bound_locations)]
                fn __tagged #slot_decl(
                    __slot: &'__s mut __deser::__derive::Option<#ident #ty_args>,
                    __state: &mut __deser::State,
                ) -> __deser::de::SinkHandle<'__s, 'de> #where_clause {
                    #handle
                }
            },
            quote! {
                __deser::__derive::untagged_fallback(
                    __slot, __TYPE_NAME, __tagged #turbofish,
                    __candidate #turbofish, __state)
            },
        )
    } else {
        (support, handle)
    };
    let atom_support = if repr == Repr::Untagged {
        quote! {
            #[inline]
            fn __private_atom_into(
                __slot: &mut __deser::__derive::Option<Self>,
                __atom: __deser::Atom,
                __state: &mut __deser::State,
            ) -> __deser::__derive::Result<()> {
                __deser::__derive::untagged_atom(
                    __slot, __TYPE_NAME, __candidate #turbofish, __atom, __state)
            }

            #[inline]
            fn __private_borrowed_atom_into(
                __slot: &mut __deser::__derive::Option<Self>,
                __atom: __deser::Atom<'de>,
                __state: &mut __deser::State,
            ) -> __deser::__derive::Result<()> {
                __deser::__derive::untagged_borrowed_atom(
                    __slot, __TYPE_NAME, __candidate #turbofish, __atom, __state)
            }
        }
    } else {
        TokenStream::new()
    };

    Ok(quote! {
        const _: () = {
            #(#helpers)*

            const __TYPE_NAME: &__deser::__derive::str = #type_name;

            #support

            #candidate_support

            #[automatically_derived]
            impl #decl #de_trait for #ident #ty_args #where_clause {
                fn deserialize_into<'__out>(
                    __slot: &'__out mut __deser::__derive::Option<Self>,
                    __state: &mut __deser::State,
                ) -> __deser::de::SinkHandle<'__out, 'de>
                {
                    #handle
                }

                fn expecting() -> __deser::__derive::StrCow<'static> {
                    __deser::__derive::StrCow::Borrowed(__TYPE_NAME)
                }

                #atom_support
            }
        };
    })
}

/// An enum with only unit variants.
fn unit_enum_deserialize(
    input: &DeriveInput,
    attrs: &DeserAttrs,
    infos: &[VariantInfo<'_>],
) -> CodegenResult<TokenStream> {
    let ident = &input.ident;
    let de_trait = de_trait(attrs);
    let type_name = expecting_name(input, attrs);
    let mut matcher = Vec::new();
    let mut names = Vec::new();
    let mut variant_arms = Vec::new();
    let mut other_count = 0;
    let mut other_index = None;
    for (index, info) in infos.iter().enumerate() {
        if info.attrs.other {
            other_count += 1;
            other_index = Some(index);
        }
        if info.attrs.skip_deserializing {
            continue;
        }
        names.push(info.name_str.clone());
        let result = quote! { __deser::__derive::Some(#index) };
        matcher.extend(tag_arms(&info.names, &result));
        variant_arms.push((index, info.variant.ident.clone()));
    }
    if other_count > 1 {
        return Err(SpanError::new(
            infos.iter().find(|i| i.attrs.other).unwrap().variant.span,
            "only one variant can be marked as other",
        ));
    }
    let other = match (other_count, other_index) {
        (1, Some(index)) => quote! { __deser::__derive::Some(#index) },
        _ => quote! { __deser::__derive::None },
    };
    let variant = match variant_arms.split_last() {
        Some(((_, last), rest)) => {
            let arms = rest
                .iter()
                .map(|(index, variant)| quote! { #index => #ident::#variant, });
            let last = last.clone();
            quote! {
                match __index {
                    #(#arms)*
                    _ => #ident::#last,
                }
            }
        }
        None => quote! { __deser::__derive::unreachable!() },
    };
    Ok(quote! {
        const _: () = {
            fn __lookup(__tag: __deser::__derive::Tag<'_>) -> __deser::__derive::Option<usize> {
                match __tag {
                    #(#matcher)*
                    _ => __deser::__derive::None,
                }
            }

            const __UNIT: __deser::__derive::UnitEnum = __deser::__derive::UnitEnum {
                lookup: __lookup,
                names: &[#(#names),*],
                expecting: #type_name,
                other: #other,
            };

            fn __set_slot(__slot: &mut __deser::__derive::Option<#ident>, __index: usize) {
                *__slot = __deser::__derive::Some(#variant);
            }

            fn __set_value(__value: &mut #ident, __index: usize) {
                *__value = #variant;
            }

            #[automatically_derived]
            impl<'de> #de_trait for #ident {
                fn deserialize_into<'__out>(
                    __slot: &'__out mut __deser::__derive::Option<Self>,
                    __state: &mut __deser::State,
                ) -> __deser::de::SinkHandle<'__out, 'de> {
                    __deser::__derive::unit_enum_sink(__slot, __set_slot, &__UNIT, __state)
                }

                fn expecting() -> __deser::__derive::StrCow<'static> {
                    __deser::__derive::StrCow::Borrowed(#type_name)
                }

                fn deserialize_update<'__out>(
                    __value: &'__out mut Self,
                    __state: &mut __deser::State,
                ) -> __deser::de::SinkHandle<'__out, 'de> {
                    __deser::__derive::unit_enum_sink(__value, __set_value, &__UNIT, __state)
                }

                #[inline]
                fn __private_atom_into(
                    __slot: &mut __deser::__derive::Option<Self>,
                    __atom: __deser::Atom,
                    __state: &mut __deser::State,
                ) -> __deser::__derive::Result<()> {
                    let _ = __state;
                    __deser::__derive::unit_enum_atom_into(__slot, __set_slot, __atom, &__UNIT)
                }
            }
        };
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use winnow_syn::derive::derive_input;

    fn derive(src: &str, ser: bool) -> TokenStream {
        let input = derive_input(src.parse().unwrap()).unwrap();
        let attrs = container_attrs(&input.attrs, input.span).unwrap();
        let winnow_syn::derive::Data::Enum(variants) = &input.data else {
            panic!()
        };
        if ser {
            derive_serialize(&input, &attrs, variants).unwrap()
        } else {
            derive_deserialize(&input, &attrs, variants).unwrap()
        }
    }

    #[test]
    fn untagged_other_variant_is_a_diagnostic() {
        let input = derive_input(
            r#"#[deser(untagged)] enum E { A(u32), #[deser(other)] Unknown }"#
                .parse()
                .unwrap(),
        )
        .unwrap();
        let attrs = container_attrs(&input.attrs, input.span).unwrap();
        let winnow_syn::derive::Data::Enum(variants) = &input.data else {
            panic!()
        };
        let err = derive_deserialize(&input, &attrs, variants).unwrap_err();
        assert!(
            err.expected.contains("untagged variant cannot be `other`"),
            "{}",
            err.expected
        );
    }

    #[test]
    fn external_enum_serialize() {
        let tokens = derive(
            "enum Message { Unit, Newtype(u8), Point { x: u8, y: u8 } }",
            true,
        )
        .to_string();
        assert!(tokens.contains("__deser :: Serialize for Message"));
        assert!(tokens.contains("__deser :: __derive :: FieldsSer"));
        assert!(tokens.contains("\"Newtype\""));
        assert!(tokens.contains("\"x\""));
    }

    #[test]
    fn adjacent_enum_serialize() {
        let tokens = derive(
            r#"#[deser(tag = "kind", content = "data")]
               enum E { A, B(u8) }"#,
            true,
        )
        .to_string();
        assert!(tokens.contains("\"kind\""));
        assert!(tokens.contains("\"data\""));
        assert!(tokens.contains("FieldsSer"));
    }

    #[test]
    fn internal_enum_serialize() {
        let tokens =
            derive("#[deser(tag = \"t\")] enum E { A { x: u8 }, B(u8) }", true).to_string();
        assert!(tokens.contains("\"t\""));
        assert!(tokens.contains("__deser :: __derive :: TaggedNewtype"));
    }

    #[test]
    fn untagged_enum_serialize() {
        let tokens =
            derive("#[deser(untagged)] enum E { A(u8), B { x: u8 }, C }", true).to_string();
        assert!(tokens.contains("__deser :: Atom :: Null"));
        // A single unnamed field serializes as its value directly, via
        // `SerializeRef::serialize`, and struct variants emit their fields.
        assert!(tokens.contains("serialize"));
        assert!(tokens.contains("FlatFieldsSer") || tokens.contains("FieldsSer"));
    }

    #[test]
    fn enum_deserialize_representations() {
        let unit = derive("enum E { A, B }", false).to_string();
        assert!(unit.contains("__deser :: __derive :: UnitEnum"));
        let external = derive("enum E { A, B(u8) }", false).to_string();
        assert!(external.contains("ExternallyTaggedSink :: handle"));
        let adjacent = derive(
            "#[deser(tag = \"t\", content = \"c\")] enum E { A { x: u8 }, B(u8) }",
            false,
        )
        .to_string();
        assert!(adjacent.contains("AdjacentlyTaggedSink :: handle"));
        let untagged = derive("#[deser(untagged)] enum E { A(u8), B }", false).to_string();
        assert!(untagged.contains("untagged_handle"));
        assert!(untagged.contains("__candidate"));
    }

    #[test]
    fn other_variant() {
        let tokens = derive(
            "#[deser(tag = \"t\")] enum E { A { x: u8 }, #[deser(other)] Other(#[deser(tag)] String, u8) }",
            false,
        )
        .to_string();
        assert!(tokens.contains("__other"));
        // The `other` variant builder is emitted by `__other`; the exact
        // runtime helper used depends on the variant's content shape.
        assert!(tokens.contains("arena"));
    }

    #[test]
    fn repr_discriminants() {
        let tokens = derive("#[deser(repr)] enum E { A = 1, B = 2 }", true).to_string();
        assert!(tokens.contains("__deser :: __derive :: UnitVariants"));
    }

    #[test]
    fn error_on_multiple_other() {
        let input = derive_input(
            "#[deser(tag = \"t\")] enum E { #[deser(other)] A, #[deser(other)] B(u8) }"
                .parse()
                .unwrap(),
        )
        .unwrap();
        let attrs = container_attrs(&input.attrs, input.span).unwrap();
        let winnow_syn::derive::Data::Enum(variants) = &input.data else {
            panic!()
        };
        let err = derive_deserialize(&input, &attrs, variants).unwrap_err();
        assert_eq!(err.expected, "only one variant can be marked as other");
    }
}
