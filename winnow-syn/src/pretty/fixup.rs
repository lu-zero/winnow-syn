use crate::expr::{BinOp, Expr};

use super::expr::{requires_comma_to_be_match_arm, requires_semi_to_be_stmt};
use super::ty::trailing_unparameterized_path;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Precedence {
    Jump,
    Assign,
    Range,
    Or,
    And,
    // Let conditions are stored separately from `Expr`, but occupy this precedence slot.
    #[allow(dead_code)]
    Let,
    Compare,
    BitOr,
    BitXor,
    BitAnd,
    Shift,
    Sum,
    Product,
    Cast,
    Prefix,
    Unambiguous,
}

impl Precedence {
    pub(crate) const MIN: Self = Self::Jump;

    pub(crate) fn of_binop(op: BinOp) -> Self {
        match op {
            BinOp::Add | BinOp::Sub => Self::Sum,
            BinOp::Mul | BinOp::Div | BinOp::Rem => Self::Product,
            BinOp::AndAnd => Self::And,
            BinOp::OrOr => Self::Or,
            BinOp::BitXor => Self::BitXor,
            BinOp::BitAnd => Self::BitAnd,
            BinOp::BitOr => Self::BitOr,
            BinOp::Shl | BinOp::Shr => Self::Shift,
            BinOp::Eq | BinOp::Ne | BinOp::Lt | BinOp::Gt | BinOp::Le | BinOp::Ge => Self::Compare,
            BinOp::Assign
            | BinOp::AddAssign
            | BinOp::SubAssign
            | BinOp::MulAssign
            | BinOp::DivAssign
            | BinOp::RemAssign
            | BinOp::BitAndAssign
            | BinOp::BitOrAssign
            | BinOp::BitXorAssign
            | BinOp::ShlAssign
            | BinOp::ShrAssign => Self::Assign,
        }
    }

