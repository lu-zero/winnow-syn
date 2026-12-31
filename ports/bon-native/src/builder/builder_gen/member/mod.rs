mod config;
mod into_conversion;
mod named;

pub(crate) use config::*;
pub(crate) use named::*;

use super::TopLevelConfig;
use super::top_level_config::OnConfig;
use crate::normalization::SyntaxVariant;
use crate::util::prelude::*;
use config::MemberConfig;
use std::fmt;
use winnow_syn::meta::FromAttributes;
use winnow_syn::ty::Type;

#[derive(Debug, Clone, Copy)]
pub(crate) enum MemberOrigin {
    FnArg,
    StructField,
}

impl fmt::Display for MemberOrigin {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::FnArg => write!(f, "function argument"),
            Self::StructField => write!(f, "struct field"),
        }
    }
}

impl MemberOrigin {
    fn parent_construct(self) -> &'static str {
        match self {
            Self::FnArg => "function",
            Self::StructField => "struct",
        }
    }
}

#[derive(Debug)]
pub(crate) enum Member {
    /// Member that was marked with `#[builder(start_fn)]`
    StartFn(PosFnMember),

    /// Member that was marked with `#[builder(field)]`
    Field(CustomField),

    /// Member that was marked with `#[builder(finish_fn)]`
    FinishFn(PosFnMember),

    /// Regular named member included in the typestate.
    Named(NamedMember),

    /// Member that was marked with `#[builder(skip)]`
    Skip(SkipMember),
}

#[derive(Debug)]
pub(crate) struct CustomField {
    pub(crate) ident: proc_macro2::Ident,
    pub(crate) norm_ty: Box<Type>,

    /// Initial value of the field
    pub(crate) init: Option<winnow_syn::expr::Expr>,
}

#[derive(Debug)]
pub(crate) struct PosFnMember {
    /// Specifies what syntax the member comes from.
    pub(crate) origin: MemberOrigin,

    /// Original identifier of the member
    pub(crate) ident: proc_macro2::Ident,

    /// Type of the member
    pub(crate) ty: SyntaxVariant<Box<Type>>,

    /// The type's tokens as written, when they still match the normalized
    /// type; emitted in place of `ty.norm` to preserve their spans.
    pub(crate) ty_tokens: Option<TokenStream>,

    /// Parameters configured by the user explicitly via attributes
    pub(crate) config: MemberConfig,
}

/// Member that was skipped by the user with `#[builder(skip)]`
#[derive(Debug)]
pub(crate) struct SkipMember {
    pub(crate) ident: proc_macro2::Ident,

    /// Normalized type of the member
    pub(crate) norm_ty: Box<Type>,

    /// Value to assign to the member
    pub(crate) value: Option<winnow_syn::expr::Expr>,
}

pub(crate) struct RawMember {
    pub(crate) attrs: Vec<winnow_syn::meta::Attribute>,
    pub(crate) ident: proc_macro2::Ident,
    pub(crate) ty: SyntaxVariant<Box<Type>>,
    /// The type's tokens as written, when the input syntax retained them.
    pub(crate) ty_tokens: Option<TokenStream>,
    pub(crate) span: Span,
}

