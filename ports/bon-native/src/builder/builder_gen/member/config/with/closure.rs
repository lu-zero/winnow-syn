use crate::parsing::SimpleClosure;
use crate::util::prelude::*;
use winnow_syn::meta::FromMeta;

const INVALID_RETURN_TYPE_ERROR: &str = "\
expected one of the following:

(1) no return type annotation;
    this means the closure is expected to return a value of the same type
    as the member's underlying type(*);

(2) `-> *Result<_, {{ErrorType}}>` or `-> *Result<_>` return type annotation;
    this means the closure is expected to return a `Result` where the `Ok`
    variant is of the same type as the member's underlying type(*); this syntax
    allows you to define a fallbile setter (one that returns a `Result<Builder>`);

    the `_` placeholder must be spelled literally to mark the underlying type(*)
    of the member; an optional second generic parameter for the error type is allowed;

    the return type doesn't have to be named `Result` exactly, the only requirement is
    that it must have the `Result` suffix; for example if you have a type alias
    `ApiResult<_>`, then it'll work fine;

(*) underlying type is the type of the member stripped from the `Option<T>` wrapper
    if this member is of `Option<T>` type and no `#[builder(required)]` annotation
    is present";

#[derive(Debug)]
pub(crate) struct SetterClosure {
    pub(crate) inputs: Vec<SetterClosureInput>,
    pub(crate) body: Box<winnow_syn::expr::Expr>,
    pub(crate) output: Option<SetterClosureOutput>,
    /// The body's tokens as written, for span provenance in generated code.
    pub(crate) body_tokens: Option<TokenStream>,
}

#[derive(Debug)]
pub(crate) struct SetterClosureOutput {
    pub(crate) result_path: winnow_syn::path::Path,
    pub(crate) err_ty: Option<winnow_syn::ty::Type>,
}

#[derive(Debug)]
pub(crate) struct SetterClosureInput {
    pub(crate) pat: winnow_syn::pat::Pat,
    pub(crate) ty: Box<winnow_syn::ty::Type>,
    /// The type's tokens as written, for span provenance in generated code.
    pub(crate) ty_tokens: Option<TokenStream>,
}

impl FromMeta for SetterClosure {
    fn from_nested_meta(item: &winnow_syn::meta::NestedMeta) -> Result<Self> {
        let closure = SimpleClosure::from_nested_meta(item)?;

        let inputs = closure
            .inputs
            .into_iter()
            .map(|input| {
                Ok(SetterClosureInput {
                    ty: input.ty.ok_or_else(|| {
                        err!(
                            &input.pat.span(),
                            "expected a type for the setter input parameter"
                        )
                    })?,
                    pat: input.pat,
                    ty_tokens: input.ty_tokens,
                })
            })
            .collect::<Result<_>>()?;

        let output_span = closure.output_span;
        let return_type = match closure.output {
            None => None,
            Some(return_ty) => {
                let span = output_span.unwrap_or_else(|| return_ty.span());
                let err = || err!(&span, "{INVALID_RETURN_TYPE_ERROR}");

                let ty = return_ty
                    .as_generic_angle_bracketed_path(|last_segment| {
                        // We allow for arbitrary `Result` type variations
                        // including custom type aliases like `ApiResult<_>`
                        last_segment.to_string().ends_with("Result")
                    })
                    .ok_or_else(err)?;

                if !(1..=2).contains(&ty.args.len()) {
                    return Err(err());
                }

                let mut args = ty.args.iter();
                let ok_ty = args.next().ok_or_else(err)?;

                if !matches!(
                    ok_ty,
                    winnow_syn::path::GenericArg::Infer(_)
                        | winnow_syn::path::GenericArg::Type(winnow_syn::ty::Type::Infer(_))
                ) {
                    return Err(err());
                }

                let err_ty = args
                    .next()
                    .map(|arg| match arg {
                        winnow_syn::path::GenericArg::Type(ty) => Ok(ty.clone()),
                        _ => Err(err()),
                    })
                    .transpose()?;

                let mut result_path = ty.path.clone();

                // We store the error type of the result separately.
                // Strip the generic arguments, because we only care
                // about the path of the `Result` in `result_path` field.
                let Some(last_segment) = result_path.segments.last_mut() else {
                    return Err(err!(&return_ty, "expected a non-empty path"));
                };
                last_segment.args = winnow_syn::path::GenericArgs::default();

                Some(SetterClosureOutput {
                    result_path,
                    err_ty,
                })
            }
        };

        Ok(Self {
            inputs,
            body: closure.body,
            output: return_type,
            body_tokens: closure.body_tokens,
        })
    }
}