    pub(crate) fn of(expr: &Expr) -> Self {
        match expr {
            Expr::Closure { output, .. } => {
                if output.is_some() {
                    Self::Prefix
                } else {
                    Self::Jump
                }
            }
            Expr::Break { expr, .. } | Expr::Return { expr, .. } | Expr::Yield { expr, .. } => {
                if expr.is_some() {
                    Self::Jump
                } else {
                    Self::Unambiguous
                }
            }
            Expr::Become { .. } => Self::Jump,
            Expr::Assign { .. } => Self::Assign,
            Expr::Range { .. } => Self::Range,
            Expr::Binary { op, .. } => Self::of_binop(*op),
            Expr::Cast { .. } => Self::Cast,
            Expr::Unary { .. } | Expr::Borrow { .. } | Expr::RawAddr { .. } => Self::Prefix,
            Expr::Attributed { expr, .. } | Expr::Group { expr, .. } => Self::of(expr),
            Expr::Lit(_)
            | Expr::Path(_)
            | Expr::Macro { .. }
            | Expr::Call { .. }
            | Expr::MethodCall { .. }
            | Expr::Field { .. }
            | Expr::Index { .. }
            | Expr::Try { .. }
            | Expr::Await { .. }
            | Expr::Infer { .. }
            | Expr::Paren { .. }
            | Expr::Tuple { .. }
            | Expr::Array { .. }
            | Expr::Repeat { .. }
            | Expr::Struct { .. }
            | Expr::Block(_)
            | Expr::If { .. }
            | Expr::Match { .. }
            | Expr::Loop { .. }
            | Expr::While { .. }
            | Expr::For { .. }
            | Expr::Continue { .. }
            | Expr::Labeled { .. }
            | Expr::Async { .. }
            | Expr::TryBlock { .. }
            | Expr::Unsafe { .. }
            | Expr::ConstBlock { .. }
            | Expr::Opaque(_) => Self::Unambiguous,
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct FixupContext {
    previous_operator: Precedence,
    next_operator: Precedence,
    stmt: bool,
    leftmost_subexpression_in_stmt: bool,
    match_arm: bool,
    leftmost_subexpression_in_match_arm: bool,
    condition: bool,
    rightmost_subexpression_in_condition: bool,
    leftmost_subexpression_in_optional_operand: bool,
    next_operator_can_begin_expr: bool,
    next_operator_can_continue_expr: bool,
    next_operator_can_begin_generics: bool,
}

impl FixupContext {
    pub(crate) const NONE: Self = Self {
        previous_operator: Precedence::MIN,
        next_operator: Precedence::MIN,
        stmt: false,
        leftmost_subexpression_in_stmt: false,
        match_arm: false,
        leftmost_subexpression_in_match_arm: false,
        condition: false,
        rightmost_subexpression_in_condition: false,
        leftmost_subexpression_in_optional_operand: false,
        next_operator_can_begin_expr: false,
        next_operator_can_continue_expr: false,
        next_operator_can_begin_generics: false,
    };

    pub(crate) const fn new_stmt() -> Self {
        Self {
            stmt: true,
            ..Self::NONE
        }
    }

    pub(crate) const fn new_match_arm() -> Self {
        Self {
            match_arm: true,
            ..Self::NONE
        }
    }

    pub(crate) const fn new_condition() -> Self {
        Self {
            condition: true,
            rightmost_subexpression_in_condition: true,
            ..Self::NONE
        }
    }

    pub(crate) fn leftmost_subexpression_with_operator(
        &self,
        expr: &Expr,
        can_begin_expr: bool,
        can_begin_generics: bool,
        precedence: Precedence,
    ) -> (Precedence, Self) {
        let mut fixup = *self;
        fixup.next_operator = precedence;
        fixup.leftmost_subexpression_in_stmt |= fixup.stmt;
        fixup.leftmost_subexpression_in_match_arm |= fixup.match_arm;
        fixup.stmt = false;
        fixup.match_arm = false;
        fixup.rightmost_subexpression_in_condition = false;
        fixup.next_operator_can_begin_expr = can_begin_expr;
        fixup.next_operator_can_continue_expr = true;
        fixup.next_operator_can_begin_generics = can_begin_generics;
        let precedence = fixup.leftmost_subexpression_precedence(expr);
        (precedence, fixup)
    }

    pub(crate) fn leftmost_subexpression_with_dot(&self, expr: &Expr) -> (Precedence, Self) {
        self.leftmost_subexpression_with_operator(expr, false, false, Precedence::Unambiguous)
    }

    fn leftmost_subexpression_precedence(&self, expr: &Expr) -> Precedence {
        if !self.next_operator_can_begin_expr || self.next_operator == Precedence::Range {
            if scan_right(expr, self, Precedence::MIN, 0, 0) == Scan::Bailout
                && scan_left(expr, self)
            {
                return Precedence::Unambiguous;
            }
        }
        self.precedence(expr)
    }

    pub(crate) fn rightmost_subexpression(
        &self,
        expr: &Expr,
        precedence: Precedence,
    ) -> (Precedence, Self) {
        let fixup = self.rightmost_subexpression_fixup(false, false, precedence);
        let precedence = fixup.rightmost_subexpression_precedence(expr);
        (precedence, fixup)
    }

    pub(crate) fn rightmost_subexpression_fixup(
        &self,
        reset_allow_struct: bool,
        optional_operand: bool,
        precedence: Precedence,
    ) -> Self {
        let mut fixup = *self;
        fixup.previous_operator = precedence;
        fixup.stmt = false;
        fixup.leftmost_subexpression_in_stmt = false;
        fixup.match_arm = false;
        fixup.leftmost_subexpression_in_match_arm = false;
        fixup.condition = self.condition && !reset_allow_struct;
        fixup.leftmost_subexpression_in_optional_operand = self.condition && optional_operand;
        fixup
    }

    pub(crate) fn rightmost_subexpression_precedence(&self, expr: &Expr) -> Precedence {
        let default = self.precedence(expr);
        let above_previous = if matches!(
            self.previous_operator,
            Precedence::Assign | Precedence::Let | Precedence::Prefix
        ) {
            default < self.previous_operator
        } else {
            default <= self.previous_operator
        };
        let below_next = if matches!(
            self.next_operator,
            Precedence::Range | Precedence::Or | Precedence::And
        ) {
            true
        } else {
            !self.next_operator_can_begin_expr
        };
        if above_previous
            && below_next
            && matches!(
                scan_right(expr, self, self.previous_operator, 1, 0),
                Scan::Bailout | Scan::Fail
            )
            && scan_left(expr, self)
        {
            Precedence::Prefix
        } else {
            default
        }
    }

    pub(crate) fn parenthesize(&self, expr: &Expr) -> bool {
        if let Expr::Group { expr, .. } = expr {
            return self.parenthesize(expr);
        }
        (self.leftmost_subexpression_in_stmt && !requires_semi_to_be_stmt(expr))
            || (self.leftmost_subexpression_in_match_arm && !requires_comma_to_be_match_arm(expr))
            || (self.condition && matches!(expr, Expr::Struct { .. }))
            || (self.rightmost_subexpression_in_condition
                && matches!(
                    expr,
                    Expr::Return { expr: None, .. } | Expr::Yield { expr: None, .. }
                ))
            || (self.rightmost_subexpression_in_condition
                && !self.condition
                && matches!(
                    expr,
                    Expr::Break { expr: None, .. } | Expr::Path(_) | Expr::Range { end: None, .. }
                ))
            || (self.leftmost_subexpression_in_optional_operand && matches!(expr, Expr::Block(_)))
    }

    fn precedence(&self, expr: &Expr) -> Precedence {
        if let Expr::Attributed { expr, .. } | Expr::Group { expr, .. } = expr {
            return self.precedence(expr);
        }
        if self.next_operator_can_begin_expr
            && matches!(
                expr,
                Expr::Break { expr: None, .. }
                    | Expr::Return { expr: None, .. }
                    | Expr::Yield { expr: None, .. }
            )
        {
            return Precedence::Jump;
        }
        if !self.next_operator_can_continue_expr
            && matches!(
                expr,
                Expr::Break { .. }
                    | Expr::Closure { .. }
                    | Expr::Return { .. }
                    | Expr::Yield { .. }
                    | Expr::Range { start: None, .. }
            )
        {
            return Precedence::Prefix;
        }
        if self.next_operator_can_begin_generics
            && matches!(expr, Expr::Cast { ty, .. } if trailing_unparameterized_path(ty))
        {
            return Precedence::MIN;
        }
        Precedence::of(expr)
    }
}

fn scan_left(expr: &Expr, fixup: &FixupContext) -> bool {
    match expr {
        Expr::Assign { .. } => fixup.previous_operator <= Precedence::Assign,
        Expr::Binary { op, .. } => {
            if op.is_assign() {
                fixup.previous_operator <= Precedence::Assign
            } else {
                fixup.previous_operator < Precedence::of_binop(*op)
            }
        }
        Expr::Cast { .. } => fixup.previous_operator < Precedence::Cast,
        Expr::Range { start, .. } => {
            start.is_none() || fixup.previous_operator < Precedence::Assign
        }
        Expr::Attributed { expr, .. } | Expr::Group { expr, .. } => scan_left(expr, fixup),
        Expr::Lit(_)
        | Expr::Path(_)
        | Expr::Macro { .. }
        | Expr::Unary { .. }
        | Expr::Call { .. }
        | Expr::MethodCall { .. }
        | Expr::Field { .. }
        | Expr::Index { .. }
        | Expr::Try { .. }
        | Expr::Await { .. }
        | Expr::Borrow { .. }
        | Expr::RawAddr { .. }
        | Expr::Infer { .. }
        | Expr::Paren { .. }
        | Expr::Tuple { .. }
        | Expr::Array { .. }
        | Expr::Repeat { .. }
        | Expr::Struct { .. }
        | Expr::Block(_)
        | Expr::Closure { .. }
        | Expr::If { .. }
        | Expr::Match { .. }
        | Expr::Loop { .. }
        | Expr::While { .. }
        | Expr::For { .. }
        | Expr::Return { .. }
        | Expr::Become { .. }
        | Expr::Break { .. }
        | Expr::Continue { .. }
        | Expr::Labeled { .. }
        | Expr::Async { .. }
        | Expr::TryBlock { .. }
        | Expr::Unsafe { .. }
        | Expr::Yield { .. }
        | Expr::ConstBlock { .. }
        | Expr::Opaque(_) => true,
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Scan {
    Fail,
    Bailout,
    Consume,
}

fn scan_to_offset(scan: Scan) -> usize {
    match scan {
        Scan::Consume => 1,
        Scan::Fail | Scan::Bailout => 0,
    }
}

fn scan_right(
    expr: &Expr,
    fixup: &FixupContext,
    precedence: Precedence,
    fail_offset: usize,
    bailout_offset: usize,
) -> Scan {
    let consume_by_precedence = if fixup.next_operator == Precedence::MIN
        || match fixup.next_operator {
            Precedence::Assign | Precedence::Compare => precedence <= fixup.next_operator,
            _ => precedence < fixup.next_operator,
        } {
        Scan::Consume
    } else {
        Scan::Bailout
    };
    if fixup.parenthesize(expr) {
        return consume_by_precedence;
    }

    let scan = match expr {
        Expr::Assign { right, .. } => scan_right(
            right,
            fixup,
            Precedence::Assign,
            fail_offset,
            bailout_offset,
        ),
        Expr::Binary { op, right, .. } => scan_right(
            right,
            fixup,
            Precedence::of_binop(*op),
            fail_offset,
            bailout_offset,
        ),
        Expr::Unary { expr, .. } | Expr::Borrow { expr, .. } | Expr::RawAddr { expr, .. } => {
            scan_right(
                expr,
                fixup,
                Precedence::Prefix,
                fail_offset + scan_to_offset(Scan::Consume),
                bailout_offset + scan_to_offset(Scan::Consume),
            )
        }
        Expr::Range { end: Some(end), .. } => scan_right(
            end,
            fixup,
            Precedence::Range,
            fail_offset,
            bailout_offset + 1,
        ),
        Expr::Break {
            expr: Some(expr), ..
        }
        | Expr::Return {
            expr: Some(expr), ..
        }
        | Expr::Yield {
            expr: Some(expr), ..
        } => scan_right(expr, fixup, Precedence::Jump, fail_offset, bailout_offset),
        Expr::Become { expr, .. } => {
            scan_right(expr, fixup, Precedence::Jump, fail_offset, bailout_offset)
        }
        Expr::Closure { .. } => Scan::Consume,
        Expr::Attributed { expr, .. } | Expr::Group { expr, .. } => {
            scan_right(expr, fixup, precedence, fail_offset, bailout_offset)
        }
        Expr::Range { end: None, .. }
            if matches!(fixup.next_operator, Precedence::Assign | Precedence::Range) =>
        {
            Scan::Fail
        }
        Expr::Lit(_)
        | Expr::Path(_)
        | Expr::Macro { .. }
        | Expr::Cast { .. }
        | Expr::Call { .. }
        | Expr::MethodCall { .. }
        | Expr::Field { .. }
        | Expr::Index { .. }
        | Expr::Try { .. }
        | Expr::Await { .. }
        | Expr::Infer { .. }
        | Expr::Paren { .. }
        | Expr::Tuple { .. }
        | Expr::Array { .. }
        | Expr::Repeat { .. }
        | Expr::Struct { .. }
        | Expr::Block(_)
        | Expr::If { .. }
        | Expr::Match { .. }
        | Expr::Loop { .. }
        | Expr::While { .. }
        | Expr::For { .. }
        | Expr::Return { expr: None, .. }
        | Expr::Break { expr: None, .. }
        | Expr::Continue { .. }
        | Expr::Labeled { .. }
        | Expr::Async { .. }
        | Expr::TryBlock { .. }
        | Expr::Unsafe { .. }
        | Expr::Yield { expr: None, .. }
        | Expr::ConstBlock { .. }
        | Expr::Range { .. }
        | Expr::Opaque(_) => consume_by_precedence,
    };

    // Nested right edges prefer extra parentheses over changing the parse at a nonzero offset.
    match scan {
        Scan::Consume if bailout_offset > 0 => Scan::Bailout,
        Scan::Bailout if fail_offset > 0 => Scan::Fail,
        _ => scan,
    }
}