impl Member {
    pub(crate) fn from_raw(
        top_config: &TopLevelConfig,
        origin: MemberOrigin,
        members: impl IntoIterator<Item = RawMember>,
    ) -> Result<Vec<Self>> {
        let on = &top_config.on;

        let mut members = members
            .into_iter()
            .map(|member| {
                for attr in &member.attrs {
                    if attr.path() != "builder" {
                        continue;
                    }

                    match attr.args() {
                        None => bail!(
                            &attr.path_ast().span,
                            "this empty `builder` attribute is unexpected; \
                            remove it or pass parameters in parentheses: \
                            `builder(...)`"
                        ),
                        Some([]) => {
                            bail!(
                                &crate::parsing::attr_delim_join_span(attr),
                                "expected parameters in parentheses"
                            );
                        }
                        Some(_) => {}
                    }
                }

                let config = MemberConfig::from_attributes(&member.attrs)?;
                config.validate(top_config, origin)?;
                Ok((member, config))
            })
            .collect::<Result<Vec<_>>>()?
            .into_iter()
            .peekable();

        let mut output = vec![];

        // Collect `start_fn` members
        while let Some((member, config)) = members.next_if(|(_, cfg)| cfg.start_fn.is_present()) {
            let member = PosFnMember::new(origin, member, on, config)?;
            output.push(Self::StartFn(member));
        }

        // Collect `field` members
        while let Some((member, config)) = members.next_if(|(_, cfg)| cfg.field.is_some()) {
            // `next_if` above only yields members whose `field` is present.
            let init = config
                .field
                .expect("`next_if` above only yields members with a field")
                .value;

            let member = CustomField::new(member, init)?;
            output.push(Self::Field(member));
        }

        // Collect `finish_fn` members
        while let Some((member, cfg)) = members.next_if(|(_, cfg)| cfg.finish_fn.is_present()) {
            let member = PosFnMember::new(origin, member, on, cfg)?;
            output.push(Self::FinishFn(member));
        }

        let mut named_count = 0;

        for (member, config) in members {
            let RawMember {
                attrs,
                ident,
                ty,
                ty_tokens: _,
                span: _,
            } = member;

            if let Some(value) = config.skip {
                output.push(Self::Skip(SkipMember {
                    ident,
                    norm_ty: ty.norm,
                    value: value.value,
                }));
                continue;
            }

            let active_flag = |flag: winnow_syn::meta::Flag| flag.is_present().then(|| flag.span());

            let incorrect_order = None
                .or_else(|| active_flag(config.start_fn))
                .or_else(|| Some(config.field.as_ref()?.key.span()))
                .or_else(|| active_flag(config.finish_fn));

            if let Some(span) = incorrect_order {
                bail!(
                    &span,
                    "incorrect members ordering; expected ordering:\n\
                    (1) members annotated with #[builder(start_fn)]\n\
                    (2) members annotated with #[builder(field)]\n\
                    (3) members annotated with #[builder(finish_fn)]\n\
                    (4) all other members in any order",
                );
            }

            // XXX: docs are collected only for named members. There is no obvious
            // place where to put the docs for positional and skipped members.
            //
            // Even if there are some docs on them and the function syntax is used
            // then these docs will just be removed from the output function.
            // It's probably fine since the doc comments are there in the code
            // itself which is also useful for people reading the source code.
            let docs = attrs
                .iter()
                .filter(|attr| attr.is_doc_expr())
                .cloned()
                .collect();

            let mut member = NamedMember {
                index: named_count.into(),
                origin,
                name: MemberName::new(ident, &config),
                ty,
                config,
                docs,
                span: member.span,
            };

            member.merge_on_config(on)?;
            member.validate()?;

            output.push(Self::Named(member));
            named_count += 1;
        }

        Ok(output)
    }
}

impl Member {
    pub(crate) fn norm_ty(&self) -> &Type {
        match self {
            Self::Field(me) => &me.norm_ty,
            Self::FinishFn(me) | Self::StartFn(me) => &me.ty.norm,
            Self::Named(me) => &me.ty.norm,
            Self::Skip(me) => &me.norm_ty,
        }
    }

    pub(crate) fn orig_ident(&self) -> &proc_macro2::Ident {
        match self {
            Self::Field(me) => &me.ident,
            Self::FinishFn(me) | Self::StartFn(me) => &me.ident,
            Self::Named(me) => &me.name.orig,
            Self::Skip(me) => &me.ident,
        }
    }

    pub(crate) fn as_named(&self) -> Option<&NamedMember> {
        match self {
            Self::Named(me) => Some(me),
            _ => None,
        }
    }

    pub(crate) fn as_field(&self) -> Option<&CustomField> {
        match self {
            Self::Field(me) => Some(me),
            _ => None,
        }
    }

    pub(crate) fn as_start_fn(&self) -> Option<&PosFnMember> {
        match self {
            Self::StartFn(me) => Some(me),
            _ => None,
        }
    }

    pub(crate) fn as_finish_fn(&self) -> Option<&PosFnMember> {
        match self {
            Self::FinishFn(me) => Some(me),
            _ => None,
        }
    }
}

impl PosFnMember {
    fn new(
        origin: MemberOrigin,
        member: RawMember,
        on: &[OnConfig],
        config: MemberConfig,
    ) -> Result<Self> {
        let RawMember {
            attrs: _,
            ident,
            ty,
            ty_tokens,
            span: _,
        } = member;

        // Emitting the tokens as written preserves their spans, but only while
        // they still say what the normalized type says.
        let ty_tokens =
            ty_tokens.filter(|tokens| tokens.to_string() == ty.norm.to_token_stream().to_string());

        let mut me = Self {
            origin,
            ident,
            ty,
            ty_tokens,
            config,
        };

        me.merge_config_into(on)?;

        Ok(me)
    }
}

impl CustomField {
    fn new(member: RawMember, init: Option<winnow_syn::expr::Expr>) -> Result<Self> {
        if member.ident.to_string().starts_with("__") {
            bail!(
                &member.ident,
                "field names starting with `__` are reserved for `bon`'s internal use; \
                please, select a different name",
            );
        }

        Ok(Self {
            ident: member.ident,
            norm_ty: member.ty.norm,
            init,
        })
    }
}
