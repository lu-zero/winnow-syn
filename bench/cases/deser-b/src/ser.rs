//! Emission of `Serialize` (and `DerivedSerialize`) impls.
//!
//! Native conversion: the syntax nodes come straight from `winnow_syn`, with
//! no `crate::attrs` / `crate::ty` / `crate::derive` re-export layer.

use crate::codegen::*;
use crate::deser_attrs::DeserAttrs;
use quote::{quote, quote_spanned};
use winnow_syn::derive::{Data, DeriveInput, Field, Fields};
use winnow_syn::emit::{TokenSpan, type_tokens};
use winnow_syn::ty::Type;
use winnow_syn::{Literal, SpanError, TokenStream, TokenTree};

/// Derive `Serialize`, including a forwarding impl for container adapters.
pub fn derive_serialize(input: &DeriveInput, attrs: &mut DeserAttrs) -> CodegenResult<TokenStream> {
    finalize_container(input, attrs)?;
    match adapter_mode(attrs, Direction::Serialize) {
        AdapterMode::DerivedOnly => derive_serialize_impl(input, attrs),
        AdapterMode::ForwardOnly(adapter) => Ok(forward_impl(input, attrs, &adapter)),
        AdapterMode::WrapDerived(adapter) => {
            let forward = forward_impl(input, attrs, &adapter);
            let derived = derive_serialize_impl(input, attrs)?;
            Ok(quote! { #forward #derived })
        }
    }
}

/// The `Serialize` impl that forwards all methods to a container adapter.
fn forward_impl(input: &DeriveInput, attrs: &DeserAttrs, adapter: &Type) -> TokenStream {
    let ident = &input.ident;
    let generics = generics_tokens_for(input, Direction::Serialize, attrs);
    let (decl, ty_args) = (&generics.decl, &generics.ty_args);
    let mut where_preds = generics.where_preds.clone();
    let has_type_params = input
        .generics
        .params
        .iter()
        .any(|p| matches!(p, winnow_syn::generics::GenericParam::Type { .. }));
    // Inferred adapter/Sync bounds are only needed for generic types.  For a
    // concrete recursive type (`#[deser(as = FromInto<Vec<Tree>>)]`) they make
    // the trait solver recurse forever.
    if attrs.serialize_bound.is_empty() && attrs.bound.is_empty() && has_type_params {
        let a = type_tokens(adapter);
        let span = a.span();
        where_preds.insert(
            0,
            quote_spanned! { span=> #a : __deser::Serialize<#ident #ty_args> },
        );
        where_preds.push(quote! { #ident #ty_args : __deser::__derive::Sync });
    }
    let where_clause = if where_preds.is_empty() {
        TokenStream::new()
    } else {
        quote! { where #(#where_preds),* }
    };
    let a = type_tokens(adapter);
    let span = a.span();
    let adapter = quote_spanned! { span=> < #a as __deser::Serialize<Self> > };
    let type_name = container_name(input, attrs);

    quote! {
        #[automatically_derived]
        impl #decl __deser::Serialize for #ident #ty_args #where_clause {
            #[inline]
            fn serialize<'__a>(__value: &'__a Self, __state: &mut __deser::State)
                -> __deser::__derive::Result<__deser::ser::Emit<'__a>>
            {
                #adapter::serialize(__value, __state)
            }

            #[inline]
            fn finish(__value: &Self, __state: &mut __deser::State) -> __deser::__derive::Result<()> {
                #adapter::finish(__value, __state)
            }

            #[inline]
            fn is_optional(__value: &Self) -> bool {
                #adapter::is_optional(__value)
            }

            #[inline]
            fn container_shape(__value: &Self) -> __deser::ContainerShape {
                #adapter::container_shape(__value)
            }

            fn describe(__value: &Self, __d: &mut dyn __deser::ser::Describe) {
                __d.newtype(#type_name);
                #adapter::describe(__value, __d)
            }

            #[inline]
            fn __private_begin<'__a>(__value: &'__a Self, __state: &mut __deser::State)
                -> __deser::__derive::Result<__deser::__derive::Begin<'__a>>
            {
                #adapter::__private_begin(__value, __state)
            }

            #[inline]
            fn __private_is_plain() -> bool {
                #adapter::__private_is_plain()
            }

            #[inline]
            fn __private_is_plain_value(__value: &Self) -> bool {
                #adapter::__private_is_plain_value(__value)
            }

            #[inline]
            fn __private_emit_plain(__value: &Self, __sink: &mut dyn __deser::__derive::PlainSink)
                -> __deser::__derive::Result<()>
            {
                #adapter::__private_emit_plain(__value, __sink)
            }

            #[inline]
            fn __private_plain_cost(__value: &Self, __budget: usize)
                -> __deser::__derive::Option<usize>
            {
                #adapter::__private_plain_cost(__value, __budget)
            }

            #[inline]
            fn __private_slice_as_bytes(__values: &[Self])
                -> __deser::__derive::Option<__deser::__derive::Cow<'_, [__deser::__derive::u8]>>
            {
                #adapter::__private_slice_as_bytes(__values)
            }
        }
    }
}

/// Derive the implementation (as `Serialize` or `DerivedSerialize`).
fn derive_serialize_impl(input: &DeriveInput, attrs: &DeserAttrs) -> CodegenResult<TokenStream> {
    if attrs.transparent {
        if let Data::Struct(Fields::Named(fields)) = &input.data {
            return transparent_struct(input, attrs, fields);
        }
    }
    match &input.data {
        Data::Struct(Fields::Named(fields)) => derive_struct(input, attrs, fields),
        Data::Struct(Fields::Unnamed(fields)) => derive_unnamed_struct(input, attrs, fields),
        Data::Struct(Fields::Unit) => derive_unit_struct(input, attrs),
        Data::Enum(variants) => crate::enums::derive_serialize(input, attrs, variants),
        Data::Union(_) => Err(SpanError::new(
            input.span,
            "unions can only be derived with a container adapter",
        )),
    }
}

/// A transparent struct is serialized like its single non-skipped field.
fn transparent_struct(
    input: &DeriveInput,
    attrs: &DeserAttrs,
    fields: &[Field],
) -> CodegenResult<TokenStream> {
    reject_field_tag(&input.data_fields(), input.span)?;
    let active = active_fields(fields, Direction::Serialize)?;
    let Some((field, field_attrs)) = active.first() else {
        return Err(SpanError::new(
            input.span,
            "transparent structs need exactly one field that is serialized",
        ));
    };
    let member_ident = field
        .ident
        .as_ref()
        .ok_or_else(|| SpanError::new(field.span, "transparent structs need a named field"))?;
    let member = quote! { #member_ident };
    let adapter = field_adapter(&field_attrs, Direction::Serialize);
    Ok(newtype_struct(
        input,
        attrs,
        &member,
        &field.ty,
        adapter.as_ref(),
    ))
}

/// Emit the impl for a struct with named fields.
fn derive_struct(
    input: &DeriveInput,
    attrs: &DeserAttrs,
    fields: &[Field],
) -> CodegenResult<TokenStream> {
    reject_field_tag(&input.data_fields(), input.span)?;
    let ident = &input.ident;
    let generics = generics_tokens_for(input, Direction::Serialize, attrs);
    let (decl, ty_args, where_clause) =
        (&generics.decl, &generics.ty_args, generics.where_clause());
    let bounded_where_clause = where_clause.clone();
    let ser_trait = ser_trait(attrs);
    let type_name = container_name(input, attrs);
    let active = active_fields(fields, Direction::Serialize)?;

    let field_names = active
        .iter()
        .map(|(field, field_attrs)| {
            field
                .ident
                .as_ref()
                .map(|ident| field_name_for(ident, field_attrs, attrs, None, Direction::Serialize))
        })
        .collect::<Option<Vec<_>>>()
        .ok_or_else(|| SpanError::new(input.span, "named fields required"))?;

    let has_flatten = active.iter().any(|(_, a)| a.flatten);
    if has_flatten {
        return flattened_struct(
            input,
            attrs,
            &active,
            &field_names,
            &decl,
            &ty_args,
            &where_clause,
        );
    }

    let mut field_arms = Vec::new();
    let mut plain_arms = Vec::new();
    let mut has_plain = false;
    let mut has_skip_if = false;
    for (index, (field, field_attrs)) in active.iter().enumerate() {
        let name = field.ident.as_ref().unwrap();
        let fieldstr = &field_names[index];
        let skip = match skip_serializing_if(field_attrs) {
            Some(path) => {
                has_skip_if = true;
                quote! { if #path(&self.#name) { return __deser::__derive::StructField::Skip; } }
            }
            None => quote! {},
        };
        let optional_skip = if attrs.skip_serializing_optionals {
            let check = is_optional(
                &field.ty,
                field_adapter(field_attrs, Direction::Serialize).as_ref(),
                quote! { &self.#name },
            );
            quote! { if #check { return __deser::__derive::StructField::Skip; } }
        } else {
            quote! {}
        };
        let handle = serialize_handle(
            &field.ty,
            field_adapter(field_attrs, Direction::Serialize).as_ref(),
            quote! { &self.#name },
        );
        field_arms.push(quote! {
            #index => {
                #skip
                #optional_skip
                __deser::__derive::StructField::Field(#fieldstr, #handle)
            }
        });

        let adapter = field_adapter(field_attrs, Direction::Serialize);
        if adapter.is_some() {
            plain_arms.push(quote! { #index => return __deser::__derive::Ok(__index), });
            continue;
        }
        has_plain = true;
        let mut skips = Vec::new();
        let ty = type_tokens(&field.ty);
        if let Some(path) = skip_serializing_if(field_attrs) {
            skips.push(quote! { #path(&self.#name) });
            has_skip_if = true;
        }
        if attrs.skip_serializing_optionals {
            skips.push(quote! {
                < #ty as __deser::Serialize>::is_optional(&self.#name)
            });
        }
        let emit = quote! {
            __deser::__derive::emit_plain_field(&self.#name, #fieldstr, __sink, __bounded)
        };
        plain_arms.push(if skips.is_empty() {
            quote! { #index => #emit, }
        } else {
            quote! {
                #index => if #(#skips)||* {
                    __deser::__derive::Ok(true)
                } else {
                    #emit
                },
            }
        });
    }

    let emit_plain_fields = if has_plain {
        Some(quote! {
            fn emit_plain_fields(
                &self,
                mut __index: usize,
                __bounded: bool,
                __sink: &mut dyn __deser::__derive::PlainSink,
            ) -> __deser::__derive::Result<usize> {
                loop {
                    let __emitted = match __index {
                        #(#plain_arms)*
                        _ => return __deser::__derive::Ok(__deser::__derive::FIELDS_END),
                    };
                    match __emitted {
                        __deser::__derive::Ok(true) => __index += 1,
                        __deser::__derive::Ok(false) => return __deser::__derive::Ok(__index),
                        __deser::__derive::Err(__err) => return __deser::__derive::Err(__err),
                    }
                }
            }
        })
    } else {
        None
    };

    let shape = if attrs.skip_serializing_optionals || has_skip_if {
        quote! { __deser::ContainerShape::new() }
    } else {
        let len = active.len();
        quote! { __deser::ContainerShape::with_len(#len) }
    };

    Ok(quote! {
        #[automatically_derived]
        impl #decl #ser_trait for #ident #ty_args #bounded_where_clause {
            fn describe(__value: &Self, __d: &mut dyn __deser::ser::Describe) {
                let _ = __value;
                const __FIELDS: &[&str] = &[#(#field_names),*];
                __deser::__derive::describe_struct(__d, #type_name, __FIELDS);
            }

            fn container_shape(__value: &Self) -> __deser::ContainerShape {
                let _ = __value;
                #shape
            }

            fn serialize<'__a>(__value: &'__a Self, __state: &mut __deser::State)
                -> __deser::__derive::Result<__deser::ser::Emit<'__a>>
            {
                __deser::__derive::serialize_indexed(__value, __state)
            }

            #[inline]
            fn __private_begin<'__a>(__value: &'__a Self, __state: &mut __deser::State)
                -> __deser::__derive::Result<__deser::__derive::Begin<'__a>>
            {
                __deser::__derive::Ok(__deser::__derive::Begin::indexed_struct(__value, #shape))
            }
        }

        #[automatically_derived]
        impl #decl __deser::__derive::IndexedStruct for #ident #ty_args #where_clause {
            #[inline(never)]
            fn field(&self, __index: usize) -> __deser::__derive::StructField<'_> {
                match __index {
                    #(#field_arms)*
                    _ => __deser::__derive::StructField::End,
                }
            }

            #emit_plain_fields
        }
    })
}

/// A struct with flattened fields uses a stateful `StructEmitter`.
#[allow(clippy::too_many_arguments)]
fn flattened_struct(
    input: &DeriveInput,
    attrs: &DeserAttrs,
    active: &[(&Field, DeserAttrs)],
    field_names: &[TokenStream],
    decl: &TokenStream,
    ty_args: &TokenStream,
    where_clause: &TokenStream,
) -> CodegenResult<TokenStream> {
    let ident = &input.ident;
    let ser_trait = ser_trait(attrs);
    let type_name = container_name(input, attrs);
    let helper = generics_tokens_for(input, Direction::Serialize, attrs).helper();
    let (helper_decl, helper_ty_args, helper_where) =
        (&helper.decl, &helper.ty_args, helper.where_clause());
    let mut state_handler = Vec::new();
    for (index, (field, field_attrs)) in active.iter().enumerate() {
        let name = field.ident.as_ref().unwrap();
        let fieldstr = &field_names[index];
        let skip = match skip_serializing_if(field_attrs) {
            Some(path) => quote! { if #path(&self.data.#name) { continue; } },
            None => quote! {},
        };
        let optional_skip = if attrs.skip_serializing_optionals {
            let check = is_optional(
                &field.ty,
                field_adapter(field_attrs, Direction::Serialize).as_ref(),
                quote! { &self.data.#name },
            );
            quote! { if #check { continue; } }
        } else {
            quote! {}
        };
        // Flattened fields are checked per nested value: the flattened struct
        // itself is never optional, but its fields (e.g. `None`) can be.
        let nested_optional_skip = if attrs.skip_serializing_optionals {
            quote! {
                if <__deser::ser::SerializeRef<'_> as __deser::Serialize>::is_optional(&__handle.get()) {
                    continue;
                }
            }
        } else {
            quote! {}
        };
        if !field_attrs.flatten {
            let handle = serialize_handle(
                &field.ty,
                field_adapter(field_attrs, Direction::Serialize).as_ref(),
                quote! { &self.data.#name },
            );
            state_handler.push(quote! {
                #index => {
                    self.index = __index + 1;
                    #skip
                    let __handle = #handle;
                    #optional_skip
                    return __deser::__derive::Ok(__deser::__derive::Some((
                        __deser::__derive::Cow::Borrowed(#fieldstr),
                        __handle,
                    )));
                }
            });
            continue;
        }
        let ty = type_tokens(&field.ty);
        let skip = match skip_serializing_if(field_attrs) {
            Some(path) => {
                quote! { if #path(&self.data.#name) { self.index += 1; continue; } }
            }
            None => quote! {},
        };
        state_handler.push(quote! {
            #index => {
                #skip
                if matches!(self.flatten_phase, __FlattenPhase::NeedEmitter) {
                    self.nested_emitter = __deser::__derive::Some(
                        __deser::__derive::FlattenedStruct::new(
                            __deser::ser::SerializeRef::new(&self.data.#name),
                            __state,
                        )?
                    );
                    self.flatten_phase = __FlattenPhase::Emitting;
                }
                match self.nested_emitter.as_mut().unwrap().next(__state)? {
                    __deser::__derive::None => {
                        self.index += 1;
                        self.flatten_phase = __FlattenPhase::NeedEmitter;
                        < #ty as __deser::Serialize>::finish(&self.data.#name, __state)?;
                        continue;
                    }
                    __deser::__derive::Some((__key, __handle)) => {
                        #nested_optional_skip
                        // The borrow checker cannot see that the borrow of the
                        // nested emitter ends here, before the next loop turn.
                        // Same lifetime-to-itself transmute as deser-derive.
                        return __deser::__derive::Ok(__deser::__derive::Some(unsafe {
                            ::core::mem::transmute::<
                                (__deser::__derive::StrCow<'_>, __deser::ser::SerializeHandle<'_>),
                                (__deser::__derive::StrCow<'_>, __deser::ser::SerializeHandle<'_>),
                            >((__key, __handle))
                        }));
                    }
                }
            }
        });
    }

    Ok(quote! {
        #[automatically_derived]
        impl #decl #ser_trait for #ident #ty_args #where_clause {
            #[inline]
            fn __private_begin<'__a>(
                __value: &'__a Self,
                __state: &mut __deser::State,
            ) -> __deser::__derive::Result<__deser::__derive::Begin<'__a>> {
                let __shape = <Self as #ser_trait>::container_shape(__value);
                __deser::__derive::Ok(__deser::__derive::Begin::emit(
                    <Self as #ser_trait>::serialize(__value, __state)?,
                    __shape,
                    false,
                ))
            }

            fn describe(__value: &Self, __d: &mut dyn __deser::ser::Describe) {
                let _ = __value;
                __d.structure(#type_name);
            }

            fn serialize<'__a>(__value: &'__a Self, __state: &mut __deser::State)
                -> __deser::__derive::Result<__deser::ser::Emit<'__a>>
            {
                __deser::__derive::Ok(__deser::ser::Emit::structure(__StructEmitter {
                    data: __value,
                    index: 0,
                    nested_emitter: __deser::__derive::None,
                    flatten_phase: __FlattenPhase::NeedEmitter,
                }, __state))
            }
        }

        /// Explicit phase of a flattened field: create its emitter once, then
        /// yield its fields until it reports `None`.
        enum __FlattenPhase {
            NeedEmitter,
            Emitting,
        }

        struct __StructEmitter #helper_decl #helper_where {
            data: &'__a #ident #ty_args,
            index: usize,
            nested_emitter: __deser::__derive::Option<__deser::__derive::FlattenedStruct<'__a>>,
            flatten_phase: __FlattenPhase,
        }

        #[automatically_derived]
        impl #helper_decl __deser::ser::StructEmitter for __StructEmitter #helper_ty_args #helper_where {
            fn next(&mut self, __state: &mut __deser::State)
                -> __deser::__derive::Result<__deser::__derive::Option<(
                    __deser::__derive::StrCow<'_>,
                    __deser::ser::SerializeHandle<'_>,
                )>>
            {
                #[allow(clippy::never_loop)]
                loop {
                    let __index = self.index;
                    match __index {
                        #(#state_handler)*
                        _ => return __deser::__derive::Ok(__deser::__derive::None),
                    }
                }
            }
        }
    })
}

/// A tuple or unit struct: its representation depends on the number of
/// non-skipped fields.
fn derive_unnamed_struct(
    input: &DeriveInput,
    attrs: &DeserAttrs,
    fields: &[Field],
) -> CodegenResult<TokenStream> {
    let active = active_fields(fields, Direction::Serialize)?;
    match active.len() {
        0 => derive_unit_struct(input, attrs),
        1 => {
            let (field, field_attrs) = &active[0];
            let index = fields
                .iter()
                .position(|f| std::ptr::eq(f, *field))
                .unwrap_or(0);
            let mut lit = Literal::usize_unsuffixed(index);
            lit.set_span(field.span);
            let index_tokens = TokenStream::from(TokenTree::Literal(lit));
            let adapter = field_adapter(field_attrs, Direction::Serialize);
            Ok(newtype_struct(
                input,
                attrs,
                &index_tokens,
                &field.ty,
                adapter.as_ref(),
            ))
        }
        _ => derive_tuple_struct(input, attrs, fields, &active),
    }
}

/// Serialize a struct as the value of its only active field.
pub(crate) fn newtype_struct(
    input: &DeriveInput,
    attrs: &DeserAttrs,
    member: &TokenStream,
    field_ty: &Type,
    adapter: Option<&Type>,
) -> TokenStream {
    let ident = &input.ident;
    let generics = generics_tokens_for(input, Direction::Serialize, attrs);
    let (decl, ty_args) = (&generics.decl, &generics.ty_args);
    let where_clause = generics.where_clause();
    let ser_trait = ser_trait(attrs);
    let type_name = container_name(input, attrs);
    let ser = serialize_impl(field_ty, adapter);
    let value = quote! { & __value.#member };
    quote! {
        #[automatically_derived]
        impl #decl #ser_trait for #ident #ty_args #where_clause {
            fn container_shape(__value: &Self) -> __deser::ContainerShape {
                #ser::container_shape(#value)
            }

            fn describe(__value: &Self, __d: &mut dyn __deser::ser::Describe) {
                __d.newtype(#type_name);
                #ser::describe(#value, __d)
            }

            fn serialize<'__a>(__value: &'__a Self, __state: &mut __deser::State)
                -> __deser::__derive::Result<__deser::ser::Emit<'__a>>
            {
                #ser::serialize(#value, __state)
            }

            fn finish(__value: &Self, __state: &mut __deser::State) -> __deser::__derive::Result<()> {
                #ser::finish(#value, __state)
            }

            fn is_optional(__value: &Self) -> bool {
                #ser::is_optional(#value)
            }

            #[inline]
            fn __private_begin<'__a>(__value: &'__a Self, __state: &mut __deser::State)
                -> __deser::__derive::Result<__deser::__derive::Begin<'__a>>
            {
                #ser::__private_begin(#value, __state)
            }
        }
    }
}

/// Serialize a struct with several unnamed fields as a sequence.
fn derive_tuple_struct(
    input: &DeriveInput,
    attrs: &DeserAttrs,
    all_fields: &[Field],
    fields: &[(&Field, DeserAttrs)],
) -> CodegenResult<TokenStream> {
    let ident = &input.ident;
    let generics = generics_tokens_for(input, Direction::Serialize, attrs);
    let (decl, ty_args) = (&generics.decl, &generics.ty_args);
    let where_clause = generics.where_clause();
    let ser_trait = ser_trait(attrs);
    let type_name = container_name(input, attrs);
    let mut element_arms = Vec::new();
    for (index, (field, field_attrs)) in fields.iter().enumerate() {
        // The emitted sequence index counts only active fields, but the Rust
        // member keeps its original position when earlier fields are skipped.
        let position = all_fields
            .iter()
            .position(|f| std::ptr::eq(f, *field))
            .unwrap_or(index);
        let mut lit = Literal::usize_unsuffixed(position);
        lit.set_span(field.span);
        let member = TokenStream::from(TokenTree::Literal(lit));
        let handle = serialize_handle(
            &field.ty,
            field_adapter(field_attrs, Direction::Serialize).as_ref(),
            quote! { &self.#member },
        );
        element_arms.push(quote! { #index => #handle, });
    }
    let len = fields.len();
    Ok(quote! {
        #[automatically_derived]
        impl #decl #ser_trait for #ident #ty_args #where_clause {
            fn describe(__value: &Self, __d: &mut dyn __deser::ser::Describe) {
                let _ = __value;
                __d.tuple_struct(#type_name);
            }

            fn container_shape(__value: &Self) -> __deser::ContainerShape {
                let _ = __value;
                __deser::ContainerShape::with_len(#len)
            }

            fn serialize<'__a>(__value: &'__a Self, __state: &mut __deser::State)
                -> __deser::__derive::Result<__deser::ser::Emit<'__a>>
            {
                __deser::__derive::Ok(__deser::ser::Emit::seq(
                    __deser::__derive::IndexedSeqEmitter::new(__value), __state))
            }

            #[inline]
            fn __private_begin<'__a>(__value: &'__a Self, __state: &mut __deser::State)
                -> __deser::__derive::Result<__deser::__derive::Begin<'__a>>
            {
                __deser::__derive::Ok(__deser::__derive::Begin::indexed_seq(
                    __value, __deser::ContainerShape::with_len(#len)))
            }
        }

        #[automatically_derived]
        impl #decl __deser::__derive::IndexedSeq for #ident #ty_args #where_clause {
            fn element(&self, __index: usize, __state: &mut __deser::State)
                -> __deser::__derive::Result<__deser::__derive::Option<__deser::ser::SerializeHandle<'_>>>
            {
                __deser::__derive::Ok(__deser::__derive::Some(match __index {
                    #(#element_arms)*
                    _ => return __deser::__derive::Ok(__deser::__derive::None),
                }))
            }
        }
    })
}

/// Serialize a unit struct (or a struct with no active fields) as null.
fn derive_unit_struct(input: &DeriveInput, attrs: &DeserAttrs) -> CodegenResult<TokenStream> {
    let ident = &input.ident;
    let generics = generics_tokens_for(input, Direction::Serialize, attrs);
    let (decl, ty_args) = (&generics.decl, &generics.ty_args);
    let where_clause = generics.where_clause();
    let ser_trait = ser_trait(attrs);
    let type_name = container_name(input, attrs);
    let begin = begin_without_finish(&ser_trait, &type_name);
    Ok(quote! {
        #[automatically_derived]
        impl #decl #ser_trait for #ident #ty_args #where_clause {
            #begin

            fn container_shape(__value: &Self) -> __deser::ContainerShape {
                let _ = __value;
                __deser::ContainerShape::new()
            }

            fn serialize<'__a>(__value: &'__a Self, __state: &mut __deser::State)
                -> __deser::__derive::Result<__deser::ser::Emit<'__a>>
            {
                let _ = __value;
                let _ = __state;
                __deser::__derive::Ok(__deser::ser::Emit::Atom(__deser::Atom::Null))
            }
        }
    })
}

/// Expose the data of the input for the field-tag validation helper.
trait DataFields {
    fn data_fields(&self) -> Fields;
}

impl DataFields for DeriveInput {
    fn data_fields(&self) -> Fields {
        match &self.data {
            Data::Struct(fields) => fields.clone(),
            Data::Enum(_) => Fields::Unit,
            Data::Union(fields) => fields.clone(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use winnow_syn::derive::derive_input;

    fn derive(src: &str) -> TokenStream {
        let input = derive_input(src.parse().unwrap()).unwrap();
        let mut attrs = container_attrs(&input.attrs, input.span).unwrap();
        derive_serialize(&input, &mut attrs).unwrap()
    }

    #[test]
    fn tuple_struct_sequence() {
        let tokens = derive("struct Pair(u8, pub String);").to_string();
        assert!(tokens.contains("__deser :: ser :: Emit :: seq"));
        assert!(tokens.contains("__deser :: __derive :: IndexedSeq for Pair"));
        assert!(tokens.contains("__deser :: ContainerShape :: with_len (2usize)"));
    }

    #[test]
    fn unit_struct_null() {
        let tokens = derive("struct Marker;").to_string();
        assert!(tokens.contains("Emit :: Atom (__deser :: Atom :: Null)"));
        assert!(tokens.contains("__d . unit_struct"));
    }

    #[test]
    fn newtype_forwards_to_field() {
        let tokens = derive("struct Wrapper(u32);").to_string();
        assert!(tokens.contains("< u32 as __deser :: Serialize >"));
        assert!(tokens.contains("__d . newtype"));
    }

    #[test]
    fn flatten_uses_emitter() {
        let tokens = derive(
            r#"
            struct Outer {
                head: u8,
                #[deser(flatten)]
                inner: Inner,
            }
        "#,
        )
        .to_string();
        assert!(tokens.contains("__StructEmitter"));
        assert!(tokens.contains("FlattenedStruct :: new"));
        assert!(tokens.contains("__deser :: ser :: StructEmitter"));
    }

    #[test]
    fn container_adapter_forwards() {
        let tokens = derive("#[deser(as = adapters::Wrap<_>)] struct S { a: u8 }").to_string();
        assert!(tokens.contains("__deser :: __derive :: DerivedSerialize for S"));
        assert!(
            tokens.contains(
                "Wrap < __deser :: adapters :: Derived > as __deser :: Serialize < Self >"
            )
        );
    }

    #[test]
    fn transparent_named_struct() {
        let tokens =
            derive("#[deser(transparent)] struct Id { #[deser(skip)] n: u8, value: String }")
                .to_string();
        assert!(tokens.contains("< String as __deser :: Serialize >"));
        assert!(tokens.contains("__d . newtype"));
    }
}
