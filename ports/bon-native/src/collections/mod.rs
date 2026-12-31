pub(crate) mod map;
pub(crate) mod set;

use crate::util::prelude::*;
use std::collections::HashMap;
use winnow_syn::Input;
use winnow_syn::Result as WinnowResult;
use winnow_syn::expr::Expr;

/// An expression plus the span of its first token, captured before parsing.
/// winnow-syn's `Lit` keeps no token for the common literal kinds, so the
/// span cannot be recovered from the AST afterwards.
pub(crate) struct SpannedExpr {
    pub(crate) expr: Expr,
    pub(crate) span: Span,
}

pub(crate) fn parse_spanned(input: &mut Input<'_>) -> WinnowResult<SpannedExpr> {
    let span = input[0].span();
    let expr = winnow_syn::expr::expr(input)?;
    Ok(SpannedExpr { expr, span })
}

pub(crate) fn validate_expressions_are_unique<'k, I>(err_label: &str, items: I) -> Option<Error>
where
    I: IntoIterator<Item = &'k SpannedExpr>,
{
    let mut errors = Error::accumulator();

    // winnow-syn's expressions don't implement `Eq`/`Hash`, so pure
    // expressions are compared by their re-emitted token text. Two
    // expressions that are AST-equal but written with different spacing are
    // treated as distinct, which only makes the check more conservative.
    let mut exprs: HashMap<String, Span> = HashMap::new();

    items
        .into_iter()
        .filter(|item| is_pure(&item.expr))
        .for_each(|new_item| {
            let key = new_item.expr.to_token_stream().to_string();
            let span = new_item.span;
            let existing = match exprs.insert(key, span) {
                Some(existing) => existing,
                _ => return,
            };
            errors.extend([
                err!(&existing, "duplicate {err_label}"),
                err!(&span, "duplicate {err_label}"),
            ]);
        });

    errors.finish().err()
}

fn is_pure(expr: &Expr) -> bool {
    match expr {
        Expr::Binary { left, right, .. } => is_pure(left) && is_pure(right),
        Expr::Paren { expr, .. } => is_pure(expr),
        Expr::Lit(_) => true,
        Expr::Unary { expr, .. } => is_pure(expr),
        _ => false,
    }
}
