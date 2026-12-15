use crate::util::iterator::IntoIteratorExt;
use crate::util::prelude::*;
use winnow_syn::path::{AssocBound, Binding, GenericArg, GenericArgs, Path};
use winnow_syn::ty::Type;

#[allow(dead_code)]
pub(crate) fn match_return_types(scrutinee: &Option<Type>, pattern: &Option<Type>) -> Result<bool> {
    match (scrutinee, pattern) {
        (None, None) => Ok(true),
        (None, Some(pattern)) => {
            let unit: Type = winnow_syn::parse_quote!(());
            match_types(&unit, pattern)
        }
        (Some(scrutinee), None) => Ok(matches!(scrutinee, Type::Tuple(elems) if elems.is_empty())),
        (Some(scrutinee), Some(pattern)) => match_types(scrutinee, pattern),
    }
}

fn match_paths(scrutinee: &Path, pattern: &Path) -> Result<bool> {
    let verdict = scrutinee.leading_colon == pattern.leading_colon
        && scrutinee
            .segments
            .iter()
            .try_equals_with(&pattern.segments, |scrutinee, pattern| {
                let verdict = scrutinee.ident == pattern.ident
                    && match_path_args(&scrutinee.args, &pattern.args)?;

                Ok(verdict)
            })?;

    Ok(verdict)
}

fn match_path_args(scrutinee: &GenericArgs, pattern: &GenericArgs) -> Result<bool> {
    if scrutinee.args.is_empty() && pattern.args.is_empty() {
        return Ok(scrutinee.bracketed == pattern.bracketed);
    }

    scrutinee
        .args
        .iter()
        .try_equals_with(&pattern.args, match_generic_args)
}

fn match_generic_args(scrutinee: &GenericArg, pattern: &GenericArg) -> Result<bool> {
    let verdict = match pattern {
        GenericArg::Lifetime(pattern) => {
            if pattern != "_" {
                return Err(unsupported_syntax_error(
                    pattern.span(),
                    "Lifetimes are ignored during type pattern matching. \
                    Use an anonymous lifetime (`'_`) in this position instead. \
                    Named lifetime syntax in generic parameters",
                ));
            }

            matches!(scrutinee, GenericArg::Lifetime(_))
        }
        GenericArg::Type(pattern) => {
            let GenericArg::Type(scrutinee) = scrutinee else {
                return Ok(false);
            };
            match_types(scrutinee, pattern)?
        }
        GenericArg::Const(pattern) => {
            let GenericArg::Const(scrutinee) = scrutinee else {
                return Ok(false);
            };
            match_token_streams(&scrutinee.tokens(), &pattern.tokens())
        }
        GenericArg::Binding(pattern) => {
            let GenericArg::Binding(scrutinee) = scrutinee else {
                return Ok(false);
            };
            match_binding(scrutinee, pattern)?
        }
        GenericArg::Bound(pattern) => {
            let GenericArg::Bound(scrutinee) = scrutinee else {
                return Ok(false);
            };
            match_assoc_bound(scrutinee, pattern)?
        }
        GenericArg::Infer(_) => true,
    };

    Ok(verdict)
}

fn match_binding(scrutinee: &Binding, pattern: &Binding) -> Result<bool> {
    Ok(scrutinee.ident == pattern.ident
        && match_types(&scrutinee.value, &pattern.value)?
        && match_path_args(&scrutinee.args, &pattern.args)?)
}

fn match_assoc_bound(scrutinee: &AssocBound, pattern: &AssocBound) -> Result<bool> {
    Ok(scrutinee.ident == pattern.ident
        && match_path_args(&scrutinee.args, &pattern.args)?
        && scrutinee
            .bounds
            .iter()
            .try_equals_with(&pattern.bounds, match_types)?)
}

fn match_token_streams(scrutinee: &TokenStream, pattern: &TokenStream) -> bool {
    pattern.to_string() == "_" || scrutinee.to_string() == pattern.to_string()
}

