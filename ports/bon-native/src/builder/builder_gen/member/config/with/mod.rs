mod closure;

pub(crate) use closure::*;

use crate::util::prelude::*;
use winnow_syn::meta::FromMeta;

#[derive(Debug)]
pub(crate) enum WithConfig {
    /// Closure syntax e.g. `#[builder(with = |param: Type| body)]`
    ///
    /// Boxed because it is much larger than the other variants.
    Closure(Box<SetterClosure>),

    /// Well-known path [`Option::Some`]
    Some(winnow_syn::path::Path),

    /// Well-known path [`FromIterator::from_iter`] or `<_>::from_iter`
    FromIter(winnow_syn::expr::Expr),
}

impl WithConfig {
    pub(crate) fn as_closure(&self) -> Option<&SetterClosure> {
        match self {
            Self::Closure(closure) => Some(closure),
            _ => None,
        }
    }
}

impl FromMeta for WithConfig {
    fn from_nested_meta(
        meta: &winnow_syn::meta::NestedMeta,
    ) -> winnow_syn::meta::ConfigResult<Self> {
        use winnow_syn::meta::NestedMetaKind;

        let err = || {
            err!(
                &meta.full_span,
                "expected a closure e.g. `#[builder(with = |param: T| expression)]` or \
                a well-known function path which could be one of:\n\
                - #[builder(with = Some)]\n\
                - #[builder(with = FromIterator::from_iter)]\n\
                - #[builder(with = <_>::from_iter)] (same as above, but shorter)",
            )
        };

        let value = match &meta.kind {
            NestedMetaKind::Value(value) => value,
            _ => return Err(err()),
        };

        // winnow-syn does not parse `const` or `static` closures; reject the
        // keywords up front, spanning them like the rejections upstream does.
        if let Some(proc_macro2::TokenTree::Ident(ident)) = value.tokens.clone().into_iter().next()
        {
            if ident == "const" {
                bail!(&ident.span(), "`const` keyword is not allowed here");
            }
            if ident == "static" {
                // syn routes `static` to closure parsing, which fails at the `|`.
                bail!(&ident.span(), "expected `|`");
            }
        }

        let expr = winnow_syn::expr::parse_expr(value.tokens.clone())
            .map_err(crate::winnow_compat::winnow_error)?;

        if let winnow_syn::expr::Expr::Closure { .. } = expr {
            return SetterClosure::from_nested_meta(meta)
                .map(Box::new)
                .map(Self::Closure);
        }

        let path = match &expr {
            winnow_syn::expr::Expr::Path(path) => path,
            _ => return Err(err()),
        };

        if path.qself.is_none() && path.segments.len() == 1 && path.segments[0].ident == "Some" {
            return Ok(Self::Some(path.clone()));
        }

        let is_from_iter = (path.qself.is_none()
            && path.segments.len() == 2
            && path.segments[0].ident == "FromIterator"
            && path.segments[1].ident == "from_iter")
            || (path.qself.is_some()
                && path.segments.len() == 1
                && path.segments[0].ident == "from_iter");

        if is_from_iter {
            return Ok(Self::FromIter(expr));
        }

        Err(err())
    }
}
