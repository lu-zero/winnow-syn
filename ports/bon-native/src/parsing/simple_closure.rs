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
    /// The return type's first token, as syn's `Spanned` gives it.
    pub(crate) output_span: Option<Span>,
    /// The body's tokens as written, for span provenance in generated code.
    pub(crate) body_tokens: Option<TokenStream>,
}

#[derive(Debug)]
pub(crate) struct SimpleClosureInput {
    pub(crate) pat: Pat,
    pub(crate) ty: Option<Box<Type>>,
    /// The type's tokens as written, for span provenance in generated code.
    pub(crate) ty_tokens: Option<TokenStream>,
}

/// What the raw-token walk extracts from a closure, aligned by position with
/// the parsed `Expr::Closure` fields.
struct ClosureParts {
    param_ty_tokens: Vec<Option<TokenStream>>,
    output_span: Option<Span>,
    body_tokens: TokenStream,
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
            span,
            binder,
            async_span,
            move_span,
            params,
            body,
            output,
        } = expr
        else {
            return Err(err());
        };

        // The closure's span is the `for` keyword's when a binder is present.
        if binder.is_some() {
            bail!(&span, "`for<...>` syntax is not allowed here");
        }
        if let Some(span) = async_span {
            bail!(&span, "`async` keyword is not allowed here");
        }
        if let Some(span) = move_span {
            bail!(&span, "`move` keyword is not allowed here");
        }

        let parts = split_closure(&value.tokens);

        let inputs = params
            .into_iter()
            .enumerate()
            .map(|(i, param)| {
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
                    ty_tokens: parts
                        .as_ref()
                        .and_then(|parts| parts.param_ty_tokens.get(i))
                        .cloned()
                        .flatten(),
                })
            })
            .collect::<Result<Vec<_>>>()?;

        let output_span = output
            .as_ref()
            .and_then(|_| parts.as_ref().and_then(|parts| parts.output_span));
        let body_tokens = parts.as_ref().map(|parts| parts.body_tokens.clone());

        Ok(Self {
            inputs,
            body,
            output,
            output_span,
            body_tokens,
        })
    }
}

/// Splits raw closure tokens into per-param type tokens, the return type's
/// first-token span, and the body tokens. Patterns end at their top-level
/// `:`, `,`, or `|`; types go through the prefix parser `ty`, so boundaries
/// cannot disagree on a closure that already parsed. `None` on desync.
fn split_closure(tokens: &TokenStream) -> Option<ClosureParts> {
    let all: Vec<proc_macro2::TokenTree> = tokens.clone().into_iter().collect();
    let mut input: winnow_syn::Input<'_> = &all;

    if !matches!(input.first(), Some(proc_macro2::TokenTree::Punct(p)) if p.as_char() == '|') {
        return None;
    }
    input = &input[1..];

    let mut param_ty_tokens = Vec::new();
    loop {
        if matches!(input.first(), Some(proc_macro2::TokenTree::Punct(p)) if p.as_char() == '|') {
            input = &input[1..];
            break;
        }
        if input.is_empty() {
            return None;
        }
        // Scan the pattern tokens to their top-level separator.
        let mut n = 0;
        loop {
            match input.get(n) {
                Some(proc_macro2::TokenTree::Punct(p))
                    if matches!(p.as_char(), ':' | ',' | '|') =>
                {
                    break;
                }
                Some(_) => n += 1,
                None => return None,
            }
        }
        let has_ty =
            matches!(input.get(n), Some(proc_macro2::TokenTree::Punct(p)) if p.as_char() == ':');
        input = &input[n..];
        let mut ty_tokens = None;
        if has_ty {
            input = &input[1..];
            let before = input;
            winnow_syn::ty::ty(&mut input).ok()?;
            ty_tokens = Some(
                before[..before.len() - input.len()]
                    .iter()
                    .cloned()
                    .collect(),
            );
        }
        param_ty_tokens.push(ty_tokens);
        if matches!(input.first(), Some(proc_macro2::TokenTree::Punct(p)) if p.as_char() == ',') {
            input = &input[1..];
        } else if !matches!(input.first(), Some(proc_macro2::TokenTree::Punct(p)) if p.as_char() == '|')
        {
            return None;
        }
    }

    let mut output_span = None;
    if matches!(
        (input.first(), input.get(1)),
        (Some(proc_macro2::TokenTree::Punct(a)), Some(proc_macro2::TokenTree::Punct(b)))
            if a.as_char() == '-' && b.as_char() == '>'
    ) {
        input = &input[2..];
        output_span = input.first().map(proc_macro2::TokenTree::span);
        winnow_syn::ty::ty(&mut input).ok()?;
    }

    let body_tokens = input.iter().cloned().collect();
    Some(ClosureParts {
        param_ty_tokens,
        output_span,
        body_tokens,
    })
}