pub(crate) fn match_types(scrutinee: &Type, pattern: &Type) -> Result<bool> {
    let pattern = pattern.peel();

    if let Type::Infer = pattern {
        return Ok(true);
    }

    let scrutinee = scrutinee.peel();

    let verdict = match pattern {
        Type::Array {
            elem: pattern_elem,
            len: pattern_len,
        } => {
            let Type::Array {
                elem: scrutinee_elem,
                len: scrutinee_len,
            } = scrutinee
            else {
                return Ok(false);
            };

            match_types(scrutinee_elem, pattern_elem)?
                && match_token_streams(scrutinee_len, pattern_len)
        }
        Type::Path(pattern) => {
            if let Some(qself) = &pattern.qself {
                return Err(unsupported_syntax_error(qself.span, "<T as Trait> syntax"));
            }

            let Type::Path(scrutinee) = scrutinee else {
                return Ok(false);
            };

            scrutinee.qself.is_none() && match_paths(scrutinee, pattern)?
        }
        Type::Ptr {
            mutable: pattern_mutability,
            inner: pattern_inner,
        } => {
            let Type::Ptr {
                mutable: scrutinee_mutability,
                inner: scrutinee_inner,
            } = scrutinee
            else {
                return Ok(false);
            };
            scrutinee_mutability == pattern_mutability
                && match_types(scrutinee_inner, pattern_inner)?
        }
        Type::Ref {
            lifetime,
            mutable: pattern_mutability,
            inner: pattern_inner,
        } => {
            if let Some(lifetime) = lifetime {
                return Err(unsupported_syntax_error(
                    lifetime.span(),
                    "Lifetimes are ignored during type pattern matching. Explicit lifetime syntax",
                ));
            }

            let Type::Ref {
                mutable: scrutinee_mutability,
                inner: scrutinee_inner,
                ..
            } = scrutinee
            else {
                return Ok(false);
            };

            scrutinee_mutability == pattern_mutability
                && match_types(scrutinee_inner, pattern_inner)?
        }
        Type::Slice(pattern_inner) => {
            let Type::Slice(scrutinee_inner) = scrutinee else {
                return Ok(false);
            };
            match_types(scrutinee_inner, pattern_inner)?
        }
        Type::Tuple(pattern_elems) => {
            let Type::Tuple(scrutinee_elems) = scrutinee else {
                return Ok(false);
            };
            scrutinee_elems
                .iter()
                .try_equals_with(pattern_elems, match_types)?
        }

        Type::Never => matches!(scrutinee, Type::Never),

        _ => return Err(unsupported_syntax_error(pattern.span(), "this syntax")),
    };

    Ok(verdict)
}

fn unsupported_syntax_error(span: Span, syntax: &str) -> Error {
    err!(
        &span,
        "{syntax} is not supported in type patterns yet. If you have \
        a use case for this, please open an issue at \
        https://github.com/elastio/bon/issues.",
    )
}

#[cfg(test)]
mod tests {
    // One less `&` character to type in assertions
    #![allow(clippy::needless_pass_by_value)]
    use super::*;

    use winnow_syn::parse_quote as pq;

    #[track_caller]
    fn assert_match_types(scrutinee: Type, pattern: Type) {
        // Make sure pure wildcard matches everything
        let wildcard: Type = pq!(_);
        assert!(scrutinee.matches(&wildcard).unwrap());

        assert!(scrutinee.matches(&pattern).unwrap());
    }

    #[track_caller]
    fn assert_not_match_types(scrutinee: Type, pattern: Type) {
        assert!(!scrutinee.matches(&pattern).unwrap());
    }

    #[track_caller]
    fn assert_unsupported(pattern: Type) {
        let scrutinee: Type = pq!(());
        let result = scrutinee.matches(&pattern);
        let err = result.unwrap_err().to_string();
        assert!(
            err.contains("is not supported in type patterns yet"),
            "Error: {err}"
        );
    }

    #[test]
    fn array() {
        assert_match_types(pq!([u8; 4]), pq!([u8; 4]));
        assert_match_types(pq!([u8; 4]), pq!([_; 4]));
        assert_match_types(pq!([u8; 4]), pq!([_; _]));
        assert_match_types(pq!([u8; 4]), pq!([u8; _]));

        assert_not_match_types(pq!([u8; 4]), pq!([u8; 5]));
        assert_not_match_types(pq!([u8; 4]), pq!([_; 5]));

        assert_not_match_types(pq!([u8; 4]), pq!([u16; 4]));
        assert_not_match_types(pq!([u8; 4]), pq!([u16; _]));

        assert_not_match_types(pq!([u8; 4]), pq!([_]));
        assert_not_match_types(pq!([u8; 4]), pq!([u8]));
    }

    #[test]
    fn path() {
        assert_match_types(pq!(bool), pq!(bool));
        assert_match_types(pq!(foo::Bar), pq!(foo::Bar));
        assert_match_types(pq!(crate::foo::Bar), pq!(crate::foo::Bar));
        assert_match_types(pq!(super::foo::Bar), pq!(super::foo::Bar));

        assert_not_match_types(pq!(::Bar), pq!(Bar));
        assert_not_match_types(pq!(Bar), pq!(::Bar));
        assert_not_match_types(pq!(super::foo::Bar), pq!(crate::foo::Bar));

        assert_match_types(pq!(foo::Bar<u32>), pq!(foo::Bar<_>));
        assert_match_types(pq!(foo::Bar<u32>), pq!(foo::Bar<u32>));
        assert_match_types(pq!(foo::Bar<u32, bool>), pq!(foo::Bar<u32, _>));
        assert_match_types(pq!(foo::Bar<u32, bool>), pq!(foo::Bar<_, bool>));
        assert_match_types(pq!(foo::Bar<u32, bool>), pq!(foo::Bar<u32, bool>));
        assert_match_types(pq!(foo::Bar<u32, bool>), pq!(foo::Bar<_, _>));

        assert_not_match_types(pq!(foo::Bar<u32>), pq!(foo::Bar<bool>));
        assert_not_match_types(pq!(foo::Bar<u32>), pq!(foo::Bar));
        assert_not_match_types(pq!(foo::Bar<u32>), pq!(foo::Bar<u32, _>));
        assert_not_match_types(pq!(foo::Bar<u32>), pq!(foo::Bar<_, _>));
        assert_not_match_types(pq!(foo::Foo<u32>), pq!(foo::Bar<u32>));
    }

