pub(crate) mod map;
pub(crate) mod set;

use crate::util::prelude::*;
use std::collections::HashMap;
use winnow_syn::expr::Expr;

pub(crate) fn validate_expressions_are_unique<'k, I>(err_label: &str, items: I) -> Option<Error>
where
    I: IntoIterator<Item = &'k Expr>,
{
    let mut errors = Error::accumulator();

    // winnow-syn's expressions don't implement `Eq`/`Hash`, so pure
    // expressions are compared by their re-emitted token text. Two
    // expressions that are AST-equal but written with different spacing are
    // treated as distinct, which only makes the check more conservative.
    let mut exprs: HashMap<String, Span> = HashMap::new();

    items
        .into_iter()
        .filter(|item| is_pure(item))
        .for_each(|new_item| {
            let key = new_item.to_token_stream().to_string();
            let existing = match exprs.insert(key, new_item.span()) {
                Some(existing) => existing,
                _ => return,
            };
            errors.extend([
                err!(&existing, "duplicate {err_label}"),
                err!(&new_item.span(), "duplicate {err_label}"),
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
