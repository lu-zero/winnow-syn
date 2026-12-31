use super::models::FinishFnParams;
use super::top_level_config::TopLevelConfig;
use super::{
    AssocMethodCtxParams, BuilderGenCtx, FinishFnBody, Generics, Member, MemberOrigin, RawMember,
};
use crate::builder::builder_gen::models::{BuilderGenCtxParams, BuilderTypeParams, StartFnParams};
use crate::normalization::{GenericsNamespace, SyntaxVariant};
use crate::parsing::{ItemSigConfig, SpannedKey};
use crate::util::prelude::*;
use std::borrow::Cow;
use winnow_syn::Ident;
use winnow_syn::derive::{Data, DeriveInput, Fields};
use winnow_syn::generics::GenericParam;
use winnow_syn::path::{GenericArgs, Path, PathSegment};
use winnow_syn::ty::Type;

fn parse_top_level_config(item_struct: &DeriveInput) -> Result<TopLevelConfig> {
    let configs = item_struct
        .attrs
        .iter()
        .filter(|attr| attr.path() == "builder")
        .map(|attr| {
            if attr.args().is_none() && matches!(attr.kind(), winnow_syn::attrs::AttrKind::Value(_))
            {
                bail!(
                    &attr.span(),
                    "`#[builder = ...]` syntax is unsupported; use `#[builder(...)]` instead"
                );
            }

            match attr.args() {
                Some(args) if !args.is_empty() => Ok(args.iter().cloned().collect()),
                Some(_) => bail!(
                    &crate::parsing::attr_delim_join_span(attr),
                    "expected parameters in parentheses"
                ),
                None => bail!(
                    &attr.path_ast().span,
                    "this empty `#[builder]` attribute is redundant; remove it"
                ),
            }
        })
        .collect::<Result<Vec<_>>>()?;

    TopLevelConfig::parse_for_struct(configs)
}

pub(crate) struct StructInputCtx {
    struct_item: SyntaxVariant<DeriveInput>,
    config: TopLevelConfig,
    struct_ty: Type,
}

impl StructInputCtx {
    pub(crate) fn new(orig_struct: DeriveInput) -> Result<Self> {
        let params = parse_top_level_config(&orig_struct)?;

        let generic_args: Vec<_> = orig_struct
            .generics
            .params
            .iter()
            .map(GenericParam::to_generic_argument)
            .collect();
        let struct_ident = orig_struct.ident.clone();
        let struct_ty = Type::Path(Path {
            leading_colon: false,
            qself: None,
            segments: vec![PathSegment {
                ident: struct_ident,
                args: GenericArgs {
                    bracketed: !generic_args.is_empty(),
                    args: generic_args,
                    ..GenericArgs::default()
                },
            }],
        });

        let mut norm_struct = orig_struct.clone();

        // Structs are free to use `Self` inside of their trait bounds and any
        // internal type contexts. However, when copying these bounds to the
        // builder struct and its impl blocks we need to get rid of `Self`
        // references and replace them with the actual struct type.
        crate::normalization::NormalizeSelfTy {
            self_ty: &struct_ty,
        }
        .visit_derive_input_mut(&mut norm_struct)?;

        let struct_item = SyntaxVariant {
            orig: orig_struct,
            norm: norm_struct,
        };

        Ok(Self {
            struct_item,
            config: params,
            struct_ty,
        })
    }