    #[test]
    fn ptr() {
        assert_match_types(pq!(*const u8), pq!(*const u8));
        assert_match_types(pq!(*const u8), pq!(*const _));
        assert_match_types(pq!(*mut u8), pq!(*mut u8));
        assert_match_types(pq!(*mut u8), pq!(*mut _));

        assert_not_match_types(pq!(*const u8), pq!(*mut u8));
        assert_not_match_types(pq!(*const u8), pq!(*mut _));
        assert_not_match_types(pq!(*mut u8), pq!(*const u8));
        assert_not_match_types(pq!(*mut u8), pq!(*const _));
    }

    #[test]
    fn reference() {
        assert_match_types(pq!(&u8), pq!(&u8));
        assert_match_types(pq!(&u8), pq!(&_));
        assert_match_types(pq!(&mut u8), pq!(&mut u8));
        assert_match_types(pq!(&mut u8), pq!(&mut _));

        assert_match_types(pq!(&'a u8), pq!(&_));
        assert_match_types(pq!(&'_ u8), pq!(&_));
        assert_match_types(pq!(&'static u8), pq!(&_));
        assert_match_types(pq!(&'a mut u8), pq!(&mut _));
        assert_match_types(pq!(&'_ mut u8), pq!(&mut _));
        assert_match_types(pq!(&'static mut u8), pq!(&mut _));

        assert_match_types(pq!(&'a u8), pq!(&u8));
        assert_match_types(pq!(&'_ u8), pq!(&u8));
        assert_match_types(pq!(&'static u8), pq!(&u8));
        assert_match_types(pq!(&'a mut u8), pq!(&mut u8));
        assert_match_types(pq!(&'_ mut u8), pq!(&mut u8));
        assert_match_types(pq!(&'static mut u8), pq!(&mut u8));

        assert_not_match_types(pq!(&u8), pq!(&mut u8));
        assert_not_match_types(pq!(&u8), pq!(&mut _));
        assert_not_match_types(pq!(&mut u8), pq!(&u8));
        assert_not_match_types(pq!(&mut u8), pq!(&_));
    }

    #[test]
    fn slice() {
        assert_match_types(pq!([u8]), pq!([u8]));
        assert_match_types(pq!([u8]), pq!([_]));
        assert_match_types(pq!(&[u8]), pq!(&[u8]));
        assert_match_types(pq!(&[u8]), pq!(&[_]));
        assert_match_types(pq!(&[u8]), pq!(&_));

        assert_not_match_types(pq!([u8]), pq!([u16]));
        assert_not_match_types(pq!([u8]), pq!([u8; 4]));
    }

    #[test]
    fn tuple() {
        assert_match_types(pq!((u8, bool)), pq!((u8, bool)));
        assert_match_types(pq!((u8, bool)), pq!((_, _)));
        assert_match_types(pq!((u8, bool)), pq!((u8, _)));
        assert_match_types(pq!((u8, bool)), pq!((_, bool)));

        assert_match_types(pq!(()), pq!(()));
        assert_match_types(pq!((u8,)), pq!((u8,)));
        assert_match_types(pq!((u8,)), pq!((_,)));

        assert_not_match_types(pq!((u8, bool)), pq!((bool, u8)));
        assert_not_match_types(pq!((u8, bool)), pq!((u8, bool, u8)));

        assert_not_match_types(pq!((u8,)), pq!(()));
        assert_not_match_types(pq!(()), pq!((u8,)));
    }

    #[test]
    fn never() {
        assert_match_types(pq!(!), pq!(!));
        assert_not_match_types(pq!(!), pq!(bool));
    }

    #[test]
    fn unsupported() {
        assert_unsupported(pq!(dyn Trait));
        assert_unsupported(pq!(dyn FnOnce()));

        assert_unsupported(pq!(impl Trait));
        assert_unsupported(pq!(impl FnOnce()));

        assert_unsupported(pq!(fn()));

        assert_unsupported(pq!(&'a _));
        assert_unsupported(pq!(&'_ _));
        assert_unsupported(pq!(&'static _));

        assert_unsupported(pq!(for<'a> Trait<'a>));
        assert_unsupported(pq!(for<'a> fn()));

        assert_unsupported(pq!(<T as Trait>::Foo));
    }
}
