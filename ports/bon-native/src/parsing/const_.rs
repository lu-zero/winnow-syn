use crate::util::prelude::*;
use winnow_syn::attrs::Attribute;
use winnow_syn::expr::{Block, Cond, Expr, StmtKind};

/// At the time of this writing `Rust` doesn't support calling closures in `const`
/// contexts. This doesn't compile:
///
/// ```compile_fail
/// const { (|| {})() }
/// ```
///
/// However, we need this to work because we need to wrap user-supplied expressions
/// with closures. It gives us a guarantee that the user-supplied expression can't
/// break out of the surrounding scope via a `return`, `break`, or `continue` inside
/// of it.
///
/// Therefore, we use this function to allow very simple expressions to still be
/// embedded in the surrounding context while recommending to delegate to a function
/// call if more complex expression is required.
pub(crate) fn require_embeddable_const_expr(expr: &Expr) -> Result {
    use require_embeddable_const_expr as recurse;

    fn reject_attrs(attrs: &[Attribute]) -> Result {
        match attrs.first() {
            Some(attr) => bail!(&attr.span(), "attributes are not allowed here"),
            None => Ok(()),
        }
    }

    fn recurse_cond(cond: &Cond) -> Result {
        match cond {
            Cond::Expr(expr) => recurse(expr),
            Cond::Let { expr, .. } => recurse(expr),
            Cond::Chain(conds) => conds.iter().try_for_each(recurse_cond),
        }
    }

    fn recurse_block(block: &Block) -> Result {
        let stmt = match block.stmts.as_slice() {
            [stmt] => stmt,
            [] => return Ok(()),
            _ => bail!(
                &block.span,
                "only a single expression in a block is allowed in this position"
            ),
        };

        match &stmt.kind {
            StmtKind::Expr(expr) if !stmt.semi => recurse(expr),
            _ => bail!(
                &stmt.span,
                "this kind of statement is not allowed in this position; \
                only a single expression is allowed in a block is allowed here"
            ),
        }
    }

    match expr {
        Expr::Attributed { attrs, .. } => reject_attrs(attrs)?,
        Expr::Array { elems, .. } => elems.iter().try_for_each(recurse)?,
        Expr::Binary { left, right, .. } => {
            recurse(left)?;
            recurse(right)?;
        }
        Expr::Block(block) => recurse_block(block)?,
        Expr::Call { func, args, .. } => {
            recurse(func)?;
            args.iter().try_for_each(recurse)?;
        }
        Expr::Cast { expr, .. } => recurse(expr)?,
        Expr::Field { base, .. } => recurse(base)?,
        Expr::If {
            cond, then, else_, ..
        } => {
            recurse_cond(cond)?;
            recurse_block(then)?;
            if let Some(else_branch) = else_ {
                recurse(else_branch)?;
            }
        }
        Expr::Index { base, index, .. } => {
            recurse(base)?;
            recurse(index)?;
        }
        Expr::Infer { .. } => {}
        Expr::Lit(_) => {}
        Expr::Loop { body, .. } => recurse_block(body)?,
        Expr::Match { expr, arms, .. } => {
            recurse(expr)?;
            for arm in arms {
                if let Some(guard) = &arm.guard {
                    recurse_cond(guard)?;
                }
                recurse(&arm.body)?;
            }
        }
        Expr::MethodCall { recv, args, .. } => {
            recurse(recv)?;
            args.iter().try_for_each(recurse)?;
        }
        Expr::Paren { expr, .. } => recurse(expr)?,
        Expr::Path(_) => {}
        Expr::Range { start, end, .. } => {
            if let Some(start) = start {
                recurse(start)?;
            }
            if let Some(end) = end {
                recurse(end)?;
            }
        }
        Expr::Borrow { expr, .. } => recurse(expr)?,
        Expr::Repeat { elem, len, .. } => {
            recurse(elem)?;
            recurse(len)?;
        }
        Expr::Struct { fields, rest, .. } => {
            for field in fields {
                recurse(&field.expr)?;
            }
            if let Some(rest) = rest {
                recurse(rest)?;
            }
        }
        Expr::Tuple { elems, .. } => elems.iter().try_for_each(recurse)?,
        Expr::Unary { expr, .. } => recurse(expr)?,
        Expr::While { cond, body, .. } => {
            recurse_cond(cond)?;
            recurse_block(body)?;
        }
        _ => {
            bail!(
                &expr.span(),
                "this kind of expression is not allowed in this position; \
                if you need to use a complex expression such as this then \
                move it into a separate `const fn` and call that function \
                here instead"
            )
        }
    }

    Ok(())
}
