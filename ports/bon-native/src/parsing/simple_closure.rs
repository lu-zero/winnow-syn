use crate::util::prelude::*;
use winnow_syn::expr::Expr;
use winnow_syn::meta::FromMeta;
use winnow_syn::meta::NestedMeta;
use winnow_syn::pat::{Pat, PatKind};
use winnow_syn::ty::Type;

/// Utility type for parsing simple closure syntax that only allows identifier
/// inputs and rejects any attributes and prefix keywords like `async`, `move`, `for`
/// on the closure.
#[derive(Debug)]
pub(crate) struct SimpleClosure {
    pub(crate) inputs: Vec<SimpleClosureInput>,
    pub(crate) body: Box<Expr>,
    pub(crate) output: Option<Box<Type>>,
}

#[derive(Debug)]
pub(crate) struct SimpleClosureInput {
    pub(crate) pat: Pat,
    pub(crate) ty: Option<Box<Type>>,
}

impl FromMeta for SimpleClosure {
    fn from_nested_meta(meta: &NestedMeta) -> Result<Self> {
        let err = || {
            let path = winnow_syn::meta::meta_path_to_string(meta);
            err!(
                &meta.full_span,
                "expected a closure e.g. `{path} = |param: T| expression`"
            )
        };

        let value = match &meta.kind {
            winnow_syn::meta::NestedMetaKind::Value(value) => value,
            _ => return Err(err()),
        };

        let expr = winnow_syn::expr::parse_expr(value.tokens.clone())
            .map_err(crate::winnow_compat::winnow_error)?;

        let Expr::Closure {
            binder,
            async_span,
            move_span,
            params,
            body,
            output,
            ..
        } = expr
        else {
            return Err(err());
        };

        if let Some(binder) = binder.as_ref().and_then(|binder| binder.first()) {
            bail!(
                &binder.ident.span(),
                "`for<...>` syntax is not allowed here"
            );
        }
        if let Some(span) = async_span {
            bail!(&span, "`async` keyword is not allowed here");
        }
        if let Some(span) = move_span {
            bail!(&span, "`move` keyword is not allowed here");
        }

        let inputs = params
            .into_iter()
            .map(|param| {
                for attr in &param.attrs {
                    bail!(
                        &attr.span(),
                        "attributes on closure parameters are not allowed here"
                    );
                }

                let pat = winnow_syn::pat::parse_pattern(param.pat)
                    .map_err(crate::winnow_compat::winnow_error)?;

                match &pat.kind {
                    PatKind::Ident(binding) => {
                        if binding.by_ref {
                            bail!(&binding.span, "`ref` keyword is not allowed here");
                        }
                    }
                    _ => bail!(&pat.span(), "expected a simple identifier pattern"),
                }

                Ok(SimpleClosureInput {
                    pat,
                    ty: param.ty.map(|(_, ty)| ty),
                })
            })
            .collect::<Result<Vec<_>>>()?;

        Ok(Self {
            inputs,
            body,
            output,
        })
    }
}