    pub(crate) fn into_builder_gen_ctx(self) -> Result<BuilderGenCtx> {
        let fields = self
            .struct_item
            .apply_ref(|struct_item| match &struct_item.data {
                Data::Struct(Fields::Named(fields)) => Ok(fields),
                _ => {
                    bail!(
                        &struct_item.keyword_span,
                        "Only structs with named fields are supported"
                    )
                }
            });

        let norm_fields = fields.norm?;
        let orig_fields = fields.orig?;

        let members = norm_fields
            .iter()
            .zip(orig_fields)
            .map(|(norm_field, orig_field)| {
                let ident = norm_field.ident.clone().ok_or_else(|| {
                    err!(
                        &norm_field.span,
                        "only structs with named fields are supported"
                    )
                })?;

                let ty = SyntaxVariant {
                    norm: Box::new(norm_field.ty.clone()),
                    orig: Box::new(orig_field.ty.clone()),
                };

                Ok(RawMember {
                    attrs: norm_field.attrs.clone(),
                    ident,
                    ty,
                    ty_tokens: Some(orig_field.ty_tokens.clone()),
                    span: orig_field
                        .ident
                        .as_ref()
                        .map(Ident::span)
                        .unwrap_or(orig_field.span),
                })
            })
            .collect::<Result<Vec<_>>>()?;

        let members = Member::from_raw(&self.config, MemberOrigin::StructField, members)?;

        let generics = Generics::new(
            self.struct_item.norm.generics.params.clone(),
            self.struct_item.norm.generics.where_clause.clone(),
        );

        let finish_fn_body = StructLiteralBody {
            struct_ident: self.struct_item.norm.ident.clone(),
        };

        let ItemSigConfig {
            name: start_fn_ident,
            vis: start_fn_vis,
            docs: start_fn_docs,
        } = self.config.start_fn;

        let start_fn_ident = start_fn_ident
            .map(SpannedKey::into_value)
            .unwrap_or_else(|| Ident::new("builder", self.struct_item.norm.ident.span()));

        let ItemSigConfig {
            name: finish_fn_ident,
            vis: finish_fn_vis,
            docs: finish_fn_docs,
        } = self.config.finish_fn;

        let finish_fn_ident = finish_fn_ident
            .map(SpannedKey::into_value)
            .unwrap_or_else(|| Ident::new("build", start_fn_ident.span()));

        let finish_fn = FinishFnParams {
            ident: finish_fn_ident,
            vis: finish_fn_vis.map(SpannedKey::into_value),
            unsafety: None,
            asyncness: None,
            special_attrs: vec![winnow_syn::attrs::parse_attribute(quote! {
                #[must_use = "building a struct without using it is likely a bug"]
            })?],
            body: Box::new(finish_fn_body),
            output: Some(self.struct_ty.clone()),
            attrs: finish_fn_docs
                .map(SpannedKey::into_value)
                .unwrap_or_else(|| {
                    vec![winnow_syn::attrs::doc_attribute(
                        " Finish building and return the requested object",
                    )]
                }),
        };

        let start_fn_docs = start_fn_docs
            .map(SpannedKey::into_value)
            .unwrap_or_else(|| {
                let docs = format!(
                    "Create an instance of [`{}`] using the builder syntax",
                    self.struct_item.norm.ident
                );

                vec![winnow_syn::attrs::doc_attribute(&docs)]
            });

        let start_fn = StartFnParams {
            ident: start_fn_ident,
            vis: start_fn_vis.map(SpannedKey::into_value),
            docs: start_fn_docs,
            generics: None,
            span: None,
        };

        let assoc_method_ctx = Some(AssocMethodCtxParams {
            self_ty: Box::new(self.struct_ty.clone()),
            receiver: None,
        });

        let allow_attrs = self
            .struct_item
            .norm
            .attrs
            .iter()
            .filter_map(|attr| attr.to_allow())
            .collect();

        let builder_type = {
            let ItemSigConfig { name, vis, docs } = self.config.builder_type;

            let builder_ident = name.map(SpannedKey::into_value).unwrap_or_else(|| {
                format_ident!("{}Builder", self.struct_item.norm.ident.raw_name())
            });

            BuilderTypeParams {
                derives: self.config.derive,
                ident: builder_ident,
                docs: docs.map(SpannedKey::into_value),
                vis: vis.map(SpannedKey::into_value),
            }
        };

        let mut namespace = GenericsNamespace::default();
        namespace.visit_derive_input(&self.struct_item.orig);

        let generics_config = self.config.generics.map(SpannedKey::into_value);

        BuilderGenCtx::new(BuilderGenCtxParams {
            bon: self.config.bon,
            namespace: Cow::Owned(namespace),
            members,

            allow_attrs,

            const_: self.config.const_,
            on: self.config.on,

            assoc_method_ctx,
            generics,
            generics_config,
            orig_item_vis: winnow_syn::derive::visibility_from_tokens(
                self.struct_item.norm.vis.clone(),
            )?,

            builder_type,
            state_mod: self.config.state_mod,
            start_fn,
            finish_fn,
        })
    }
}

struct StructLiteralBody {
    struct_ident: Ident,
}

impl FinishFnBody for StructLiteralBody {
    fn generate(&self, ctx: &BuilderGenCtx) -> TokenStream {
        let Self { struct_ident } = self;

        // The variables with values of members are in scope for this expression.
        let member_vars = ctx.members.iter().map(Member::orig_ident);

        quote! {
            #struct_ident {
                #(#member_vars,)*
            }
        }
    }
}
