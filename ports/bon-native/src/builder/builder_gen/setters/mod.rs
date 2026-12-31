use super::member::{SetterClosure, WithConfig};
use super::{BuilderGenCtx, NamedMember};
use crate::parsing::ItemSigConfig;
use crate::util::prelude::*;
use std::iter;
use winnow_syn::Ident;
use winnow_syn::ty::Type;

pub(crate) struct SettersCtx<'a> {
    base: &'a BuilderGenCtx,
    member: &'a NamedMember,
}

impl<'a> SettersCtx<'a> {
    pub(crate) fn new(base: &'a BuilderGenCtx, member: &'a NamedMember) -> Self {
        Self { base, member }
    }

    pub(crate) fn setter_methods(&self) -> Result<TokenStream> {
        match SettersItems::new(self)? {
            SettersItems::Required(item) => self.setter_for_required_member(item),
            SettersItems::Optional(setters) => self.setters_for_optional_member(setters),
        }
    }

    fn setter_for_required_member(&self, item: SetterItem) -> Result<TokenStream> {
        let inputs;
        let expr;

        let member_type = self.member.ty.norm.as_ref();

        if let Some(with) = &self.member.config.with {
            inputs = self.underlying_inputs_from_with(with)?;
            expr = self.member_expr_from_with(with);
        } else if self.member.config.into.is_present() {
            inputs = vec![(pat_ident("value"), quote!(impl Into<#member_type>), None)];
            expr = quote!(Into::into(value));
        } else {
            inputs = vec![(pat_ident("value"), member_type.to_token_stream(), None)];
            expr = quote!(value);
        }

        let body = SetterBody::SetMember {
            expr: quote!(::core::option::Option::Some(#expr)),
        };

        Ok(self.setter_method(Setter {
            item,
            imp: SetterImpl { inputs, body },
        }))
    }

    fn setters_for_optional_member(&self, items: OptionalSettersItems) -> Result<TokenStream> {
        if let Some(with) = &self.member.config.with {
            return self.setters_for_optional_member_having_with(with, items);
        }

        let underlying_ty = self.member.underlying_norm_ty();
        let some_fn_ty = if self.member.config.into.is_present() {
            quote!(impl Into<#underlying_ty>)
        } else {
            underlying_ty.to_token_stream()
        };

        let some_fn = Setter {
            item: items.some_fn,
            imp: SetterImpl {
                inputs: vec![(pat_ident("value"), some_fn_ty.clone(), None)],
                body: SetterBody::Forward {
                    body: {
                        let option_fn_name = &items.option_fn.name;
                        quote! {
                            self.#option_fn_name(Some(value))
                        }
                    },
                },
            },
        };

        let option_fn = Setter {
            item: items.option_fn,
            imp: SetterImpl {
                inputs: vec![(pat_ident("value"), quote!(Option<#some_fn_ty>), None)],
                body: SetterBody::SetMember {
                    expr: if self.member.config.into.is_present() {
                        quote! {
                            Option::map(value, Into::into)
                        }
                    } else {
                        quote!(value)
                    },
                },
            },
        };

        Ok([self.setter_method(some_fn), self.setter_method(option_fn)].concat())
    }

    fn setters_for_optional_member_having_with(
        &self,
        with: &WithConfig,
        items: OptionalSettersItems,
    ) -> Result<TokenStream> {
        let inputs = self.underlying_inputs_from_with(with)?;

        let idents = inputs
            .iter()
            .map(|(pat, _, _)| {
                let winnow_syn::pat::PatKind::Ident(binding) = &pat.kind else {
                    return Err(err!(
                        &pat.span(),
                        "expected a simple identifier pattern for a setter input"
                    ));
                };
                Ok(&binding.ident)
            })
            .collect::<Result<Vec<_>>>()?;

        // If the closure accepts just a single input avoid wrapping it
        // in a tuple in the `option_fn` setter.
        let tuple_if_many = |val: TokenStream| -> TokenStream {
            if inputs.len() == 1 {
                val
            } else {
                quote!((#val))
            }
        };

        let ident_maybe_tuple = tuple_if_many(quote!( #( #idents ),* ));

        let some_fn = Setter {
            item: items.some_fn,
            imp: SetterImpl {
                inputs: inputs.clone(),
                body: SetterBody::Forward {
                    body: {
                        let option_fn_name = &items.option_fn.name;
                        quote! {
                            self.#option_fn_name(Some(#ident_maybe_tuple))
                        }
                    },
                },
            },
        };

        let option_fn_impl = SetterImpl {
            inputs: {
                let input_types = inputs.iter().map(|(_, tokens, ty)| {
                    ty.as_ref()
                        .map(|ty| ty.to_token_stream())
                        .unwrap_or_else(|| tokens.clone())
                });
                let input_types = tuple_if_many(quote!(#( #input_types, )*));

                vec![(pat_ident("value"), quote!(Option<#input_types>), None)]
            },
            body: SetterBody::SetMember {
                expr: {
                    let expr = self.member_expr_from_with(with);
                    quote! {
                        // Not using `Option::map` here because the `#expr`
                        // can contain a `?` operator for a fallible operation.
                        match value {
                            Some(#ident_maybe_tuple) => Some(#expr),
                            None => None,
                        }
                    }
                },
            },
        };

        let option_fn = Setter {
            item: items.option_fn,
            imp: option_fn_impl,
        };

        Ok([self.setter_method(some_fn), self.setter_method(option_fn)].concat())
    }

    /// This method is reused between the setter for the required member and
    /// the `some_fn` setter for the optional member.
    ///
    /// We intentionally keep the name and signature of the setter method
    /// for an optional member that accepts the value under the option the
    /// same as the setter method for the required member to keep the API
    /// of the builder compatible when a required member becomes optional.
    /// To be able to explicitly pass an `Option` value to the setter method
    /// users need to use the `maybe_{member_ident}` method.
    fn underlying_inputs_from_with(
        &self,
        with: &WithConfig,
    ) -> Result<Vec<(winnow_syn::pat::Pat, TokenStream, Option<Type>)>> {
        let inputs = match with {
            WithConfig::Closure(closure) => closure
                .inputs
                .iter()
                .map(|input| {
                    (
                        input.pat.clone(),
                        input
                            .ty_tokens
                            .clone()
                            .unwrap_or_else(|| input.ty.to_token_stream()),
                        Some((*input.ty).clone()),
                    )
                })
                .collect(),
            WithConfig::Some(some) => {
                let input_ty = self
                    .member
                    .underlying_norm_ty()
                    .option_type_param()
                    .ok_or_else(|| {
                        if self.member.ty.norm.is_option() {
                            err!(
                                some,
                                "the underlying type of this member is not `Option`; \
                                by default, members of type `Option` are optional and their \
                                'underlying type' is the type under the `Option`; \
                                you might be missing #[builder(required)]` annotation \
                                for this member"
                            )
                        } else {
                            err!(
                                &self.member.underlying_norm_ty(),
                                "`with = Some` only works for members with the underlying \
                                 type of `Option`;"
                            )
                        }
                    })?;

                vec![(pat_ident("value"), input_ty.to_token_stream(), None)]
            }
            WithConfig::FromIter(from_iter) => {
                let collection_ty = self.member.underlying_norm_ty();

                let well_known_single_arg_suffixes = ["Vec", "Set", "Deque", "Heap", "List"];

                let err = || {
                    let mut from_iter_path = quote!(#from_iter).to_string();
                    from_iter_path.retain(|c| !c.is_whitespace());

                    err!(
                        collection_ty,
                        "the underlying type of this member is not a known collection type; \
                        only a collection type that matches the following patterns will be \
                        accepted by `#[builder(with = {from_iter_path})], where * at \
                        the beginning means the collection type may start with any prefix:\n\
                        - *Map<K, V>\n\
                        {}",
                        well_known_single_arg_suffixes
                            .iter()
                            .map(|suffix| { format!("- *{suffix}<T>") })
                            .join("\n")
                    )
                };

                let path = collection_ty.as_path_no_qself().ok_or_else(err)?;

                let last_segment = path.segments.last().ok_or_else(err)?;
                let args = &last_segment.args.args;

                let last_segment_ident_str = last_segment.ident.to_string();

                let item_ty = if well_known_single_arg_suffixes
                    .iter()
                    .any(|suffix| last_segment_ident_str.ends_with(suffix))
                {
                    // We don't compare for `len == 1` because there may be an optional last
                    // type argument for the allocator
                    if args.is_empty() {
                        return Err(err());
                    }

                    let arg = args.first().ok_or_else(err)?;

                    quote!(#arg)
                } else if last_segment_ident_str.ends_with("Map") {
                    // We don't compare for `len == 2` because there may be an optional last
                    // type argument for the allocator
                    if args.len() < 2 {
                        return Err(err());
                    }

                    let mut args = args.iter();
                    let key = args.next().ok_or_else(err)?;
                    let value = args.next().ok_or_else(err)?;

                    quote!((#key, #value))
                } else {
                    return Err(err());
                };

                vec![(
                    pat_ident("iter"),
                    quote!(impl IntoIterator<Item = #item_ty>),
                    None,
                )]
            }
        };

        Ok(inputs)
    }

    fn member_expr_from_with(&self, with: &WithConfig) -> TokenStream {
        match with {
            WithConfig::Closure(closure) => self.member_expr_from_with_closure(with, closure),
            WithConfig::Some(some) => quote!(#some(value)),
            WithConfig::FromIter(from_iter) => quote!(#from_iter(iter)),
        }
    }

    fn member_expr_from_with_closure(
        &self,
        with: &WithConfig,
        closure: &SetterClosure,
    ) -> TokenStream {
        let body_ast = &closure.body;
        let body: TokenStream = closure
            .body_tokens
            .clone()
            .unwrap_or_else(|| body_ast.to_token_stream());

        let ty = self.member.underlying_norm_ty().to_token_stream();

        let output = Self::maybe_wrap_in_result(with, ty);

        // Closures aren't supported in `const` contexts at the time of this writing
        // (Rust 1.86.0), so we don't wrap it in a closure but we require the expression
        // to be simple so that it doesn't break out of the surrounding scope.
        // Search for `require_embeddable_const_expr` for more.
        if self.base.const_.is_some() {
            let body = quote! {{
                let value: #output = #body;
                value
            }};

            if closure.output.is_none() {
                return body;
            }

            return quote! {
                match #body {
                    Ok(value) => value,
                    Err(err) => return Err(err),
                }
            };
        }

        // Avoid wrapping the body in a block if it's already a block.
        let body = if matches!(body_ast.as_ref(), winnow_syn::expr::Expr::Block(_)) {
            body
        } else {
            quote!({ #body })
        };

        let question_mark = closure
            .output
            .is_some()
            .then(|| quote_spanned!(Span::call_site()=> ?));

        quote! {
            (move || -> #output #body)() #question_mark
        }
    }

    fn maybe_wrap_in_result(with: &WithConfig, ty: TokenStream) -> TokenStream {
        let closure = match with {
            WithConfig::Closure(closure) => closure,
            _ => return ty,
        };

        let output = match closure.output.as_ref() {
            Some(output) => output,
            None => return ty,
        };
        let result_path = &output.result_path;
        let err_ty = output.err_ty.iter();
        quote! {
            #result_path< #ty #(, #err_ty )* >
        }
    }

    fn setter_method(&self, setter: Setter) -> TokenStream {
        let Setter { item, imp } = setter;

        let maybe_mut = match imp.body {
            SetterBody::Forward { .. } => None,
            SetterBody::SetMember { .. } => Some(quote_spanned!(Span::call_site()=> mut)),
        };

        let body = match imp.body {
            SetterBody::Forward { body } => body,
            SetterBody::SetMember { expr } => {
                let mut output = if !self.member.is_stateful() {
                    quote! {
                        self
                    }
                } else {
                    let builder_ident = &self.base.builder_type.ident;

                    let maybe_receiver_field = self.base.receiver().map(|receiver| {
                        let ident = &receiver.field_ident;
                        quote!(#ident: self.#ident,)
                    });

                    let start_fn_args_fields_idents =
                        self.base.start_fn_args().map(|member| &member.ident);

                    let custom_fields_idents = self.base.custom_fields().map(|field| &field.ident);

                    quote! {
                        #builder_ident {
                            __unsafe_private_phantom: ::core::marker::PhantomData,
                            #( #custom_fields_idents: self.#custom_fields_idents, )*
                            #maybe_receiver_field
                            #( #start_fn_args_fields_idents: self.#start_fn_args_fields_idents, )*
                            __unsafe_private_named: self.__unsafe_private_named,
                        }
                    }
                };

                let result_output = self
                    .member
                    .config
                    .with
                    .as_ref()
                    .and_then(|with| with.as_closure()?.output.as_ref());

                if let Some(result_output) = result_output {
                    let result_path = &result_output.result_path;
                    output = quote!(#result_path::Ok(#output));
                }

                let index = &self.member.index;
                quote! {
                    self.__unsafe_private_named.#index = #expr;
                    #output
                }
            }
        };

        let state_mod = &self.base.state_mod.ident;

        let mut return_type = if !self.member.is_stateful() {
            quote! { Self }
        } else {
            let state_transition = format_ident!("Set{}", self.member.name.pascal_str);
            let builder_ident = &self.base.builder_type.ident;
            let generic_args = &self.base.generics.args;
            let state_var = &self.base.state_var;

            quote! {
                #builder_ident<#(#generic_args,)* #state_mod::#state_transition<#state_var>>
            }
        };

        if let Some(with) = &self.member.config.with {
            return_type = Self::maybe_wrap_in_result(with, return_type);
        }

        let where_clause = (!self.member.config.overwritable.is_present()).then(|| {
            let state_var = &self.base.state_var;
            let member_pascal = &self.member.name.pascal;
            quote! {
                where #state_var::#member_pascal: #state_mod::IsUnset,
            }
        });

        let SetterItem { name, vis, docs } = item;
        let pats = imp.inputs.iter().map(|(pat, _, _)| pat);
        let types = imp.inputs.iter().map(|(_, tokens, _)| tokens);
        let const_ = self
            .base
            .const_
            .map(|const_| quote_spanned!(const_=> const));
        let fn_modifiers = self.member.respan(quote!(#vis #const_));

        // It's important to keep the span of `self` the same across all
        // references to it. Otherwise `self`s that have different spans will
        // be treated as totally different symbols due to the hygiene rules.
        let self_ = quote!(self);

        quote_spanned! {self.member.span=>
            #( #docs )*
            #[inline(always)]
            #(#fn_modifiers)* fn #name(#maybe_mut #self_, #( #pats: #types ),*) -> #return_type
            #where_clause
            {
                #body
            }
        }
    }
}

struct Setter {
    item: SetterItem,
    imp: SetterImpl,
}

struct SetterImpl {
    /// The tokens are what `setter_method` emits. The AST is kept only for
    /// closure inputs, whose retained tokens can differ from the AST emission
    /// that `setters_for_optional_member_having_with` interpolates.
    inputs: Vec<(winnow_syn::pat::Pat, TokenStream, Option<Type>)>,
    body: SetterBody,
}

enum SetterBody {
    /// The setter forwards the call to another method.
    Forward { body: TokenStream },

    /// The setter sets the member as usual and transitions the builder state.
    SetMember { expr: TokenStream },
}

enum SettersItems {
    Required(SetterItem),
    Optional(OptionalSettersItems),
}

struct OptionalSettersItems {
    some_fn: SetterItem,
    option_fn: SetterItem,
}

struct SetterItem {
    name: proc_macro2::Ident,
    vis: winnow_syn::derive::Visibility,
    docs: Vec<winnow_syn::meta::Attribute>,
}

impl SettersItems {
    fn new(ctx: &SettersCtx<'_>) -> Result<Self> {
        let SettersCtx { member, base } = ctx;
        let builder_type_vis = base.builder_type.vis.clone();

        let config = member.config.setters.as_ref();

        let common_name = config.and_then(|config| config.name.as_deref());
        let common_vis = config.and_then(|config| config.vis.as_deref());
        let common_docs =
            config.and_then(|config| config.doc.content.as_deref().map(Vec::as_slice));

        let doc = |docs: &str| iter::once(winnow_syn::attrs::doc_attribute(docs));

        if member.is_required() {
            let docs = common_docs.unwrap_or(&member.docs);

            let header = "_**Required.**_\n\n";

            let docs = doc(header).chain(docs.iter().cloned()).collect();

            return Ok(Self::Required(SetterItem {
                name: common_name.unwrap_or(&member.name.snake).clone(),
                vis: match common_vis {
                    Some(vis) => vis.clone(),
                    None => builder_type_vis.clone(),
                },
                docs,
            }));
        }

        let some_fn = config.and_then(|config| config.fns.some_fn.as_deref());
        let some_fn_name = some_fn
            .and_then(ItemSigConfig::name)
            .or(common_name)
            .unwrap_or(&member.name.snake)
            .clone();

        let option_fn = config.and_then(|config| config.fns.option_fn.as_deref());
        let option_fn_name = option_fn
            .and_then(ItemSigConfig::name)
            .cloned()
            .unwrap_or_else(|| {
                let base_name = common_name.unwrap_or(&member.name.snake);
                // It's important to preserve the original identifier span
                // to make IDE's "go to definition" work correctly. It's so
                // important that this doesn't use `format_ident!`, but rather
                // `proc_macro2::Ident::new` to set the span of the `Ident` explicitly.
                proc_macro2::Ident::new(
                    &format!("maybe_{}", base_name.raw_name()),
                    base_name.span(),
                )
            });

        let default = member.config.default.as_deref().and_then(|default| {
            if let Some(setters) = &member.config.setters
                && let Some(default) = &setters.doc.default
                && default.skip.is_present()
            {
                return None;
            }

            let default = default
                .as_ref()
                .map(ToTokens::to_token_stream)
                .or_else(|| well_known_default(&member.ty.norm))
                .unwrap_or_else(|| {
                    let ty = &member.ty.norm;
                    quote!(<#ty as Default>::default())
                });

            Some(
                winnow_syn::expr::parse_expr(default.clone())
                    .map(|expr| winnow_syn::pretty::to_pretty_string(&expr))
                    .unwrap_or_else(|_| default.to_string()),
            )
        });

        let default = default.as_deref();

        // FIXME: the docs shouldn't reference the companion setter if that
        // setter has a lower visibility.
        let some_fn_docs = some_fn
            .and_then(ItemSigConfig::docs)
            .or(common_docs)
            .unwrap_or(&member.docs);

        let some_fn_docs =
            optional_setter_docs(default, &some_fn_name, &option_fn_name, some_fn_docs);

        let option_fn_docs = option_fn
            .and_then(ItemSigConfig::docs)
            .or(common_docs)
            .unwrap_or(&member.docs);

        let option_fn_docs =
            optional_setter_docs(default, &some_fn_name, &option_fn_name, option_fn_docs);

        let some_fn = SetterItem {
            name: some_fn_name,
            vis: match some_fn.and_then(ItemSigConfig::vis).or(common_vis) {
                Some(vis) => vis.clone(),
                None => builder_type_vis.clone(),
            },

            docs: some_fn_docs,
        };

        let option_fn = config.and_then(|config| config.fns.option_fn.as_deref());
        let option_fn = SetterItem {
            name: option_fn_name,

            vis: match option_fn.and_then(ItemSigConfig::vis).or(common_vis) {
                Some(vis) => vis.clone(),
                None => builder_type_vis.clone(),
            },

            docs: option_fn_docs,
        };

        Ok(Self::Optional(OptionalSettersItems { some_fn, option_fn }))
    }
}

fn optional_setter_docs(
    default: Option<&str>,
    some_fn: &proc_macro2::Ident,
    option_fn: &proc_macro2::Ident,
    doc_comments: &[winnow_syn::meta::Attribute],
) -> Vec<winnow_syn::meta::Attribute> {
    let header = format!(
        "_**Optional** ([Some](Self::{some_fn}()) / [Option](Self::{option_fn}()) setters)._"
    );

    let mut attrs = vec![winnow_syn::attrs::doc_attribute(&header)];

    if let Some(default) = default {
        let sep = if doc_comments.is_empty() { "" } else { "\n\n" };

        if default.contains('\n') || default.len() > 80 {
            // `no_doctest` helps to avoid interpreting the code block as
            // an "ignored but still runnable" doc test. See details:
            // - bon issue: https://github.com/elastio/bon/issues/359
            // - rust issue: https://github.com/rust-lang/rust/issues/63193
            let tail = format!("\n{default}\n````{sep}");
            // Both literals are fixed and valid; no user input reaches them.
            attrs.extend([
                winnow_syn::attrs::doc_attribute(" _**Default:**_\n"),
                winnow_syn::attrs::parse_attribute(
                    quote!(#[cfg_attr(doctest, doc = "````no_doctest")]),
                )
                .expect("BUG: the fixed attribute literal is valid"),
                winnow_syn::attrs::parse_attribute(quote!(#[cfg_attr(not(doctest), doc = "````")]))
                    .expect("BUG: the fixed attribute literal is valid"),
                winnow_syn::attrs::doc_attribute(&tail),
            ]);
        } else {
            let doc = format!(" _**Default:**_ ```{default}```.{sep}");
            attrs.push(winnow_syn::attrs::doc_attribute(&doc));
        }
    }

    attrs.extend(doc_comments.iter().cloned());
    attrs
}

fn well_known_default(ty: &Type) -> Option<TokenStream> {
    let path = match ty {
        Type::Path(path) if path.qself.is_none() => path,
        _ => return None,
    };

    let ident = path.get_ident()?.to_string();

    let value = match ident.as_str() {
        "u8" | "u16" | "u32" | "u64" | "u128" | "usize" | "i8" | "i16" | "i32" | "i64" | "i128"
        | "isize" => quote!(0),
        "f32" | "f64" => quote!(0.0),
        "bool" => quote!(false),
        "char" => quote!('\0'),
        "String" => quote!(""),
        _ => return None,
    };

    Some(value)
}

fn pat_ident(ident_name: &'static str) -> winnow_syn::pat::Pat {
    let span = Span::call_site();
    winnow_syn::pat::Pat {
        kind: winnow_syn::pat::PatKind::Ident(winnow_syn::pat::Binding {
            by_ref: false,
            ref_span: None,
            mutable: false,
            mut_span: None,
            ident: Ident::new(ident_name, span),
            subpat: None,
            span,
        }),
        span,
    }
}
