//! WP9 — emission of `Deserialize` (and `DerivedDeserialize`) impls.

use crate::codegen::*;
use crate::derive::{Data, DeriveInput, Field, Fields};
use crate::deser_attrs::{DeserAttrs, TypeDefault};
use crate::generics::{GenericParam, Generics};
use crate::ty::Type;
use crate::*;
use quote::{quote, quote_spanned};

/// Type arguments for a helper type built with `GenericTokens::helper()`.
///
/// The helper declaration prepends `'__a` and, for `Deserialize`, `'de` to the
/// original parameters.  `GenericTokens::helper()` currently keeps the base
/// `ty_args` (only the original parameters), so spelling them at the use site
/// would omit both lifetimes.  Derive the full arguments from the input.
fn helper_ty_args(g: &Generics) -> TokenStream {
    let args = g.params.iter().map(|param| match param {
        GenericParam::Lifetime(l) => lifetime_tokens(l),
        GenericParam::Type { ident, .. } | GenericParam::Const { ident, .. } => quote! { #ident },
    });
    quote! { <'__a, 'de, #(#args),*> }
}

/// The expression for a default, using the attribute's original tokens when
/// available (string defaults are rewritten to `Into::into("...")`).
fn default_expr(
    default: Option<&TypeDefault>,
    tokens: Option<&TokenStream>,
) -> Option<TokenStream> {
    match default {
        Some(TypeDefault::Explicit(expr)) => {
            Some(tokens.cloned().unwrap_or_else(|| expr_tokens(expr)))
        }
        Some(TypeDefault::Verbatim(tokens)) => Some(tokens.clone()),
        Some(TypeDefault::Implicit) | None => None,
    }
}

/// Like `codegen::skipped_value`, but uses the attribute's original tokens so
/// a string default becomes `Into::into("...")` rather than a bare `&str`.
fn de_skipped_value(
    ty: &Type,
    field_attrs: &DeserAttrs,
    container: Option<&DeserAttrs>,
    ident: &Ident,
    container_ty: Option<&Ident>,
) -> TokenStream {
    let ty_tokens = type_tokens(ty);
    if let Some(expr) = default_expr(
        field_attrs.default.as_ref(),
        field_attrs.default_tokens.as_ref(),
    ) {
        return expr;
    }
    if field_attrs.default.is_some() {
        return quote! { < #ty_tokens as __deser::__derive::Default>::default() };
    }
    if let Some(container) = container {
        if let Some(default) = container.default.as_ref() {
            if let Some(expr) = default_expr(Some(default), container.default_tokens.as_ref()) {
                return quote! { (#expr).#ident };
            }
            if let Some(container_ty) = container_ty {
                return quote! {
                    < #container_ty as __deser::__derive::Default>::default().#ident
                };
            }
            return quote! { < #ty_tokens as __deser::__derive::Default>::default() };
        }
    }
    quote! { < #ty_tokens as __deser::__derive::Default>::default() }
}

/// Drop the bounds inferred from fields when the source supplies its own
/// (`bound()`/`deserialize_bound()`) or forwards to a container adapter.
fn strip_inferred_de_bounds(g: &mut GenericTokens, input: &DeriveInput) {
    for param in &input.generics.params {
        if let GenericParam::Type { ident, .. } = param {
            let inferred = quote! { #ident : __deser::Deserialize<'de> };
            g.where_preds
                .retain(|pred| pred.to_string() != inferred.to_string());
        }
    }
}

fn de_generics(input: &DeriveInput, attrs: &DeserAttrs) -> GenericTokens {
    let mut g = generics_tokens_for(input, Direction::Deserialize, attrs);
    if attrs.deserialize_bound_present || attrs.bound_present {
        strip_inferred_de_bounds(&mut g, input);
    }
    g
}

/// Whether a field collects the values of a repeated key in a multimap.
fn field_collects(ty: &Type, adapter: Option<&Type>) -> TokenStream {
    let t = type_tokens(ty);
    match adapter {
        Some(adapter) => {
            let a = type_tokens(adapter);
            let span = a.span();
            quote_spanned! { span=>
                < #a as __deser::Deserialize<'de, #t> >::__private_collects()
            }
        }
        None => quote! { < #t as __deser::Deserialize<'de> >::__private_collects() },
    }
}

/// Whether a field wants its input as a raw value.
fn field_raw(ty: &Type, adapter: Option<&Type>) -> TokenStream {
    let t = type_tokens(ty);
    match adapter {
        Some(adapter) => {
            let a = type_tokens(adapter);
            let span = a.span();
            quote_spanned! { span=> < #a as __deser::Deserialize<'de, #t> >::__private_raw() }
        }
        None => quote! { < #t as __deser::Deserialize<'de> >::__private_raw() },
    }
}

/// The sink that adds a value to the collection in a field.
fn field_collect_into(ty: &Type, adapter: Option<&Type>, slot: TokenStream) -> TokenStream {
    let t = type_tokens(ty);
    match adapter {
        Some(adapter) => {
            let a = type_tokens(adapter);
            let span = a.span();
            quote_spanned! { span=>
                < #a as __deser::Deserialize<'de, #t> >::__private_collect_into(#slot, __state)
            }
        }
        None => quote! {
            < #t as __deser::Deserialize<'de> >::__private_collect_into(#slot, __state)
        },
    }
}

/// The sink that adds a value to a collection that is updated in place.
fn field_collect_update(
    ty: &Type,
    adapter: Option<&Type>,
    field: TokenStream,
    first: TokenStream,
) -> TokenStream {
    let t = type_tokens(ty);
    match adapter {
        Some(adapter) => {
            let a = type_tokens(adapter);
            let span = a.span();
            quote_spanned! { span=>
                < #a as __deser::Deserialize<'de, #t> >::__private_collect_update(
                    #field, #first, __state)
            }
        }
        None => quote! {
            < #t as __deser::Deserialize<'de> >::__private_collect_update(
                #field, #first, __state)
        },
    }
}

/// The value of a collection whose key is missing in a multimap.
fn field_collect_empty(ty: &Type, adapter: Option<&Type>) -> TokenStream {
    let t = type_tokens(ty);
    match adapter {
        Some(adapter) => {
            let a = type_tokens(adapter);
            let span = a.span();
            quote_spanned! { span=>
                < #a as __deser::Deserialize<'de, #t> >::__private_collect_empty()
            }
        }
        None => quote! { < #t as __deser::Deserialize<'de> >::__private_collect_empty() },
    }
}

/// A closure returning which fields collect values of repeated keys.
fn collects_fn(arms: &[TokenStream]) -> TokenStream {
    quote! {
        |__index: usize| -> bool {
            match __index {
                #(#arms)*
                _ => false,
            }
        }
    }
}

/// Derive `Deserialize`, including a forwarding impl for container adapters.
pub fn derive_deserialize(
    input: &DeriveInput,
    attrs: &mut DeserAttrs,
) -> CodegenResult<TokenStream> {
    finalize_container(input, attrs)?;
    if input
        .generics
        .params
        .iter()
        .any(|p| matches!(p, GenericParam::Lifetime(l) if l == "de"))
    {
        return Err(SpanError::new(
            input.span,
            "cannot derive Deserialize for types with a lifetime named 'de",
        ));
    }
    match adapter_mode(attrs, Direction::Deserialize) {
        AdapterMode::DerivedOnly => derive_deserialize_impl(input, attrs),
        AdapterMode::ForwardOnly(adapter) => Ok(forward_impl(input, attrs, &adapter)),
        AdapterMode::WrapDerived(adapter) => {
            let forward = forward_impl(input, attrs, &adapter);
            let derived = derive_deserialize_impl(input, attrs)?;
            Ok(quote! { #forward #derived })
        }
    }
}

/// The `Deserialize` impl that forwards all methods to a container adapter.
fn forward_impl(input: &DeriveInput, attrs: &DeserAttrs, adapter: &Type) -> TokenStream {
    let ident = &input.ident;
    let mut generics = de_generics(input, attrs);
    strip_inferred_de_bounds(&mut generics, input);
    let (decl, ty_args) = (&generics.decl, &generics.ty_args);
    let mut where_preds = generics.where_preds.clone();
    // With no type parameters the inferred adapter predicates are recursive
    // (`FromInto<Vec<Self>>: Deserialize<Self>`) and cause overflow; they are
    // only useful when a parameter can be constrained.
    let has_type_params = input
        .generics
        .params
        .iter()
        .any(|p| matches!(p, GenericParam::Type { .. }));
    if has_type_params && attrs.deserialize_bound.is_empty() && attrs.bound.is_empty() {
        let a = type_tokens(adapter);
        let span = a.span();
        where_preds.insert(
            0,
            quote_spanned! { span=> #a : __deser::Deserialize<'de, #ident #ty_args> },
        );
        where_preds.push(quote! { #ident #ty_args : __deser::__derive::Send });
    }
    let where_clause = where_clause_tokens(&where_preds);
    let a = type_tokens(adapter);
    let span = a.span();
    let adapter = quote_spanned! { span=> < #a as __deser::Deserialize<'de, Self> > };

    quote! {
        #[automatically_derived]
        impl #decl __deser::Deserialize<'de> for #ident #ty_args #where_clause {
            #[inline]
            fn deserialize_into<'__out>(__slot: &'__out mut __deser::__derive::Option<Self>, __state: &mut __deser::State) -> __deser::de::SinkHandle<'__out, 'de> {
                #adapter::deserialize_into(__slot, __state)
            }

            fn expecting() -> __deser::__derive::StrCow<'static> {
                #adapter::expecting()
            }

            #[inline]
            fn initial_value() -> __deser::__derive::Option<Self> {
                #adapter::initial_value()
            }

            #[inline]
            fn deserialize_update<'__out>(__value: &'__out mut Self, __state: &mut __deser::State) -> __deser::de::SinkHandle<'__out, 'de> {
                #adapter::deserialize_update(__value, __state)
            }

            #[inline]
            fn __private_collects() -> bool {
                #adapter::__private_collects()
            }

            fn describe_type(__d: &mut dyn __deser::ser::Describe) {
                #adapter::describe_type(__d)
            }

            #[inline]
            fn __private_collect_into<'__out>(__slot: &'__out mut __deser::__derive::Option<Self>, __state: &mut __deser::State)
                -> __deser::de::SinkHandle<'__out, 'de>
            {
                #adapter::__private_collect_into(__slot, __state)
            }

            #[inline]
            fn __private_collect_update<'__out>(__value: &'__out mut Self, __first: bool, __state: &mut __deser::State)
                -> __deser::de::SinkHandle<'__out, 'de>
            {
                #adapter::__private_collect_update(__value, __first, __state)
            }

            #[inline]
            fn __private_collect_empty() -> __deser::__derive::Option<Self> {
                #adapter::__private_collect_empty()
            }

            #[inline]
            fn __private_atom_into(
                __slot: &mut __deser::__derive::Option<Self>,
                __atom: __deser::Atom,
                __state: &mut __deser::State,
            ) -> __deser::__derive::Result<()> {
                #adapter::__private_atom_into(__slot, __atom, __state)
            }

            #[inline]
            fn __private_borrowed_atom_into(
                __slot: &mut __deser::__derive::Option<Self>,
                __atom: __deser::Atom<'de>,
                __state: &mut __deser::State,
            ) -> __deser::__derive::Result<()> {
                #adapter::__private_borrowed_atom_into(__slot, __atom, __state)
            }

            #[inline]
            fn __private_is_bytes() -> bool {
                #adapter::__private_is_bytes()
            }

            #[inline]
            fn __private_vec_from_bytes(__bytes: __deser::__derive::Vec<__deser::__derive::u8>)
                -> __deser::__derive::Option<__deser::__derive::Vec<Self>>
            {
                #adapter::__private_vec_from_bytes(__bytes)
            }

            #[inline]
            fn __private_array_from_bytes<const __N: usize>(__bytes: &[__deser::__derive::u8])
                -> __deser::__derive::Option<[Self; __N]>
            {
                #adapter::__private_array_from_bytes::<__N>(__bytes)
            }
        }
    }
}

/// Derive the implementation (as `Deserialize` or `DerivedDeserialize`).
fn derive_deserialize_impl(input: &DeriveInput, attrs: &DeserAttrs) -> CodegenResult<TokenStream> {
    if attrs.transparent {
        if let Data::Struct(Fields::Named(fields)) = &input.data {
            return transparent_struct(input, attrs, fields);
        }
    }
    match &input.data {
        Data::Struct(Fields::Named(fields)) => derive_struct(input, attrs, fields),
        Data::Struct(Fields::Unnamed(fields)) => derive_unnamed_struct(input, attrs, fields),
        Data::Struct(Fields::Unit) => derive_unit_struct(input, attrs, &[]),
        Data::Enum(variants) => crate::enums::derive_deserialize(input, attrs, variants),
        Data::Union(_) => Err(SpanError::new(
            input.span,
            "unions can only be derived with a container adapter",
        )),
    }
}

/// Transparent structs deserialize like their only non-skipped field and fill
/// the skipped fields from their defaults.
fn transparent_struct(
    input: &DeriveInput,
    attrs: &DeserAttrs,
    fields: &[Field],
) -> CodegenResult<TokenStream> {
    let active = active_fields(fields, Direction::Deserialize)?;
    let Some((field, active_field_attrs)) = active.first() else {
        return Err(SpanError::new(
            input.span,
            "transparent structs need exactly one field that is deserialized",
        ));
    };
    if active_field_attrs.default.is_some() {
        return Err(SpanError::new(
            field.span,
            "`default` has no effect on the field of transparent structs",
        ));
    }
    let member = field
        .ident
        .clone()
        .ok_or_else(|| SpanError::new(field.span, "transparent structs need a named field"))?;
    let adapter = field_adapter(&active_field_attrs, Direction::Deserialize);
    let mut skipped_names = Vec::new();
    let mut skipped_values = Vec::new();
    for other in fields {
        let other_attrs = field_attrs(other)?;
        if is_skipped(&other_attrs, Direction::Deserialize) {
            let name = other.ident.as_ref().ok_or_else(|| {
                SpanError::new(other.span, "transparent structs need named fields")
            })?;
            skipped_names.push(name.clone());
            skipped_values.push(de_skipped_value(
                &other.ty,
                &other_attrs,
                Some(attrs),
                name,
                Some(&input.ident),
            ));
        }
    }
    let ident = &input.ident;
    let member_tokens = quote! { #member };
    let convert = quote! {
        |__value| #ident {
            #member: __value,
            #(#skipped_names: #skipped_values,)*
        }
    };
    Ok(newtype_struct(
        input,
        attrs,
        &member_tokens,
        &field.ty,
        adapter.as_ref(),
        &convert,
    ))
}

/// A struct with named fields.
fn derive_struct(
    input: &DeriveInput,
    attrs: &DeserAttrs,
    fields: &[Field],
) -> CodegenResult<TokenStream> {
    let ident = &input.ident;
    let generics = de_generics(input, attrs);
    let (decl, ty_args) = (&generics.decl, &generics.ty_args);
    let mut where_preds = generics.where_preds.clone();
    let mut extra_preds = Vec::new();
    let active = active_fields(fields, Direction::Deserialize)?;
    let mut skipped_names = Vec::new();
    let mut skipped_values = Vec::new();
    for field in fields {
        let field_attrs = field_attrs(field)?;
        if is_skipped(&field_attrs, Direction::Deserialize) {
            let name = field
                .ident
                .as_ref()
                .ok_or_else(|| SpanError::new(field.span, "named fields required"))?;
            skipped_names.push(name);
            skipped_values.push(de_skipped_value(
                &field.ty,
                &field_attrs,
                Some(attrs),
                name,
                Some(&input.ident),
            ));
            // A skipped field of a generic type needs a `Default` bound.
            if attrs.deserialize_bound.is_empty() && attrs.bound.is_empty() {
                for param in &input.generics.params {
                    if let GenericParam::Type { ident: param, .. } = param {
                        if field.ty.idents().iter().any(|i| i == param) {
                            let ty = type_tokens(&field.ty);
                            let pred = quote! { #ty : __deser::__derive::Default };
                            extra_preds.push(pred.clone());
                            where_preds.push(pred);
                        }
                    }
                }
            }
        }
        if field_attrs.tag_flag {
            return Err(SpanError::new(
                field.span,
                "tag fields are only supported in other variants of enums",
            ));
        }
    }
    let where_clause = if where_preds.is_empty() {
        TokenStream::new()
    } else {
        where_clause_tokens(&where_preds)
    };

    let has_flatten = active.iter().any(|(_, a)| a.flatten);
    if has_flatten {
        return flattened_struct(
            input,
            attrs,
            &active,
            &skipped_names,
            &skipped_values,
            &extra_preds,
        );
    }

    let mut names_by_field = Vec::new();
    let mut key_matcher = Vec::new();
    for (index, (field, field_attrs)) in active.iter().enumerate() {
        let ident = field
            .ident
            .as_ref()
            .ok_or_else(|| SpanError::new(field.span, "named fields required"))?;
        let names = field_names(ident, field_attrs, attrs, None);
        key_matcher.extend(name_arms(
            &names,
            quote! { __deser::__derive::Some(#index) },
        ));
        names_by_field.push(names.first().cloned().unwrap_or_default());
    }

    let mut field_index_tokens = Vec::new();
    let mut slot_types = Vec::new();
    let mut slot_defaults = Vec::new();
    let mut empty_fields = Vec::new();
    let mut empty_values = Vec::new();
    let mut patterns = Vec::new();
    let mut takes = Vec::new();
    let mut fail_bindings = Vec::new();
    let mut missing = Vec::new();
    let mut field_idents = Vec::new();
    let mut raw_bits = Vec::new();
    let mut raw_overflow = Vec::new();
    let mut collect_bits = Vec::new();
    let mut collect_overflow = Vec::new();
    let mut collects_arms = Vec::new();
    let has_container_default = attrs.default.is_some();

    for (index, (field, field_attrs)) in active.iter().enumerate() {
        let ident = field.ident.as_ref().unwrap();
        let ty = &field.ty;
        let adapter = field_adapter(field_attrs, Direction::Deserialize);
        let mut lit = Literal::usize_unsuffixed(index);
        lit.set_span(field.span);
        field_index_tokens.push(TokenStream::from(TokenTree::Literal(lit)));
        let ty_tokens = type_tokens(ty);
        let raw = field_raw(ty, adapter.as_ref());
        let collects = field_collects(ty, adapter.as_ref());
        if index < 63 {
            raw_bits.push(quote! { ((#raw.is_some() as u64) << #index) });
            collect_bits.push(quote! { ((#collects as u64) << #index) });
        } else {
            raw_overflow.push(quote! { #raw.is_some() });
            collect_overflow.push(collects.clone());
        }
        collects_arms.push(quote! { #index => #collects, });
        slot_types.push(match adapter.as_ref() {
            Some(adapter) => {
                let a = type_tokens(adapter);
                quote! { __deser::__derive::FieldValue<#ty_tokens, #a> }
            }
            None => quote! { __deser::__derive::FieldValue<#ty_tokens> },
        });
        let initial = match adapter.as_ref() {
            Some(a) => {
                let a = type_tokens(a);
                quote! { < #a as __deser::Deserialize<'de, #ty_tokens> >::initial_value() }
            }
            None => quote! { < #ty_tokens as __deser::Deserialize<'de> >::initial_value() },
        };
        slot_defaults.push(match (field_attrs.default.as_ref(), field_attrs.required) {
            // Any explicit or implicit default means the slot starts empty so
            // that `unwrap_or_else` in `finish` actually applies the default.
            (Some(_), _) | (_, true) => quote! { __deser::__derive::None },
            _ if field_attrs.flatten => quote! {
                __deser::de::OwnedSink::deserialize(__state)
            },
            _ => initial,
        });
        if !has_container_default && field_attrs.default.is_none() && !field_attrs.required {
            empty_fields.push(field_index_tokens[index].clone());
            empty_values.push(field_collect_empty(ty, adapter.as_ref()));
        }
        field_idents.push(ident);
        if !has_container_default && field_attrs.default.is_none() {
            patterns.push(quote! { __deser::__derive::Some(#ident) });
            takes.push(quote! { #ident });
            fail_bindings.push(quote! { #ident });
            missing.push(quote! { #ident.is_none() });
            continue;
        }
        let take = match default_expr(
            field_attrs.default.as_ref(),
            field_attrs.default_tokens.as_ref(),
        ) {
            Some(expr) => quote! { #ident.unwrap_or_else(|| #expr) },
            None if field_attrs.default.is_some() => {
                quote! { #ident.unwrap_or_else(__deser::__derive::Default::default) }
            }
            None => quote! { #ident.unwrap() },
        };
        // A container-level default assigns into these bindings.
        patterns.push(quote! { mut #ident });
        takes.push(take);
        fail_bindings.push(quote! { _ });
        missing.push(quote! { false });
    }

    let field_fn_body = match field_index_tokens.split_last() {
        Some((last, rest)) => quote! {
            match __index {
                #(#rest => &mut self.values.#rest,)*
                _ => &mut self.values.#last,
            }
        },
        None => quote! { __deser::__derive::no_field_slot() },
    };

    let container_default = match attrs.default.as_ref() {
        Some(default) => {
            let bindings = active
                .iter()
                .zip(field_idents.iter())
                .filter(|((_, a), _)| a.default.is_none())
                .map(|(_, ident)| ident)
                .collect::<Vec<_>>();
            if bindings.is_empty() {
                TokenStream::new()
            } else {
                let value = match default_expr(Some(default), attrs.default_tokens.as_ref()) {
                    Some(expr) => expr,
                    None => quote! {
                        < #ident #ty_args as __deser::__derive::Default>::default()
                    },
                };
                let names = bindings.iter().copied().collect::<Vec<_>>();
                quote! {
                    if #(#bindings.is_none())||* {
                        let __default = #value;
                        #(
                            #bindings = #bindings.or(__deser::__derive::Some(__default.#names));
                        )*
                    }
                }
            }
        }
        None => TokenStream::new(),
    };

    let borrows = !input.generics.params.is_empty();
    let deny = attrs.deny_unknown_fields;
    let type_name = expecting_name(input, attrs);
    let de_trait = de_trait(attrs);
    let helper = de_generics(input, attrs).helper();
    let helper_decl = &helper.decl;
    let helper_ty_args = helper_ty_args(&input.generics);
    let mut helper_preds = helper.where_preds.clone();
    helper_preds.extend(extra_preds);
    let helper_where = if helper_preds.is_empty() {
        TokenStream::new()
    } else {
        where_clause_tokens(&helper_preds)
    };
    let update_method = quote! {
        fn deserialize_update<'__out>(__value: &'__out mut Self, __state: &mut __deser::State)
            -> __deser::de::SinkHandle<'__out, 'de>
        {
            __deser::__derive::StructUpdateSink::handle(__value, &__INFO, __state)
        }
    };
    let mut update_dispatch = Vec::new();
    let collects = collects_fn(&collects_arms);
    for (index, (field, field_attrs)) in active.iter().enumerate() {
        let idx = &field_index_tokens[index];
        let member = &field_idents[index];
        let ty = &field.ty;
        let ty_tokens = type_tokens(ty);
        let adapter = field_adapter(field_attrs, Direction::Deserialize);
        let field_collects = field_collects(ty, adapter.as_ref());
        let collect_update = field_collect_update(
            ty,
            adapter.as_ref(),
            quote! { __field },
            quote! { __collect == __deser::__derive::Collect::First },
        );
        let call = match adapter.as_ref() {
            Some(a) => {
                let a = type_tokens(a);
                quote! {
                    < #a as __deser::Deserialize<'de, #ty_tokens> >::deserialize_update(
                        __field, __state)
                }
            }
            None => quote! {
                __deser::__derive::field_update(__field, __state)
            },
        };
        update_dispatch.push(quote! {
            #idx => {
                let __field = &mut self.#member;
                if #field_collects && __collect != __deser::__derive::Collect::No {
                    #collect_update
                } else {
                    #call
                }
            },
        });
    }
    let update_items = quote! {
        #[automatically_derived]
        impl #decl __deser::__derive::UpdateFields<'de> for #ident #ty_args #where_clause {
            fn collects(&self, __index: usize) -> bool {
                #collects(__index)
            }

            fn update_field(
                &mut self,
                __index: usize,
                __collect: __deser::__derive::Collect,
                __state: &mut __deser::State,
            ) -> __deser::de::SinkHandle<'_, 'de> {
                match __index {
                    #(#update_dispatch)*
                    _ => __deser::de::SinkHandle::null(),
                }
            }
        }
    };

    Ok(quote! {
        const _: () = {
            fn __field_index(__key: &__deser::__derive::str) -> __deser::__derive::Option<usize> {
                match __key {
                    #(#key_matcher)*
                    _ => __deser::__derive::None,
                }
            }

            const __FIELDS: &[&__deser::__derive::str] = &[#(#names_by_field),*];

            const __INFO: __deser::__derive::StructInfo = __deser::__derive::StructInfo {
                name: #type_name,
                fields: __FIELDS,
                lookup: __field_index,
                deny: #deny,
                borrows: #borrows,
            };

            struct __Fields #helper_decl #helper_where {
                slot: &'__a mut __deser::__derive::Option<#ident #ty_args>,
                values: (#(#slot_types,)*),
                _marker: __deser::__derive::PhantomData<&'de ()>,
            }

            #[automatically_derived]
            impl #decl #de_trait for #ident #ty_args #where_clause {
                fn deserialize_into<'__out>(__slot: &'__out mut __deser::__derive::Option<Self>, __state: &mut __deser::State) -> __deser::de::SinkHandle<'__out, 'de> {
                    __deser::__derive::StructSink::handle(
                        __Fields {
                            slot: __slot,
                            values: (#(__deser::__derive::FieldValue::new(#slot_defaults),)*),
                            _marker: __deser::__derive::PhantomData,
                        },
                        &__INFO, __state)
                }

                fn expecting() -> __deser::__derive::StrCow<'static> {
                    __deser::__derive::StrCow::Borrowed(#type_name)
                }

                #update_method
            }

            #update_items

            #[automatically_derived]
            impl #helper_decl __deser::__derive::StructFields<'de> for __Fields #helper_ty_args #helper_where {
                fn field(&mut self, __index: usize) -> &mut dyn __deser::__derive::FieldSlot<'de> {
                    #field_fn_body
                }

                #[inline(always)]
                fn raw_fields() -> u64 {
                    0 #(| #raw_bits)* | (((false #(|| #raw_overflow)*) as u64) << 63)
                }

                #[inline(always)]
                fn collect_fields() -> u64 {
                    0 #(| #collect_bits)* | (((false #(|| #collect_overflow)*) as u64) << 63)
                }

                fn finish(
                    &mut self,
                    __finish: &mut __deser::__derive::StructFinish<'_>,
                    __state: &mut __deser::State,
                ) -> __deser::__derive::Result<()> {
                    if __state.is_multimap() {
                        #(
                            if self.values.#empty_fields.is_none() {
                                self.values.#empty_fields.set(#empty_values);
                            }
                        )*
                    }
                    match (#(self.values.#field_index_tokens.take(),)*) {
                        (#(#patterns,)*) if __finish.ok() => {
                            #container_default
                            *self.slot = __deser::__derive::Some(#ident {
                                #(#field_idents: #takes,)*
                                #(#skipped_names: #skipped_values,)*
                            });
                            __deser::__derive::Ok(())
                        }
                        (#(#fail_bindings,)*) => __deser::__derive::Err(
                            __finish.missing(&[#(#missing),*], __state),
                        ),
                    }
                }
            }
        };
    })
}

/// A struct with flattened fields needs its own sink to pass unknown keys on.
#[allow(clippy::too_many_arguments)]
fn flattened_struct(
    input: &DeriveInput,
    attrs: &DeserAttrs,
    active: &[(&Field, DeserAttrs)],
    skipped_names: &[&Ident],
    skipped_values: &[TokenStream],
    extra_preds: &[TokenStream],
) -> CodegenResult<TokenStream> {
    let ident = &input.ident;
    let generics = de_generics(input, attrs);
    let (decl, ty_args) = (&generics.decl, &generics.ty_args);
    let helper = generics.helper();
    let helper_decl = &helper.decl;
    let helper_ty_args = helper_ty_args(&input.generics);
    let mut helper_preds = helper.where_preds.clone();
    helper_preds.extend_from_slice(extra_preds);
    let helper_where = where_clause_tokens(&helper_preds);
    let de_trait = de_trait(attrs);
    let where_clause = where_clause_tokens(&generics.where_preds);
    let type_name = expecting_name(input, attrs);
    let deny = attrs.deny_unknown_fields;
    // Unknown keys are retained so they can be offered to flattened fields.
    let retain_unknown = true;
    let seen_words = active.len().div_ceil(64);
    let has_container_default = attrs.default.is_some();

    let mut names_by_field = Vec::new();
    let mut key_matcher = Vec::new();
    let mut field_sinks = Vec::new();
    let mut field_atoms = Vec::new();
    let mut field_borrowed_atoms = Vec::new();
    let mut collects_arms = Vec::new();
    let mut update_dispatch = Vec::new();
    let mut bindings = Vec::new();
    let mut field_idents = Vec::new();
    let mut sink_types = Vec::new();
    let mut sink_defaults = Vec::new();
    let mut field_stage1_default = Vec::new();
    let mut field_take = Vec::new();
    let mut flatten_fields = Vec::new();
    let mut flatten_used = Vec::new();
    let mut flatten_initial = Vec::new();
    let mut flatten_ty = Vec::new();
    let mut flatten_ident = Vec::new();
    let mut default_sink_name = Vec::new();
    let mut default_original_name = Vec::new();
    let mut required_field = Vec::new();
    let mut required_index = Vec::new();
    let mut required_name = Vec::new();
    let mut empty_fields = Vec::new();
    let mut empty_values = Vec::new();

    for (index, (field, field_attrs)) in active.iter().enumerate() {
        let name = field
            .ident
            .as_ref()
            .ok_or_else(|| SpanError::new(field.span, "named fields required"))?;
        let binding = Ident::new(&format!("field_{}", index), field.span);
        bindings.push(binding.clone());
        field_idents.push(name.clone());
        let name_lit = crate::codegen::field_name(name, field_attrs, attrs, None);
        let ty = &field.ty;
        let ty_tokens = type_tokens(ty);
        let adapter = field_adapter(field_attrs, Direction::Deserialize);

        if field_attrs.flatten {
            names_by_field.push(quote! { "" });
            flatten_fields.push(binding.clone());
            flatten_used.push(Ident::new(&format!("used_{}", index), field.span));
            flatten_initial.push(Ident::new(&format!("initial_{}", index), field.span));
            flatten_ty.push(ty_tokens.clone());
            flatten_ident.push(name.clone());
            sink_types.push(quote! { __deser::de::OwnedSink<'de, #ty_tokens> });
            sink_defaults.push(quote! { __deser::de::OwnedSink::deserialize(__state) });
        } else {
            let collects = field_collects(ty, adapter.as_ref());
            let collect_into =
                field_collect_into(ty, adapter.as_ref(), quote! { &mut self.#binding });
            let sink = field_sink(ty, adapter.as_ref(), quote! { &mut self.#binding });
            let atom = atom_into(ty, adapter.as_ref(), quote! { &mut self.#binding });
            let borrowed = borrowed_atom_into(ty, adapter.as_ref(), quote! { &mut self.#binding });
            field_sinks.push(quote! {
                #index => if #collects && __multimap {
                    #collect_into
                } else {
                    #sink
                },
            });
            field_atoms.push(quote! {
                #index => if #collects && __state.is_multimap() {
                    __deser::__derive::atom_into_handle(#collect_into, __atom, __state)
                } else {
                    #atom
                },
            });
            field_borrowed_atoms.push(quote! {
                #index => if #collects && __state.is_multimap() {
                    __deser::__derive::borrowed_atom_into_handle(#collect_into, __atom, __state)
                } else {
                    #borrowed
                },
            });
            collects_arms.push(quote! { #index => #collects, });
            let collect_update = field_collect_update(
                ty,
                adapter.as_ref(),
                quote! { __field },
                quote! { __collect == __deser::__derive::Collect::First },
            );
            let update = match adapter.as_ref() {
                Some(a) => {
                    let a = type_tokens(a);
                    quote! {
                        < #a as __deser::Deserialize<'de, #ty_tokens> >::deserialize_update(
                            __field, __state)
                    }
                }
                None => quote! { __deser::__derive::field_update(__field, __state) },
            };
            update_dispatch.push(quote! {
                #index => {
                    // SAFETY: the field is only borrowed once at a time, the
                    // flattened fields are borrowed separately
                    let __field = unsafe { &mut (*self.value.as_ptr()).#name };
                    if #collects && __collect != __deser::__derive::Collect::No {
                        #collect_update
                    } else {
                        #update
                    }
                },
            });
            let names = crate::codegen::field_names(name, field_attrs, attrs, None);
            key_matcher.extend(name_arms(
                &names,
                quote! { __deser::__derive::Some(#index) },
            ));
            names_by_field.push(names.first().cloned().unwrap_or_default());
            sink_types.push(quote! { __deser::__derive::Option<#ty_tokens> });
            let default = match default_expr(
                field_attrs.default.as_ref(),
                field_attrs.default_tokens.as_ref(),
            ) {
                Some(expr) => quote! { __deser::__derive::Some(#expr) },
                None if field_attrs.default.is_some() => quote! { __deser::__derive::None },
                None => match adapter.as_ref() {
                    Some(a) => {
                        let a = type_tokens(a);
                        quote! { < #a as __deser::Deserialize<'de, #ty_tokens> >::initial_value() }
                    }
                    None => quote! {
                        < #ty_tokens as __deser::Deserialize<'de> >::initial_value()
                    },
                },
            };
            sink_defaults.push(default);
            if !has_container_default && field_attrs.default.is_none() && !field_attrs.required {
                empty_fields.push(binding.clone());
                empty_values.push(field_collect_empty(ty, adapter.as_ref()));
            }
        }

        field_stage1_default.push(
            match (
                default_expr(
                    field_attrs.default.as_ref(),
                    field_attrs.default_tokens.as_ref(),
                ),
                field_attrs.default.as_ref(),
            ) {
                (Some(expr), _) => quote! { take().unwrap_or_else(|| #expr) },
                (None, Some(_)) => {
                    quote! { take().unwrap_or_else(__deser::__derive::Default::default) }
                }
                (None, None) => quote! { take() },
            },
        );
        if field_attrs.default.is_none() {
            default_sink_name.push(binding.clone());
            default_original_name.push(name.clone());
            if !field_attrs.flatten && !has_container_default {
                required_field.push(binding.clone());
                required_index.push(index);
                required_name.push(name_lit.clone());
            }
        }
        field_take.push(if field_attrs.default.is_some() {
            quote! { #binding }
        } else if field_attrs.flatten {
            let error = format!("failed to deserialize flattened field `{}`", name);
            quote! {
                match #binding {
                    __deser::__derive::Some(__value) => __value,
                    __deser::__derive::None => return __deser::__derive::Err(
                        __deser::Error::new(__deser::ErrorKind::InvalidState, #error)),
                }
            }
        } else if has_container_default {
            quote! { #binding.unwrap() }
        } else {
            quote! {
                match #binding {
                    __deser::__derive::Some(__value) => __value,
                    __deser::__derive::None => return __deser::__derive::Err(
                        __deser::__derive::new_missing_field_error(#name_lit, __state)),
                }
            }
        });
    }

    let collects = collects_fn(&collects_arms);
    let flatten_index = (0..flatten_fields.len()).collect::<Vec<_>>();

    // Flatten routing invariants, emitted once instead of being scattered
    // through the sink body:
    // - `flatten_current == usize::MAX` means the last key belonged to an own
    //   field; otherwise it names the nested sink that took the value.
    // - `used_N` records that nested sink N received at least one key.
    // - errors are routed only to the nested sink selected by `flatten_current`.
    let flatten_recovery_dispatch = quote! {
        #(
            if self.flatten_current == #flatten_index {
                return self.#flatten_fields.get_mut().recover(__err, __state);
            }
        )*
    };
    let flatten_finish_dispatch = quote! {
        #(
            let #flatten_initial = if self.#flatten_used {
                __deser::__derive::None
            } else {
                <#flatten_ty as __deser::Deserialize<'de>>::initial_value()
            };
            if #flatten_initial.is_none() {
                self.#flatten_fields.get_mut().finish(__state)?;
            }
        )*
    };

    let fill_empty = if empty_fields.is_empty() {
        TokenStream::new()
    } else {
        quote! {
            if __state.is_multimap() {
                #(
                    if self.#empty_fields.is_none() {
                        self.#empty_fields = #empty_values;
                    }
                )*
            }
        }
    };
    let stage2_default = if has_container_default && !default_sink_name.is_empty() {
        let value = match attrs
            .default
            .as_ref()
            .and_then(|default| default_expr(Some(default), attrs.default_tokens.as_ref()))
        {
            Some(expr) => expr,
            None => quote! {
                < #ident #ty_args as __deser::__derive::Default>::default()
            },
        };
        let sink_name = &default_sink_name;
        let original_name = &default_original_name;
        quote! {
            if [#(#sink_name.as_ref().is_none()),*].iter().any(|x| *x) {
                let __default = #value;
                #(
                    #sink_name = #sink_name.or(
                        __deser::__derive::Some(__default.#original_name));
                )*
            }
        }
    } else {
        TokenStream::new()
    };

    let unknown_field = quote! {
        __deser::__derive::unknown_field(&__key, __offset, __FIELDS, #deny, __state)?;
    };
    let other_key_dispatch = quote! {
        __deser::__derive::NextField::Other(__key) => {
            let __offset = self.key.offset();
            match self.value_for_key(&__key, __state)? {
                __deser::__derive::Some(__sink) => __sink,
                __deser::__derive::None => {
                    #unknown_field
                    __deser::de::SinkHandle::null()
                }
            }
        }
    };
    let other_key_atom_dispatch = quote! {
        __deser::__derive::NextField::Other(__key) => {
            let __offset = self.key.offset();
            match self.value_for_key(&__key, __state)? {
                __deser::__derive::Some(__sink) =>
                    __deser::__derive::atom_into_handle(__sink, __atom, __state),
                __deser::__derive::None => {
                    #unknown_field
                    __deser::__derive::Ok(())
                }
            }
        }
    };
    let other_key_borrowed_atom_dispatch = quote! {
        __deser::__derive::NextField::Other(__key) => {
            let __offset = self.key.offset();
            match self.value_for_key(&__key, __state)? {
                __deser::__derive::Some(__sink) =>
                    __deser::__derive::borrowed_atom_into_handle(__sink, __atom, __state),
                __deser::__derive::None => {
                    #unknown_field
                    __deser::__derive::Ok(())
                }
            }
        }
    };

    Ok(quote! {
        const _: () = {
            fn __field_index(__key: &__deser::__derive::str) -> __deser::__derive::Option<usize> {
                match __key {
                    #(#key_matcher)*
                    _ => __deser::__derive::None,
                }
            }

            const __FIELDS: &[&__deser::__derive::str] = &[#(#names_by_field),*];

            struct __Sink #helper_decl #helper_where {
                slot: &'__a mut __deser::__derive::Option<#ident #ty_args>,
                key: __deser::__derive::FieldKeySink,
                seen: [u64; #seen_words],
                standalone: bool,
                #(
                    #bindings: #sink_types,
                )*
                #(
                    #flatten_used: bool,
                )*
                errors: __deser::de::CollectedErrors,
                flatten_current: usize,
                _marker: __deser::__derive::PhantomData<&'de ()>,
            }

            #[automatically_derived]
            impl #decl #de_trait for #ident #ty_args #where_clause {
                fn deserialize_into<'__out>(__slot: &'__out mut __deser::__derive::Option<Self>, __state: &mut __deser::State) -> __deser::de::SinkHandle<'__out, 'de> {
                    __deser::de::SinkHandle::arena(__Sink {
                        slot: __slot,
                        key: __deser::__derive::FieldKeySink::new(__field_index, #collects, #retain_unknown),
                        seen: [0; #seen_words],
                        standalone: false,
                        #(
                            #bindings: #sink_defaults,
                        )*
                        #(
                            #flatten_used: false,
                        )*
                        errors: __deser::de::CollectedErrors::new(),
                        flatten_current: usize::MAX,
                        _marker: __deser::__derive::PhantomData,
                    }, __state)
                }

                fn expecting() -> __deser::__derive::StrCow<'static> {
                    __deser::__derive::StrCow::Borrowed(#type_name)
                }

                fn deserialize_update<'__out>(__value: &'__out mut Self, __state: &mut __deser::State)
                    -> __deser::de::SinkHandle<'__out, 'de>
                {
                    __deser::de::SinkHandle::arena(__UpdateSink {
                        value: __deser::__derive::UpdateTarget::new(__value),
                        key: __deser::__derive::FieldKeySink::new(__field_index, #collects, #retain_unknown),
                        seen: [0; #seen_words],
                        standalone: false,
                        #(
                            #flatten_fields: __deser::__derive::None,
                            #flatten_used: false,
                        )*
                        _marker: __deser::__derive::PhantomData,
                    }, __state)
                }
            }

            struct __UpdateSink #helper_decl #helper_where {
                value: __deser::__derive::UpdateTarget<'__a, #ident #ty_args>,
                key: __deser::__derive::FieldKeySink,
                seen: [u64; #seen_words],
                standalone: bool,
                #(
                    #flatten_fields: __deser::__derive::Option<__deser::de::SinkHandle<'__a, 'de>>,
                    #flatten_used: bool,
                )*
                _marker: __deser::__derive::PhantomData<&'de ()>,
            }

            #[automatically_derived]
            impl #helper_decl __deser::de::Sink<'de> for __UpdateSink #helper_ty_args #helper_where {
                fn expecting(&self) -> __deser::__derive::StrCow<'_> {
                    __deser::__derive::StrCow::Borrowed(#type_name)
                }

                fn map(&mut self, __state: &mut __deser::State)
                    -> __deser::__derive::Result<()>
                {
                    let _ = __state;
                    self.standalone = true;
                    __deser::__derive::Ok(())
                }

                fn next_key(&mut self, __state: &mut __deser::State)
                    -> __deser::__derive::Result<__deser::de::SinkHandle<'_, 'de>>
                {
                    self.key.reset();
                    __deser::__derive::Ok(__deser::de::SinkHandle::to(&mut self.key))
                }

                fn next_value(&mut self, __state: &mut __deser::State)
                    -> __deser::__derive::Result<__deser::de::SinkHandle<'_, 'de>>
                {
                    __deser::__derive::Ok(
                        match self.key.next_field(&mut self.seen, __FIELDS, __state)? {
                            __deser::__derive::NextField::Field(__index) => {
                                let __collect = self.key.collect(__index, __state);
                                match __index {
                                    #(#update_dispatch)*
                                    _ => __deser::de::SinkHandle::null(),
                                }
                            }
                            #other_key_dispatch
                            __deser::__derive::NextField::Ignore => __deser::de::SinkHandle::null(),
                        })
                }

                fn value_for_key(&mut self, __key: &str, __state: &mut __deser::State)
                    -> __deser::__derive::Result<__deser::__derive::Option<__deser::de::SinkHandle<'_, 'de>>>
                {
                    if let __deser::__derive::Some(__index) = __field_index(__key) {
                        self.key.set_index(__index);
                        return __deser::de::Sink::next_value(self, __state).map(__deser::__derive::Some);
                    }
                    #(
                        if self.#flatten_fields.is_none() {
                            // SAFETY: the field is only borrowed by this sink,
                            // the other fields are borrowed separately
                            let __field: &'__a mut #flatten_ty = unsafe {
                                &mut (*self.value.as_ptr()).#flatten_ident
                            };
                            self.#flatten_fields = __deser::__derive::Some(
                                <#flatten_ty as __deser::Deserialize<'de>>::deserialize_update(
                                    __field, __state)
                            );
                        }
                        if let __deser::__derive::Some(ref mut __flattened) = self.#flatten_fields {
                            if let __deser::__derive::Some(__sink) = __flattened.value_for_key(__key, __state)? {
                                self.#flatten_used = true;
                                return __deser::__derive::Ok(__deser::__derive::Some(__sink));
                            }
                        }
                    )*
                    __deser::__derive::Ok(__deser::__derive::None)
                }

                fn finish(&mut self, __state: &mut __deser::State) -> __deser::__derive::Result<()> {
                    #(
                        if self.#flatten_used {
                            if let __deser::__derive::Some(ref mut __flattened) = self.#flatten_fields {
                                __deser::de::Sink::finish(__flattened, __state)?;
                            }
                        }
                        self.#flatten_fields = __deser::__derive::None;
                    )*
                    __deser::__derive::unclaimed_keys(self.standalone, #deny, __state)?;
                    __deser::__derive::Ok(())
                }
            }

            impl #helper_decl __Sink #helper_ty_args #helper_where {
                fn __field_sink(&mut self, __index: usize, __multimap: bool, __state: &mut __deser::State)
                    -> __deser::de::SinkHandle<'_, 'de>
                {
                    match __index {
                        #(#field_sinks)*
                        _ => __deser::de::SinkHandle::null(),
                    }
                }

                fn __field_atom(&mut self, __index: usize, __atom: __deser::Atom, __state: &mut __deser::State)
                    -> __deser::__derive::Result<()>
                {
                    match __index {
                        #(#field_atoms)*
                        _ => __deser::__derive::Ok(()),
                    }
                }

                fn __field_borrowed_atom(&mut self, __index: usize, __atom: __deser::Atom<'de>, __state: &mut __deser::State)
                    -> __deser::__derive::Result<()>
                {
                    match __index {
                        #(#field_borrowed_atoms)*
                        _ => __deser::__derive::Ok(()),
                    }
                }

                #[cold]
                #[inline(never)]
                fn __collected_errors(&mut self, __state: &mut __deser::State) -> __deser::Error {
                    #(
                        if self.#flatten_used || <#flatten_ty as __deser::Deserialize<'de>>::initial_value().is_none() {
                            if let __deser::__derive::Err(__err) = self.#flatten_fields.get_mut().finish(__state) {
                                self.errors.push(__err, __state);
                            }
                        }
                    )*
                    __deser::__derive::collected_errors(
                        &mut self.errors,
                        &self.seen,
                        &[#(self.#required_field.is_none()),*],
                        &[#(#required_index),*],
                        &[#(#required_name),*],
                        __state,
                    )
                }

            }

            #[automatically_derived]
            impl #helper_decl __deser::de::Sink<'de> for __Sink #helper_ty_args #helper_where {
                fn expecting(&self) -> __deser::__derive::StrCow<'_> {
                    __deser::__derive::StrCow::Borrowed(#type_name)
                }

                fn map(&mut self, __state: &mut __deser::State) -> __deser::__derive::Result<()> {
                    let _ = __state;
                    self.standalone = true;
                    __deser::__derive::Ok(())
                }

                fn next_key(&mut self, __state: &mut __deser::State)
                    -> __deser::__derive::Result<__deser::de::SinkHandle<'_, 'de>>
                {
                    self.flatten_current = usize::MAX;
                    self.key.reset();
                    __deser::__derive::Ok(__deser::de::SinkHandle::to(&mut self.key))
                }

                fn next_value(&mut self, __state: &mut __deser::State)
                    -> __deser::__derive::Result<__deser::de::SinkHandle<'_, 'de>>
                {
                    __deser::__derive::Ok(
                        match self.key.next_field(&mut self.seen, __FIELDS, __state)? {
                            __deser::__derive::NextField::Field(__index) =>
                                self.__field_sink(__index, __state.is_multimap(), __state),
                            #other_key_dispatch
                            __deser::__derive::NextField::Ignore => __deser::de::SinkHandle::null(),
                        })
                }

                fn __private_key_atom(&mut self, __atom: __deser::Atom, __state: &mut __deser::State)
                    -> __deser::__derive::Result<()>
                {
                    self.flatten_current = usize::MAX;
                    self.key.key_atom(__atom, __field_index, __state)
                }

                fn __private_borrowed_key_atom(&mut self, __atom: __deser::Atom<'de>, __state: &mut __deser::State)
                    -> __deser::__derive::Result<()>
                {
                    // keys are only matched, they never need to borrow
                    self.flatten_current = usize::MAX;
                    self.key.key_atom(__atom, __field_index, __state)
                }

                fn __private_value_atom(&mut self, __atom: __deser::Atom, __state: &mut __deser::State)
                    -> __deser::__derive::Result<()>
                {
                    match self.key.next_field(&mut self.seen, __FIELDS, __state)? {
                        __deser::__derive::NextField::Field(__index) =>
                            self.__field_atom(__index, __atom, __state),
                        #other_key_atom_dispatch
                        __deser::__derive::NextField::Ignore => __deser::__derive::Ok(()),
                    }
                }

                fn __private_borrowed_value_atom(&mut self, __atom: __deser::Atom<'de>, __state: &mut __deser::State)
                    -> __deser::__derive::Result<()>
                {
                    match self.key.next_field(&mut self.seen, __FIELDS, __state)? {
                        __deser::__derive::NextField::Field(__index) =>
                            self.__field_borrowed_atom(__index, __atom, __state),
                        #other_key_borrowed_atom_dispatch
                        __deser::__derive::NextField::Ignore => __deser::__derive::Ok(()),
                    }
                }

                fn value_for_key(&mut self, __key: &str, __state: &mut __deser::State)
                    -> __deser::__derive::Result<__deser::__derive::Option<__deser::de::SinkHandle<'_, 'de>>>
                {
                    self.flatten_current = usize::MAX;
                    if let __deser::__derive::Some(__index) = __field_index(__key) {
                        self.key.set_index(__index);
                        return __deser::de::Sink::next_value(self, __state).map(__deser::__derive::Some);
                    }
                    #(
                        if let __deser::__derive::Some(__sink) = self.#flatten_fields.get_mut().value_for_key(__key, __state)? {
                            self.#flatten_used = true;
                            self.flatten_current = #flatten_index;
                            return __deser::__derive::Ok(__deser::__derive::Some(__sink));
                        }
                    )*
                    __deser::__derive::Ok(__deser::__derive::None)
                }

                fn recover(&mut self, __err: __deser::Error, __state: &mut __deser::State)
                    -> __deser::__derive::Result<()>
                {
                    // the values that flattened fields took are theirs
                    #flatten_recovery_dispatch
                    self.errors.collect(__err, __state)
                }

                fn finish(&mut self, __state: &mut __deser::State) -> __deser::__derive::Result<()> {
                    #![allow(unused_mut)]
                    #fill_empty
                    if !self.errors.is_empty() {
                        return __deser::__derive::Err(self.__collected_errors(__state));
                    }
                    // A flattened value that took no key is missing: use the
                    // value for missing values of its type, or finish its sink
                    // (maps are empty, structs report missing fields).
                    #flatten_finish_dispatch
                    __deser::__derive::unclaimed_keys(self.standalone, #deny, __state)?;
                    #(
                        let mut #bindings = self.#bindings.#field_stage1_default;
                    )*
                    #(
                        if #flatten_initial.is_some() {
                            #flatten_fields = #flatten_initial;
                        }
                    )*
                    #stage2_default
                    *self.slot = __deser::__derive::Some(#ident {
                        #(
                            #field_idents: #field_take,
                        )*
                        #(
                            #skipped_names: #skipped_values,
                        )*
                    });
                    __deser::__derive::Ok(())
                }
            }
        };
    })
}

/// A struct with several unnamed fields: deserialize a tuple and map it.
fn derive_unnamed_struct(
    input: &DeriveInput,
    attrs: &DeserAttrs,
    fields: &[Field],
) -> CodegenResult<TokenStream> {
    let active = active_fields(fields, Direction::Deserialize)?;
    match active.len() {
        0 => derive_unit_struct(input, attrs, fields),
        1 => {
            let (field, field_attrs) = &active[0];
            let ident = &input.ident;
            let index = fields
                .iter()
                .position(|f| std::ptr::eq(f, *field))
                .unwrap_or(0);
            let mut lit = Literal::usize_unsuffixed(index);
            lit.set_span(field.span);
            let member = TokenStream::from(TokenTree::Literal(lit));
            let adapter = field_adapter(&field_attrs, Direction::Deserialize);
            let skipped = skipped_unnamed_values(input, attrs, fields)?;
            let convert = if skipped.is_empty() {
                quote! { #ident }
            } else {
                quote! { |__value| #ident { 0: __value, #(#skipped),* } }
            };
            Ok(newtype_struct(
                input,
                attrs,
                &member,
                &field.ty,
                adapter.as_ref(),
                &convert,
            ))
        }
        _ => derive_tuple_struct(input, attrs, fields, &active),
    }
}

/// A unit struct (or a struct with no deserialized fields) from null.
fn derive_unit_struct(
    input: &DeriveInput,
    attrs: &DeserAttrs,
    fields: &[Field],
) -> CodegenResult<TokenStream> {
    let ident = &input.ident;
    let generics = de_generics(input, attrs);
    let (decl, ty_args) = (&generics.decl, &generics.ty_args);
    let mut where_preds = generics.where_preds.clone();
    // Skipped fields of generic types still need `Default`.
    if attrs.deserialize_bound.is_empty() && attrs.bound.is_empty() {
        for field in fields {
            let field_attrs = field_attrs(field)?;
            if !is_skipped(&field_attrs, Direction::Deserialize) {
                continue;
            }
            for param in &input.generics.params {
                if let GenericParam::Type { ident: param, .. } = param {
                    if field.ty.idents().iter().any(|i| i == param) {
                        let ty = type_tokens(&field.ty);
                        where_preds.push(quote! { #ty : __deser::__derive::Default });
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
    let type_name = expecting_name(input, attrs);
    let unit_name = container_name(input, attrs);
    let skipped = skipped_unnamed_values(input, attrs, fields)?;
    let construct = if skipped.is_empty() {
        match &input.data {
            Data::Struct(Fields::Unnamed(_)) => quote! { #ident() },
            _ => quote! { #ident },
        }
    } else {
        quote! { #ident { #(#skipped),* } }
    };
    Ok(quote! {
        #[automatically_derived]
        impl #decl #de_trait for #ident #ty_args #where_clause {
            fn deserialize_into<'__out>(__slot: &'__out mut __deser::__derive::Option<Self>, __state: &mut __deser::State) -> __deser::de::SinkHandle<'__out, 'de> {
                __deser::__derive::atom_sink(
                    __slot,
                    |__slot: &mut __deser::__derive::Option<Self>,
                     __atom: __deser::Atom<'_>,
                     __state: &mut __deser::State| {
                        <Self as #de_trait>::__private_atom_into(__slot, __atom, __state)
                    },
                    #type_name, __state)
            }

            fn expecting() -> __deser::__derive::StrCow<'static> {
                __deser::__derive::StrCow::Borrowed(#type_name)
            }

            fn describe_type(__d: &mut dyn __deser::ser::Describe) {
                __d.unit_struct(#unit_name);
            }

            #[inline]
            fn __private_atom_into(
                __slot: &mut __deser::__derive::Option<Self>,
                __atom: __deser::Atom,
                __state: &mut __deser::State,
            ) -> __deser::__derive::Result<()> {
                __deser::__derive::unit_struct(&__atom, #type_name, __state)?;
                *__slot = __deser::__derive::Some(#construct);
                __deser::__derive::Ok(())
            }

            #[inline]
            fn __private_borrowed_atom_into(
                __slot: &mut __deser::__derive::Option<Self>,
                __atom: __deser::Atom<'de>,
                __state: &mut __deser::State,
            ) -> __deser::__derive::Result<()> {
                <Self as #de_trait>::__private_atom_into(__slot, __atom, __state)
            }
        }
    })
}

/// Deserialize a tuple struct from a sequence of its fields.
fn derive_tuple_struct(
    input: &DeriveInput,
    attrs: &DeserAttrs,
    all_fields: &[Field],
    active: &[(&Field, DeserAttrs)],
) -> CodegenResult<TokenStream> {
    let ident = &input.ident;
    let generics = de_generics(input, attrs);
    let (decl, ty_args) = (&generics.decl, &generics.ty_args);
    let where_preds = generics.where_preds.clone();
    let where_clause = if where_preds.is_empty() {
        TokenStream::new()
    } else {
        where_clause_tokens(&where_preds)
    };
    let de_trait = de_trait(attrs);
    let mut types = Vec::new();
    let mut bindings = Vec::new();
    let mut adapters = Vec::new();
    let mut has_adapters = false;
    for (index, (field, field_attrs)) in active.iter().enumerate() {
        let binding = Ident::new(&format!("__f{}", index), field.span);
        types.push(type_tokens(&field.ty));
        bindings.push(binding);
        match field_adapter(field_attrs, Direction::Deserialize) {
            Some(a) => {
                has_adapters = true;
                adapters.push(type_tokens(&a));
            }
            None => adapters.push(quote! { __deser::adapters::Same }),
        }
    }
    let tuple_ty = quote! { (#(#types,)*) };
    let pattern = quote! { (#(#bindings,)*) };
    // Construct by position: skipped fields are filled with their defaults.
    let mut idx = 0usize;
    let mut values = Vec::new();
    for field in all_fields {
        let field_attrs = field_attrs(field)?;
        if is_skipped(&field_attrs, Direction::Deserialize) {
            let dummy = Ident::new("__unused", field.span);
            values.push(de_skipped_value(
                &field.ty,
                &field_attrs,
                Some(attrs),
                &dummy,
                None,
            ));
        } else {
            let binding = &bindings[idx];
            values.push(quote! { #binding });
            idx += 1;
        }
    }
    let construct = quote! { #ident(#(#values,)*) };
    let owned = if has_adapters {
        quote! {
            __deser::de::OwnedSink::<#tuple_ty>::deserialize_as::<(#(#adapters,)*)>(__state)
        }
    } else {
        quote! { __deser::de::OwnedSink::<#tuple_ty>::deserialize(__state) }
    };
    let expecting = if has_adapters {
        quote! { <(#(#adapters,)*) as __deser::Deserialize<'de, #tuple_ty>>::expecting() }
    } else {
        quote! { <#tuple_ty as __deser::Deserialize<'de>>::expecting() }
    };

    Ok(quote! {
        #[automatically_derived]
        impl #decl #de_trait for #ident #ty_args #where_clause {
            fn deserialize_into<'__out>(__slot: &'__out mut __deser::__derive::Option<Self>, __state: &mut __deser::State) -> __deser::de::SinkHandle<'__out, 'de> {
                __deser::__derive::mapped(
                    __slot,
                    #owned,
                    |#pattern: #tuple_ty| __deser::__derive::Ok(#construct), __state)
            }

            fn expecting() -> __deser::__derive::StrCow<'static> {
                #expecting
            }
        }
    })
}

/// Defaults of the skipped fields of a tuple struct, as struct-style
/// `index: value` entries (for tuple structs in `... { }` syntax).
fn skipped_unnamed_values(
    _input: &DeriveInput,
    attrs: &DeserAttrs,
    fields: &[Field],
) -> CodegenResult<Vec<TokenStream>> {
    let mut out = Vec::new();
    for (index, field) in fields.iter().enumerate() {
        let field_attrs = field_attrs(field)?;
        if is_skipped(&field_attrs, Direction::Deserialize) {
            let mut lit = Literal::usize_unsuffixed(index);
            lit.set_span(field.span);
            let member = TokenStream::from(TokenTree::Literal(lit));
            let dummy = Ident::new("__unused", field.span);
            let value = de_skipped_value(&field.ty, &field_attrs, Some(attrs), &dummy, None);
            out.push(quote! { #member: #value });
        }
    }
    Ok(out)
}

/// Deserialize a struct as the value of its only active field, then construct
/// the struct with `convert` (which fills skipped fields).
pub(crate) fn newtype_struct(
    input: &DeriveInput,
    attrs: &DeserAttrs,
    member: &TokenStream,
    field_ty: &Type,
    adapter: Option<&Type>,
    convert: &TokenStream,
) -> TokenStream {
    let ident = &input.ident;
    let generics = de_generics(input, attrs);
    let (decl, ty_args) = (&generics.decl, &generics.ty_args);
    let where_clause = generics.where_clause();
    let helper = generics.helper();
    let helper_decl = &helper.decl;
    let helper_ty_args = helper_ty_args(&input.generics);
    let helper_where = helper.where_clause();
    let de_trait = de_trait(attrs);
    let ty = type_tokens(field_ty);
    let make_sink = match adapter {
        Some(a) => {
            let a = type_tokens(a);
            quote! { __deser::de::OwnedSink::deserialize_as::<#a>(__state) }
        }
        None => quote! { __deser::de::OwnedSink::deserialize(__state) },
    };
    let expecting = match adapter {
        Some(a) => {
            let a = type_tokens(a);
            quote! { < #a as __deser::Deserialize<'de, #ty> >::expecting() }
        }
        None => quote! { < #ty as __deser::Deserialize<'de> >::expecting() },
    };
    let update = match adapter {
        Some(a) => {
            let a = type_tokens(a);
            quote! { < #a as __deser::Deserialize<'de, #ty> >::deserialize_update(&mut __value.#member, __state) }
        }
        None => {
            quote! { < #ty as __deser::Deserialize<'de> >::deserialize_update(&mut __value.#member, __state) }
        }
    };
    let atom = atom_into(field_ty, adapter, quote! { &mut __inner });
    let borrowed = borrowed_atom_into(field_ty, adapter, quote! { &mut __inner });

    quote! {
        const _: () = {
            struct __Sink #helper_decl #helper_where {
                slot: &'__a mut __deser::__derive::Option<#ident #ty_args>,
                sink: __deser::de::OwnedSink<'de, #ty>,
            }

            #[automatically_derived]
            impl #decl #de_trait for #ident #ty_args #where_clause {
                fn deserialize_into<'__out>(__slot: &'__out mut __deser::__derive::Option<Self>, __state: &mut __deser::State) -> __deser::de::SinkHandle<'__out, 'de> {
                    __deser::de::SinkHandle::arena(__Sink {
                        slot: __slot,
                        sink: #make_sink,
                    }, __state)
                }

                fn expecting() -> __deser::__derive::StrCow<'static> {
                    #expecting
                }

                fn deserialize_update<'__out>(__value: &'__out mut Self, __state: &mut __deser::State) -> __deser::de::SinkHandle<'__out, 'de> {
                    #update
                }

                #[inline]
                fn __private_atom_into(
                    __slot: &mut __deser::__derive::Option<Self>,
                    __atom: __deser::Atom,
                    __state: &mut __deser::State,
                ) -> __deser::__derive::Result<()> {
                    let mut __inner = __deser::__derive::None;
                    #atom?;
                    *__slot = __inner.map(#convert);
                    __deser::__derive::Ok(())
                }

                #[inline]
                fn __private_borrowed_atom_into(
                    __slot: &mut __deser::__derive::Option<Self>,
                    __atom: __deser::Atom<'de>,
                    __state: &mut __deser::State,
                ) -> __deser::__derive::Result<()> {
                    let mut __inner = __deser::__derive::None;
                    #borrowed?;
                    *__slot = __inner.map(#convert);
                    __deser::__derive::Ok(())
                }
            }

            impl #helper_decl __deser::de::Sink<'de> for __Sink #helper_ty_args #helper_where {
                fn atom(&mut self, __atom: __deser::Atom, __state: &mut __deser::State)
                    -> __deser::__derive::Result<()>
                {
                    self.sink.get_mut().atom(__atom, __state)
                }

                fn borrowed_atom(&mut self, __atom: __deser::Atom<'de>, __state: &mut __deser::State)
                    -> __deser::__derive::Result<()>
                {
                    self.sink.get_mut().borrowed_atom(__atom, __state)
                }

                fn map(&mut self, __state: &mut __deser::State) -> __deser::__derive::Result<()> {
                    self.sink.get_mut().map(__state)
                }

                fn seq(&mut self, __state: &mut __deser::State) -> __deser::__derive::Result<()> {
                    self.sink.get_mut().seq(__state)
                }

                fn next_key(&mut self, __state: &mut __deser::State)
                    -> __deser::__derive::Result<__deser::de::SinkHandle<'_, 'de>>
                {
                    self.sink.get_mut().next_key(__state)
                }

                fn next_value(&mut self, __state: &mut __deser::State)
                    -> __deser::__derive::Result<__deser::de::SinkHandle<'_, 'de>>
                {
                    self.sink.get_mut().next_value(__state)
                }

                fn __private_key_atom(&mut self, __atom: __deser::Atom, __state: &mut __deser::State)
                    -> __deser::__derive::Result<()>
                {
                    self.sink.get_mut().__private_key_atom(__atom, __state)
                }

                fn __private_value_atom(&mut self, __atom: __deser::Atom, __state: &mut __deser::State)
                    -> __deser::__derive::Result<()>
                {
                    self.sink.get_mut().__private_value_atom(__atom, __state)
                }

                fn __private_borrowed_key_atom(&mut self, __atom: __deser::Atom<'de>, __state: &mut __deser::State)
                    -> __deser::__derive::Result<()>
                {
                    self.sink.get_mut().__private_borrowed_key_atom(__atom, __state)
                }

                fn __private_borrowed_value_atom(&mut self, __atom: __deser::Atom<'de>, __state: &mut __deser::State)
                    -> __deser::__derive::Result<()>
                {
                    self.sink.get_mut().__private_borrowed_value_atom(__atom, __state)
                }

                fn value_for_key(
                    &mut self,
                    __key: &str,
                    __state: &mut __deser::State,
                ) -> __deser::__derive::Result<__deser::__derive::Option<__deser::de::SinkHandle<'_, 'de>>> {
                    self.sink.get_mut().value_for_key(__key, __state)
                }

                fn recover(&mut self, __err: __deser::Error, __state: &mut __deser::State)
                    -> __deser::__derive::Result<()>
                {
                    self.sink.get_mut().recover(__err, __state)
                }

                fn finish(&mut self, __state: &mut __deser::State) -> __deser::__derive::Result<()> {
                    self.sink.get_mut().finish(__state)?;
                    *self.slot = self.sink.take().map(#convert);
                    __deser::__derive::Ok(())
                }

                fn expecting(&self) -> __deser::__derive::StrCow<'_> {
                    self.sink.get().expecting()
                }
            }
        };
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::derive::derive_input;

    fn derive(src: &str) -> TokenStream {
        let input = derive_input(src.parse().unwrap()).unwrap();
        let mut attrs = container_attrs(&input.attrs, input.span).unwrap();
        derive_deserialize(&input, &mut attrs).unwrap()
    }

    #[test]
    fn tuple_struct_tuple_sink() {
        let tokens = derive("struct Pair(u8, String);").to_string();
        assert!(tokens.contains("OwnedSink :: < (u8 , String ,) > :: deserialize"));
        assert!(tokens.contains("Pair (__f0 , __f1 ,)"));
    }

    #[test]
    fn unit_struct_atom() {
        let tokens = derive("struct Marker;").to_string();
        assert!(tokens.contains("__deser :: __derive :: unit_struct"));
        assert!(tokens.contains("__slot = __deser :: __derive :: Some (Marker)"));
    }

    #[test]
    fn newtype_struct_sink() {
        let tokens = derive("struct Id(u64);").to_string();
        assert!(tokens.contains("OwnedSink :: deserialize"));
        assert!(tokens.contains("__inner . map (Id)"));
    }

    #[test]
    fn container_default() {
        let tokens =
            derive("#[deser(default)] struct S { a: u8, #[deser(skip)] b: u8 }").to_string();
        assert!(tokens.contains("__default . a"));
        assert!(tokens.contains("b : < S as __deser :: __derive :: Default > :: default () . b"));
    }

    #[test]
    fn adapter_field() {
        let tokens = derive("struct S { #[deser(as = adapters::A<_>)] a: u8 }").to_string();
        assert!(
            tokens.contains("FieldValue < u8 , adapters :: A < __deser :: adapters :: Same > >")
        );
    }

    #[test]
    fn derived_lifetime_rejected() {
        let input = derive_input("struct S<'de> { a: &'de str }".parse().unwrap()).unwrap();
        let err = derive_deserialize(&input, &mut DeserAttrs::default()).unwrap_err();
        assert_eq!(
            err.expected,
            "cannot derive Deserialize for types with a lifetime named 'de"
        );
        assert_eq!(format!("{:?}", err.span), format!("{:?}", input.span));
    }
}
