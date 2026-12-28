use crate::expr::{
    BinOp, Block, Cond, Expr, Label, Lit, MatchArm, Member, Stmt, StmtKind, StructField,
};
use crate::path::GenericArgs;
use crate::ty::Type;
use proc_macro2::{Delimiter, Ident, TokenStream};

use super::attr::{leading_attrs, outer_attrs};
use super::fixup::{FixupContext, Precedence};
use super::lit::lit;
use super::mac::mac;
use super::member::member;
use super::path::{generic_args, path, PathKind};
use super::token::{ident, lifetime, token_punct, token_stream};
use super::ty::ty;
use super::{delimited, BreakToken, Pretty, Printer, INDENT};

pub(crate) fn expr(printer: &mut Printer, value: &Expr, fixup: FixupContext) {
    let parenthesized = fixup.parenthesize(value);
    if parenthesized {
        printer.word("(");
    }
    expr_inner(
        printer,
        value,
        false,
        if parenthesized {
            FixupContext::NONE
        } else {
            fixup
        },
    );
    if parenthesized {
        printer.word(")");
    }
}

pub(crate) fn expr_beginning_of_line(
    printer: &mut Printer,
    value: &Expr,
    needs_paren: bool,
    beginning_of_line: bool,
    fixup: FixupContext,
) {
    let needs_paren = needs_paren || fixup.parenthesize(value);
    if needs_paren {
        printer.word("(");
    }
    let fixup = if needs_paren {
        FixupContext::NONE
    } else {
        fixup
    };
    match value {
        Expr::Await { .. }
        | Expr::Field { .. }
        | Expr::Index { .. }
        | Expr::MethodCall { .. }
        | Expr::Try { .. } => expr_inner(printer, value, beginning_of_line, fixup),
        Expr::Group { expr, .. } => {
            expr_beginning_of_line(printer, expr, false, beginning_of_line, fixup)
        }
        Expr::Lit(_)
        | Expr::Path(_)
        | Expr::Macro { .. }
        | Expr::Unary { .. }
        | Expr::Binary { .. }
        | Expr::Assign { .. }
        | Expr::Cast { .. }
        | Expr::Range { .. }
        | Expr::Call { .. }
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
        | Expr::Attributed { .. }
        | Expr::Opaque(_) => expr(printer, value, fixup),
    }
    if needs_paren {
        printer.word(")");
    }
}

fn expr_inner(printer: &mut Printer, value: &Expr, beginning_of_line: bool, fixup: FixupContext) {
    match value {
        Expr::Lit(value) => lit(printer, value),
        Expr::Path(value) => path(printer, value, PathKind::Expr),
        Expr::Macro {
            path,
            delimiter,
            args,
            ..
        } => mac(printer, path, None, *delimiter, args),
        Expr::Unary { op, expr, .. } => unary(printer, *op, expr, fixup),
        Expr::Binary {
            op, left, right, ..
        } => binary(printer, *op, left, right, fixup),
        Expr::Assign {
            op, left, right, ..
        } => assign(printer, *op, left, right, fixup),
        Expr::Cast { expr, ty, .. } => cast(printer, expr, ty, fixup),
        Expr::Range { start, op, end, .. } => {
            range(printer, start.as_deref(), *op, end.as_deref(), fixup)
        }
        Expr::Call { func, args, .. } => call(printer, func, args, fixup),
        Expr::MethodCall {
            recv,
            method,
            turbofish,
            args,
            ..
        } => method_call(
            printer,
            recv,
            method,
            turbofish,
            args,
            beginning_of_line,
            fixup,
        ),
        Expr::Field { base, member, .. } => {
            field(printer, base, member, beginning_of_line, fixup);
        }
        Expr::Index { base, index, .. } => {
            self::index(printer, base, index, beginning_of_line, fixup);
        }
        Expr::Try { expr, .. } => try_expr(printer, expr, beginning_of_line, fixup),
        Expr::Await { expr, .. } => await_expr(printer, expr, beginning_of_line, fixup),
        Expr::Borrow { mutable, expr, .. } => borrow(printer, *mutable, expr, fixup),
        Expr::RawAddr { mutable, expr, .. } => raw_addr(printer, *mutable, expr, fixup),
        Expr::Infer { .. } => printer.word("_"),
        Expr::Paren { expr, .. } => {
            printer.word("(");
            self::expr(printer, expr, FixupContext::NONE);
            printer.word(")");
        }
        Expr::Group { expr, .. } => self::expr(printer, expr, fixup),
        Expr::Tuple { elems, .. } => tuple(printer, elems),
        Expr::Array { elems, .. } => array(printer, elems),
        Expr::Repeat { elem, len, .. } => {
            printer.word("[");
            expr(printer, elem, FixupContext::NONE);
            printer.word("; ");
            expr(printer, len, FixupContext::NONE);
            printer.word("]");
        }
        Expr::Struct {
            path,
            fields,
            dot2,
            rest,
            ..
        } => struct_expr(printer, path, fields, *dot2, rest.as_deref()),
        Expr::Block(block) => {
            printer.cbox(INDENT);
            small_block(printer, block);
            printer.end();
        }
        Expr::Closure {
            binder,
            async_span,
            move_span,
            params,
            output,
            body,
            ..
        } => closure(
            printer,
            binder.as_deref(),
            async_span.is_some(),
            move_span.is_some(),
            params,
            output.as_deref(),
            body,
            fixup,
        ),
        Expr::If {
            cond, then, else_, ..
        } => if_expr(printer, cond, then, else_.as_deref()),
        Expr::Match { expr, arms, .. } => match_expr(printer, expr, arms),
        Expr::Loop { label, body, .. } => loop_expr(printer, label.as_ref(), body),
        Expr::While {
            label, cond, body, ..
        } => while_expr(printer, label.as_ref(), cond, body),
        Expr::For {
            label,
            pat,
            expr,
            body,
            ..
        } => for_expr(printer, label.as_ref(), pat, expr, body),
        Expr::Return { expr, .. } => {
            printer.word("return");
            if let Some(expr) = expr {
                printer.nbsp();
                let fixup = fixup.rightmost_subexpression_fixup(true, false, Precedence::Jump);
                self::expr(printer, expr, fixup);
            }
        }
        Expr::Become { expr, .. } => {
            printer.word("become");
            printer.nbsp();
            let fixup = fixup.rightmost_subexpression_fixup(true, false, Precedence::Jump);
            self::expr(printer, expr, fixup);
        }
        Expr::Break { label, expr, .. } => {
            break_expr(printer, label.as_ref(), expr.as_deref(), fixup)
        }
        Expr::Continue { label, .. } => {
            printer.word("continue");
            if let Some(label) = label {
                printer.nbsp();
                lifetime(printer, label);
            }
        }
        Expr::Labeled { label, expr } => {
            self::label(printer, label);
            self::expr(printer, expr, fixup);
        }
        Expr::Async {
            move_span, expr, ..
        } => {
            printer.word("async ");
            if move_span.is_some() {
                printer.word("move ");
            }
            self::expr(printer, expr, FixupContext::NONE);
        }
        Expr::TryBlock { expr, .. } => {
            printer.word("try ");
            self::expr(printer, expr, FixupContext::NONE);
        }
        Expr::Unsafe { expr, .. } => {
            printer.word("unsafe ");
            self::expr(printer, expr, FixupContext::NONE);
        }
        Expr::Yield { expr, .. } => {
            printer.word("yield");
            if let Some(expr) = expr {
                printer.nbsp();
                let fixup = fixup.rightmost_subexpression_fixup(true, false, Precedence::Jump);
                self::expr(printer, expr, fixup);
            }
        }
        Expr::ConstBlock { block, .. } => {
            printer.word("const ");
            printer.cbox(INDENT);
            small_block(printer, block);
            printer.end();
        }
        Expr::Attributed { attrs, expr } => {
            outer_attrs(printer, attrs);
            self::expr(printer, expr, fixup);
        }
        Expr::Opaque(tokens) => token_stream(printer, tokens),
    }
}

fn subexpr(printer: &mut Printer, value: &Expr, needs_paren: bool, fixup: FixupContext) {
    if needs_paren {
        printer.word("(");
    }
    expr(printer, value, fixup);
    if needs_paren {
        printer.word(")");
    }
}

fn prefix_subexpr(
    printer: &mut Printer,
    value: &Expr,
    needs_paren: bool,
    beginning_of_line: bool,
    fixup: FixupContext,
) {
    if needs_paren {
        printer.word("(");
    }
    let fixup = if needs_paren {
        FixupContext::NONE
    } else {
        fixup
    };
    match value {
        Expr::Await { expr, .. } => prefix_await(printer, expr, beginning_of_line, fixup),
        Expr::Call { func, args, .. } => prefix_call(printer, func, args, beginning_of_line, fixup),
        Expr::Field { base, member, .. } => {
            prefix_field(printer, base, member, beginning_of_line, fixup);
        }
        Expr::Index { base, index, .. } => {
            prefix_index(printer, base, index, beginning_of_line, fixup);
        }
        Expr::MethodCall {
            recv,
            method,
            turbofish,
            args,
            ..
        } => {
            let unindent = beginning_of_line && is_short_ident(recv);
            prefix_method_call(
                printer,
                recv,
                method,
                turbofish,
                args,
                beginning_of_line,
                unindent,
                fixup,
            );
        }
        Expr::Try { expr, .. } => prefix_try(printer, expr, beginning_of_line, fixup),
        Expr::Group { expr, .. } => prefix_subexpr(printer, expr, false, beginning_of_line, fixup),
        Expr::Lit(_)
        | Expr::Path(_)
        | Expr::Macro { .. }
        | Expr::Unary { .. }
        | Expr::Binary { .. }
        | Expr::Assign { .. }
        | Expr::Cast { .. }
        | Expr::Range { .. }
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
        | Expr::Attributed { .. }
        | Expr::Opaque(_) => {
            printer.cbox(-INDENT);
            expr_beginning_of_line(printer, value, false, beginning_of_line, fixup);
            printer.end();
        }
    }
    if needs_paren {
        printer.word(")");
    }
}

fn can_begin_expr(op: BinOp) -> bool {
    matches!(
        op,
        BinOp::Sub
            | BinOp::Mul
            | BinOp::AndAnd
            | BinOp::OrOr
            | BinOp::BitAnd
            | BinOp::BitOr
            | BinOp::Shl
            | BinOp::Lt
    )
}

fn can_begin_generics(op: BinOp) -> bool {
    matches!(op, BinOp::Shl | BinOp::Lt)
}

fn binary(printer: &mut Printer, op: BinOp, left: &Expr, right: &Expr, fixup: FixupContext) {
    let precedence = Precedence::of_binop(op);
    let (left_precedence, left_fixup) = fixup.leftmost_subexpression_with_operator(
        left,
        can_begin_expr(op),
        can_begin_generics(op),
        precedence,
    );
    let (right_precedence, right_fixup) = fixup.rightmost_subexpression(right, precedence);
    let left_paren = if precedence == Precedence::Assign {
        left_precedence <= Precedence::Range
    } else if precedence == Precedence::Compare {
        left_precedence <= precedence
    } else {
        left_precedence < precedence
    };
    let right_paren = precedence != Precedence::Assign && right_precedence <= precedence;

    printer.ibox(INDENT);
    printer.ibox(-INDENT);
    subexpr(printer, left, left_paren, left_fixup);
    printer.end();
    printer.space();
    printer.word(op.as_str());
    printer.nbsp();
    subexpr(printer, right, right_paren, right_fixup);
    printer.end();
}

fn assign(printer: &mut Printer, op: BinOp, left: &Expr, right: &Expr, fixup: FixupContext) {
    let (left_precedence, left_fixup) =
        fixup.leftmost_subexpression_with_operator(left, false, false, Precedence::Assign);
    let (_, right_fixup) = fixup.rightmost_subexpression(right, Precedence::Assign);
    printer.ibox(0);
    subexpr(
        printer,
        left,
        left_precedence <= Precedence::Range,
        left_fixup,
    );
    printer.word(" ");
    printer.word(op.as_str());
    printer.word(" ");
    printer.neverbreak();
    expr(printer, right, right_fixup);
    printer.end();
}

fn cast(printer: &mut Printer, value: &Expr, ty_: &Type, fixup: FixupContext) {
    let (left_precedence, left_fixup) =
        fixup.leftmost_subexpression_with_operator(value, false, false, Precedence::Cast);
    printer.ibox(INDENT);
    printer.ibox(-INDENT);
    subexpr(
        printer,
        value,
        left_precedence < Precedence::Cast,
        left_fixup,
    );
    printer.end();
    printer.space();
    printer.word("as ");
    ty(printer, ty_);
    printer.end();
}

fn range(
    printer: &mut Printer,
    start: Option<&Expr>,
    op: crate::expr::RangeOp,
    end: Option<&Expr>,
    fixup: FixupContext,
) {
    if let Some(start) = start {
        let (left_precedence, left_fixup) =
            fixup.leftmost_subexpression_with_operator(start, true, false, Precedence::Range);
        subexpr(
            printer,
            start,
            left_precedence <= Precedence::Range,
            left_fixup,
        );
    } else if printer.ends_with('.') {
        printer.nbsp();
    }
    printer.word(op.as_str());
    if let Some(end) = end {
        let right_fixup = fixup.rightmost_subexpression_fixup(false, true, Precedence::Range);
        let right_precedence = right_fixup.rightmost_subexpression_precedence(end);
        subexpr(
            printer,
            end,
            right_precedence <= Precedence::Range,
            right_fixup,
        );
    }
}

fn call(printer: &mut Printer, func: &Expr, args: &[Expr], fixup: FixupContext) {
    let (left_precedence, left_fixup) =
        fixup.leftmost_subexpression_with_operator(func, true, false, Precedence::Unambiguous);
    let named_field = matches!(
        func,
        Expr::Field {
            member: Member::Named(_),
            ..
        }
    );
    expr_beginning_of_line(
        printer,
        func,
        named_field || left_precedence < Precedence::Unambiguous,
        false,
        left_fixup,
    );
    printer.word("(");
    call_args(printer, args);
    printer.word(")");
}

fn prefix_call(
    printer: &mut Printer,
    func: &Expr,
    args: &[Expr],
    beginning_of_line: bool,
    fixup: FixupContext,
) {
    let (left_precedence, left_fixup) =
        fixup.leftmost_subexpression_with_operator(func, true, false, Precedence::Unambiguous);
    let named_field = matches!(
        func,
        Expr::Field {
            member: Member::Named(_),
            ..
        }
    );
    prefix_subexpr(
        printer,
        func,
        named_field || left_precedence < Precedence::Unambiguous,
        beginning_of_line,
        left_fixup,
    );
    printer.word("(");
    call_args(printer, args);
    printer.word(")");
}

fn call_args(printer: &mut Printer, args: &[Expr]) {
    if let [arg] = args {
        if blocklike(arg) {
            expr(printer, arg, FixupContext::NONE);
            return;
        }
    }
    printer.cbox(INDENT);
    printer.zerobreak();
    for item in delimited(args.iter()) {
        expr(printer, item.value, FixupContext::NONE);
        printer.trailing_comma(item.is_last);
    }
    printer.offset(-INDENT);
    printer.end();
}

fn is_short_ident(value: &Expr) -> bool {
    let Expr::Path(path) = value else {
        return false;
    };
    if path.qself.is_some() || path.leading_colon || path.segments.len() != 1 {
        return false;
    }
    let segment = &path.segments[0];
    segment.args.args.is_empty()
        && !segment.args.bracketed
        && segment.ident.to_string().len() <= INDENT as usize
}

fn chain_break(printer: &mut Printer, recv: &Expr, beginning_of_line: bool) {
    if beginning_of_line && is_short_ident(recv) {
        return;
    }
    let no_break = if printer.ends_with('.') {
        Some(' ')
    } else {
        None
    };
    printer.scan_break(BreakToken {
        no_break,
        ..BreakToken::default()
    });
}

fn method_call(
    printer: &mut Printer,
    recv: &Expr,
    method: &Ident,
    turbofish: &GenericArgs,
    args: &[Expr],
    beginning_of_line: bool,
    fixup: FixupContext,
) {
    printer.cbox(INDENT);
    let unindent = beginning_of_line && is_short_ident(recv);
    prefix_method_call(
        printer,
        recv,
        method,
        turbofish,
        args,
        beginning_of_line,
        unindent,
        fixup,
    );
    printer.end();
}

fn prefix_method_call(
    printer: &mut Printer,
    recv: &Expr,
    method: &Ident,
    turbofish: &GenericArgs,
    args: &[Expr],
    beginning_of_line: bool,
    unindent_call_args: bool,
    fixup: FixupContext,
) {
    let (left_precedence, left_fixup) = fixup.leftmost_subexpression_with_dot(recv);
    prefix_subexpr(
        printer,
        recv,
        left_precedence < Precedence::Unambiguous,
        beginning_of_line,
        left_fixup,
    );
    chain_break(printer, recv, beginning_of_line);
    printer.word(".");
    ident(printer, method);
    if !turbofish.args.is_empty() || turbofish.bracketed {
        generic_args(printer, turbofish, PathKind::Expr);
    }
    printer.cbox(if unindent_call_args { -INDENT } else { 0 });
    printer.word("(");
    call_args(printer, args);
    printer.word(")");
    printer.end();
}

fn field(
    printer: &mut Printer,
    base: &Expr,
    member_: &Member,
    beginning_of_line: bool,
    fixup: FixupContext,
) {
    printer.cbox(INDENT);
    prefix_field(printer, base, member_, beginning_of_line, fixup);
    printer.end();
}

fn prefix_field(
    printer: &mut Printer,
    base: &Expr,
    member_: &Member,
    beginning_of_line: bool,
    fixup: FixupContext,
) {
    let (left_precedence, left_fixup) = fixup.leftmost_subexpression_with_dot(base);
    prefix_subexpr(
        printer,
        base,
        left_precedence < Precedence::Unambiguous,
        beginning_of_line,
        left_fixup,
    );
    chain_break(printer, base, beginning_of_line);
    printer.word(".");
    member(printer, member_);
}

fn await_expr(printer: &mut Printer, value: &Expr, beginning_of_line: bool, fixup: FixupContext) {
    printer.cbox(INDENT);
    prefix_await(printer, value, beginning_of_line, fixup);
    printer.end();
}

fn prefix_await(printer: &mut Printer, value: &Expr, beginning_of_line: bool, fixup: FixupContext) {
    let (left_precedence, left_fixup) = fixup.leftmost_subexpression_with_dot(value);
    prefix_subexpr(
        printer,
        value,
        left_precedence < Precedence::Unambiguous,
        beginning_of_line,
        left_fixup,
    );
    chain_break(printer, value, beginning_of_line);
    printer.word(".await");
}

fn try_expr(printer: &mut Printer, value: &Expr, beginning_of_line: bool, fixup: FixupContext) {
    let (left_precedence, left_fixup) = fixup.leftmost_subexpression_with_dot(value);
    expr_beginning_of_line(
        printer,
        value,
        left_precedence < Precedence::Unambiguous,
        beginning_of_line,
        left_fixup,
    );
    printer.word("?");
}

fn prefix_try(printer: &mut Printer, value: &Expr, beginning_of_line: bool, fixup: FixupContext) {
    let (left_precedence, left_fixup) = fixup.leftmost_subexpression_with_dot(value);
    prefix_subexpr(
        printer,
        value,
        left_precedence < Precedence::Unambiguous,
        beginning_of_line,
        left_fixup,
    );
    printer.word("?");
}

fn index(
    printer: &mut Printer,
    base: &Expr,
    index_: &Expr,
    beginning_of_line: bool,
    fixup: FixupContext,
) {
    let (left_precedence, left_fixup) =
        fixup.leftmost_subexpression_with_operator(base, true, false, Precedence::Unambiguous);
    expr_beginning_of_line(
        printer,
        base,
        left_precedence < Precedence::Unambiguous,
        beginning_of_line,
        left_fixup,
    );
    printer.word("[");
    expr(printer, index_, FixupContext::NONE);
    printer.word("]");
}

fn prefix_index(
    printer: &mut Printer,
    base: &Expr,
    index_: &Expr,
    beginning_of_line: bool,
    fixup: FixupContext,
) {
    let (left_precedence, left_fixup) =
        fixup.leftmost_subexpression_with_operator(base, true, false, Precedence::Unambiguous);
    prefix_subexpr(
        printer,
        base,
        left_precedence < Precedence::Unambiguous,
        beginning_of_line,
        left_fixup,
    );
    printer.word("[");
    expr(printer, index_, FixupContext::NONE);
    printer.word("]");
}

fn tuple(printer: &mut Printer, elements: &[Expr]) {
    printer.word("(");
    printer.cbox(INDENT);
    printer.zerobreak();
    for item in delimited(elements.iter()) {
        expr(printer, item.value, FixupContext::NONE);
        if elements.len() == 1 {
            printer.word(",");
            printer.zerobreak();
        } else {
            printer.trailing_comma(item.is_last);
        }
    }
    printer.offset(-INDENT);
    printer.end();
    printer.word(")");
}

fn simple_array_element(value: &Expr) -> bool {
    matches!(
        value,
        Expr::Lit(Lit::Int(_) | Lit::Char(_) | Lit::Bool(_) | Lit::Byte { .. })
    )
}

fn array(printer: &mut Printer, elements: &[Expr]) {
    if elements.is_empty() {
        printer.word("[]");
        return;
    }
    if elements.iter().all(simple_array_element) {
        printer.cbox(INDENT);
        printer.word("[");
        printer.zerobreak();
        printer.ibox(0);
        for item in delimited(elements.iter()) {
            expr(printer, item.value, FixupContext::NONE);
            if !item.is_last {
                printer.word(",");
                printer.space();
            }
        }
        printer.end();
        printer.trailing_comma(true);
        printer.offset(-INDENT);
        printer.word("]");
        printer.end();
    } else {
        printer.word("[");
        printer.cbox(INDENT);
        printer.zerobreak();
        for item in delimited(elements.iter()) {
            expr(printer, item.value, FixupContext::NONE);
            printer.trailing_comma(item.is_last);
        }
        printer.offset(-INDENT);
        printer.end();
        printer.word("]");
    }
}

fn struct_expr(
    printer: &mut Printer,
    path_: &crate::path::Path,
    fields: &[StructField],
    dot2: Option<proc_macro2::Span>,
    rest: Option<&Expr>,
) {
    // A destructuring assignment can have the dots without a rest expression.
    let has_rest = dot2.is_some() || rest.is_some();
    printer.cbox(INDENT);
    printer.ibox(-INDENT);
    path(printer, path_, PathKind::Expr);
    printer.end();
    printer.word(" {");
    printer.space_if_nonempty();
    for item in delimited(fields.iter()) {
        field_value(printer, item.value);
        printer.trailing_comma_or_space(item.is_last && !has_rest);
    }
    if has_rest {
        printer.word("..");
        if let Some(rest) = rest {
            expr(printer, rest, FixupContext::NONE);
        }
        printer.space();
    }
    printer.offset(-INDENT);
    printer.end_with_max_width(34);
    printer.word("}");
}

fn field_value(printer: &mut Printer, value: &StructField) {
    outer_attrs(printer, &value.attrs);
    member(printer, &value.member);
    if value.colon.is_some() {
        printer.word(": ");
        printer.ibox(0);
        expr(printer, &value.expr, FixupContext::NONE);
        printer.end();
    }
}

fn inline_block_expr(block: &Block) -> Option<&Expr> {
    if block.stmts.len() != 1 {
        return None;
    }
    let stmt = &block.stmts[0];
    if !stmt.attrs.is_empty() || stmt.semi {
        return None;
    }
    match &stmt.kind {
        StmtKind::Expr(expr) => Some(expr),
        StmtKind::Let { .. } | StmtKind::Item(_) | StmtKind::Empty => None,
    }
}

pub(crate) fn small_block(printer: &mut Printer, block: &Block) {
    printer.word("{");
    if block.stmts.is_empty() {
        printer.word("}");
        return;
    }
    if let Some(expr) = inline_block_expr(block) {
        printer.space();
        self::expr(printer, expr, FixupContext::NONE);
        printer.space();
        printer.offset(-INDENT);
        printer.word("}");
        return;
    }
    printer.space();
    statements(printer, &block.stmts);
    printer.offset(-INDENT);
    printer.word("}");
}

fn expr_as_small_block(printer: &mut Printer, value: &Expr, indent: isize) {
    printer.word("{");
    printer.space();
    printer.ibox(indent);
    expr_beginning_of_line(printer, value, false, true, FixupContext::new_stmt());
    printer.end();
    printer.space();
    printer.offset(-INDENT);
    printer.word("}");
}

fn statements(printer: &mut Printer, stmts: &[Stmt]) {
    for (index, stmt) in stmts.iter().enumerate() {
        self::stmt(printer, stmt, index + 1 == stmts.len());
    }
}

pub(crate) fn stmt(printer: &mut Printer, value: &Stmt, _is_last: bool) {
    leading_attrs(printer, &value.attrs);
    match &value.kind {
        StmtKind::Expr(expr_) => {
            if value.semi {
                printer.ibox(0);
                expr_beginning_of_line(printer, expr_, false, true, FixupContext::new_stmt());
                printer.word(";");
                printer.end();
            } else {
                expr_beginning_of_line(printer, expr_, false, true, FixupContext::new_stmt());
            }
            printer.hardbreak();
        }
        StmtKind::Let {
            pat,
            ty: ty_,
            expr: expr_,
            else_,
        } => {
            printer.ibox(0);
            printer.word("let ");
            token_stream(printer, pat);
            if let Some((_, ty_)) = ty_ {
                printer.word(": ");
                ty(printer, ty_);
            }
            if let Some(expr_) = expr_ {
                printer.word(" = ");
                printer.neverbreak();
                expr(printer, expr_, FixupContext::NONE);
            }
            if let Some(else_) = else_ {
                printer.word(" else ");
                printer.cbox(INDENT);
                small_block(printer, else_);
                printer.end();
            }
            printer.word(";");
            printer.end();
            printer.hardbreak();
        }
        StmtKind::Item(tokens) => {
            token_stream(printer, tokens);
            printer.hardbreak();
        }
        StmtKind::Empty => {
            printer.word(";");
            printer.hardbreak();
        }
    }
}

fn closure(
    printer: &mut Printer,
    binder: Option<&[crate::ty::ForLifetime]>,
    async_: bool,
    move_: bool,
    params: &[crate::expr::ClosureParam],
    output: Option<&Type>,
    body: &Expr,
    fixup: FixupContext,
) {
    printer.ibox(0);
    if let Some(binder) = binder {
        printer.word("for<");
        for item in delimited(binder.iter()) {
            super::ty::for_lifetime(printer, item.value);
            printer.trailing_comma(item.is_last);
        }
        printer.word("> ");
    }
    if async_ {
        printer.word("async ");
    }
    if move_ {
        printer.word("move ");
    }
    printer.cbox(INDENT);
    printer.word("|");
    for (index, param) in params.iter().enumerate() {
        if index == 0 {
            printer.zerobreak();
        }
        outer_attrs(printer, &param.attrs);
        token_stream(printer, &param.pat);
        if let Some((_, ty_)) = &param.ty {
            printer.word(": ");
            ty(printer, ty_);
        }
        if index + 1 != params.len() {
            printer.word(",");
            printer.space();
        }
    }

    let body_fixup = fixup.rightmost_subexpression_fixup(true, false, Precedence::Jump);
    if let Some(output) = output {
        if !params.is_empty() {
            printer.trailing_comma(true);
            printer.offset(-INDENT);
        }
        printer.word("|");
        printer.end();
        printer.word(" -> ");
        ty(printer, output);
        printer.nbsp();
        printer.neverbreak();
        if as_block(body).is_some() {
            expr(printer, body, body_fixup);
        } else {
            printer.cbox(INDENT);
            expr_as_small_block(printer, body, 0);
            printer.end();
        }
    } else {
        printer.word("|");
        printer.space();
        printer.offset(-INDENT);
        printer.end();
        printer.neverbreak();
        if !blocklike(body) {
            printer.cbox(INDENT);
            let okay_to_brace = parseable_as_stmt(body);
            printer.scan_break(BreakToken {
                pre_break: Some(if okay_to_brace { '{' } else { '(' }),
                ..BreakToken::default()
            });
            expr(printer, body, body_fixup);
            printer.scan_break(BreakToken {
                offset: -INDENT,
                pre_break: if okay_to_brace && add_semi(body) {
                    Some(';')
                } else {
                    None
                },
                post_break: if okay_to_brace { "}" } else { ")" },
                ..BreakToken::default()
            });
            printer.end();
        } else {
            expr(printer, body, body_fixup);
        }
    }
    printer.end();
}

fn if_expr(printer: &mut Printer, cond: &Cond, then: &Block, else_: Option<&Expr>) {
    printer.cbox(INDENT);
    printer.word("if ");
    printer.cbox(-INDENT);
    condition(printer, cond);
    printer.end();
    printer.nbsp();
    small_block(printer, then);

    let mut current_else = else_;
    loop {
        let Some(else_branch) = current_else else {
            break;
        };
        printer.word(" else ");
        match else_branch {
            Expr::If {
                cond, then, else_, ..
            } => {
                printer.word("if ");
                printer.cbox(-INDENT);
                condition(printer, cond);
                printer.end();
                printer.nbsp();
                small_block(printer, then);
                current_else = else_.as_deref();
                continue;
            }
            Expr::Block(block) => small_block(printer, block),
            other => expr_as_small_block(printer, other, INDENT),
        }
        break;
    }
    printer.end();
}

fn condition(printer: &mut Printer, value: &Cond) {
    printer.cbox(0);
    condition_inner(printer, value);
    printer.end();
}

fn condition_inner(printer: &mut Printer, value: &Cond) {
    match value {
        Cond::Expr(expr_) => expr(printer, expr_, FixupContext::new_condition()),
        Cond::Let { pat, expr, .. } => {
            printer.word("let ");
            token_stream(printer, pat);
            printer.word(" = ");
            printer.neverbreak();
            self::expr(printer, expr, FixupContext::new_condition());
        }
        Cond::Chain(parts) => {
            for (index, part) in parts.iter().enumerate() {
                if index > 0 {
                    printer.word(" && ");
                }
                condition_inner(printer, part);
            }
        }
    }
}

fn condition_expr(printer: &mut Printer, value: &Expr) {
    printer.cbox(0);
    expr(printer, value, FixupContext::new_condition());
    printer.end();
}

fn match_expr(printer: &mut Printer, scrutinee: &Expr, arms: &[MatchArm]) {
    printer.ibox(0);
    printer.word("match ");
    condition_expr(printer, scrutinee);
    printer.nbsp();
    printer.word("{");
    printer.neverbreak();
    printer.cbox(INDENT);
    printer.hardbreak_if_nonempty();
    for arm in arms {
        match_arm(printer, arm);
        printer.hardbreak();
    }
    printer.offset(-INDENT);
    printer.end();
    printer.word("}");
    printer.end();
}

fn match_arm(printer: &mut Printer, value: &MatchArm) {
    printer.ibox(0);
    token_stream(printer, &value.pat);
    if let Some(guard) = &value.guard {
        printer.word(" if ");
        condition(printer, guard);
    }
    printer.word(" => ");

    if let Some(block) = as_block(&value.body) {
        if let Some(inner) = inline_block_expr(block) {
            printer.neverbreak();
            printer.cbox(INDENT);
            arm_body_breaks(printer, inner);
            printer.end();
            printer.end();
            return;
        }
        printer.word("{");
        printer.neverbreak();
        printer.cbox(INDENT);
        printer.hardbreak_if_nonempty();
        statements(printer, &block.stmts);
        printer.offset(-INDENT);
        printer.end();
        printer.word("}");
    } else {
        printer.neverbreak();
        printer.cbox(INDENT);
        arm_body_breaks(printer, &value.body);
        printer.end();
    }
    printer.end();
}

fn arm_body_breaks(printer: &mut Printer, body: &Expr) {
    let okay_to_brace = parseable_as_stmt(body);
    printer.scan_break(BreakToken {
        pre_break: Some(if okay_to_brace { '{' } else { '(' }),
        ..BreakToken::default()
    });
    expr_beginning_of_line(printer, body, false, true, FixupContext::new_match_arm());
    printer.scan_break(BreakToken {
        offset: -INDENT,
        pre_break: if okay_to_brace && add_semi(body) {
            Some(';')
        } else {
            None
        },
        post_break: if okay_to_brace { "}" } else { ")," },
        no_break: if requires_comma_to_be_match_arm(body) {
            Some(',')
        } else {
            None
        },
        ..BreakToken::default()
    });
}

fn label(printer: &mut Printer, value: &Label) {
    lifetime(printer, &value.name);
    printer.word(": ");
}

fn loop_expr(printer: &mut Printer, label_: Option<&Label>, body: &Block) {
    if let Some(label_) = label_ {
        label(printer, label_);
    }
    printer.word("loop {");
    printer.cbox(INDENT);
    printer.hardbreak_if_nonempty();
    statements(printer, &body.stmts);
    printer.offset(-INDENT);
    printer.end();
    printer.word("}");
}

fn while_expr(printer: &mut Printer, label_: Option<&Label>, cond: &Cond, body: &Block) {
    if let Some(label_) = label_ {
        label(printer, label_);
    }
    printer.word("while ");
    condition(printer, cond);
    printer.nbsp();
    printer.word("{");
    printer.neverbreak();
    printer.cbox(INDENT);
    printer.hardbreak_if_nonempty();
    statements(printer, &body.stmts);
    printer.offset(-INDENT);
    printer.end();
    printer.word("}");
}

fn for_expr(
    printer: &mut Printer,
    label_: Option<&Label>,
    pat: &TokenStream,
    scrutinee: &Expr,
    body: &Block,
) {
    printer.ibox(0);
    if let Some(label_) = label_ {
        label(printer, label_);
    }
    printer.word("for ");
    token_stream(printer, pat);
    printer.word(" in ");
    printer.neverbreak();
    condition_expr(printer, scrutinee);
    printer.nbsp();
    printer.word("{");
    printer.neverbreak();
    printer.cbox(INDENT);
    printer.hardbreak_if_nonempty();
    statements(printer, &body.stmts);
    printer.offset(-INDENT);
    printer.end();
    printer.word("}");
    printer.end();
}

fn unary(printer: &mut Printer, op: char, value: &Expr, fixup: FixupContext) {
    token_punct(printer, op);
    let (right_precedence, right_fixup) = fixup.rightmost_subexpression(value, Precedence::Prefix);
    subexpr(
        printer,
        value,
        right_precedence < Precedence::Prefix,
        right_fixup,
    );
}

fn borrow(printer: &mut Printer, mutable: bool, value: &Expr, fixup: FixupContext) {
    printer.word("&");
    if mutable {
        printer.word("mut ");
    }
    let (right_precedence, right_fixup) = fixup.rightmost_subexpression(value, Precedence::Prefix);
    subexpr(
        printer,
        value,
        right_precedence < Precedence::Prefix,
        right_fixup,
    );
}

fn raw_addr(printer: &mut Printer, mutable: bool, value: &Expr, fixup: FixupContext) {
    printer.word("&raw ");
    printer.word(if mutable { "mut" } else { "const" });
    printer.nbsp();
    let (right_precedence, right_fixup) = fixup.rightmost_subexpression(value, Precedence::Prefix);
    subexpr(
        printer,
        value,
        right_precedence < Precedence::Prefix,
        right_fixup,
    );
}

fn break_expr(
    printer: &mut Printer,
    label_: Option<&Ident>,
    value: Option<&Expr>,
    fixup: FixupContext,
) {
    printer.word("break");
    if let Some(label_) = label_ {
        printer.nbsp();
        lifetime(printer, label_);
    }
    if let Some(value) = value {
        printer.nbsp();
        let fixup = fixup.rightmost_subexpression_fixup(true, true, Precedence::Jump);
        subexpr(
            printer,
            value,
            label_.is_none() && expr_leading_label(value),
            fixup,
        );
    }
}

/// Unwraps invisible groups and attributed/labeled wrappers to find an
/// inner block expression, if any.
fn as_block(mut value: &Expr) -> Option<&Block> {
    loop {
        match value {
            Expr::Block(block) => return Some(block),
            Expr::Group { expr, .. }
            | Expr::Attributed { expr, .. }
            | Expr::Labeled { expr, .. } => value = expr,
            _ => return None,
        }
    }
}

fn blocklike(value: &Expr) -> bool {
    match value {
        Expr::Macro { delimiter, .. } => *delimiter == Delimiter::Brace,
        Expr::Attributed { expr, .. } | Expr::Group { expr, .. } => blocklike(expr),
        Expr::Block(_)
        | Expr::If { .. }
        | Expr::Match { .. }
        | Expr::Loop { .. }
        | Expr::While { .. }
        | Expr::For { .. }
        | Expr::Unsafe { .. }
        | Expr::TryBlock { .. }
        | Expr::ConstBlock { .. }
        | Expr::Labeled { .. } => true,
        Expr::Lit(_)
        | Expr::Path(_)
        | Expr::Unary { .. }
        | Expr::Binary { .. }
        | Expr::Assign { .. }
        | Expr::Cast { .. }
        | Expr::Range { .. }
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
        | Expr::Closure { .. }
        | Expr::Return { .. }
        | Expr::Become { .. }
        | Expr::Break { .. }
        | Expr::Continue { .. }
        | Expr::Async { .. }
        | Expr::Yield { .. }
        | Expr::Opaque(_) => false,
    }
}

pub(crate) fn requires_semi_to_be_stmt(value: &Expr) -> bool {
    if let Expr::Group { expr, .. } = value {
        return requires_semi_to_be_stmt(expr);
    }
    if let Expr::Macro { delimiter, .. } = value {
        return *delimiter != Delimiter::Brace;
    }
    requires_comma_to_be_match_arm(value)
}

/// Whether an expression needs a trailing semicolon when wrapped in a block
/// as a closure body or match arm body. Only assignment, break, continue,
/// return, become, and yield expressions change value when a semicolon is
/// appended; all other expressions keep their value inside `{ expr }`.
pub(crate) fn add_semi(value: &Expr) -> bool {
    match value {
        Expr::Assign { .. }
        | Expr::Break { .. }
        | Expr::Continue { .. }
        | Expr::Return { .. }
        | Expr::Become { .. }
        | Expr::Yield { .. } => true,
        Expr::Attributed { expr, .. } | Expr::Group { expr, .. } => add_semi(expr),
        _ => false,
    }
}

pub(crate) fn requires_comma_to_be_match_arm(value: &Expr) -> bool {
    match value {
        Expr::Labeled { expr, .. } | Expr::Attributed { expr, .. } | Expr::Group { expr, .. } => {
            requires_comma_to_be_match_arm(expr)
        }
        Expr::If { .. }
        | Expr::Match { .. }
        | Expr::Block(_)
        | Expr::Unsafe { .. }
        | Expr::While { .. }
        | Expr::Loop { .. }
        | Expr::For { .. }
        | Expr::TryBlock { .. }
        | Expr::ConstBlock { .. } => false,
        Expr::Lit(_)
        | Expr::Path(_)
        | Expr::Macro { .. }
        | Expr::Unary { .. }
        | Expr::Binary { .. }
        | Expr::Assign { .. }
        | Expr::Cast { .. }
        | Expr::Range { .. }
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
        | Expr::Closure { .. }
        | Expr::Return { .. }
        | Expr::Become { .. }
        | Expr::Break { .. }
        | Expr::Continue { .. }
        | Expr::Async { .. }
        | Expr::Yield { .. }
        | Expr::Opaque(_) => true,
    }
}

pub(crate) fn expr_leading_label(value: &Expr) -> bool {
    match value {
        Expr::Assign { left, .. } | Expr::Binary { left, .. } => expr_leading_label(left),
        Expr::Call { func, .. } => expr_leading_label(func),
        Expr::Cast { expr, .. } => expr_leading_label(expr),
        Expr::Field { base, .. } | Expr::Index { base, .. } => expr_leading_label(base),
        Expr::MethodCall { recv, .. } => expr_leading_label(recv),
        Expr::Await { expr, .. } | Expr::Try { expr, .. } => expr_leading_label(expr),
        Expr::Range { start, .. } => start.as_deref().is_some_and(expr_leading_label),
        Expr::Attributed { expr, .. } | Expr::Group { expr, .. } => expr_leading_label(expr),
        Expr::Labeled { .. } => true,
        Expr::Loop { label, .. } | Expr::While { label, .. } | Expr::For { label, .. } => {
            label.is_some()
        }
        Expr::Lit(_)
        | Expr::Path(_)
        | Expr::Macro { .. }
        | Expr::Unary { .. }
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
        | Expr::Return { .. }
        | Expr::Become { .. }
        | Expr::Break { .. }
        | Expr::Continue { .. }
        | Expr::Async { .. }
        | Expr::TryBlock { .. }
        | Expr::Unsafe { .. }
        | Expr::Yield { .. }
        | Expr::ConstBlock { .. }
        | Expr::Opaque(_) => false,
    }
}

pub(crate) fn parseable_as_stmt(mut value: &Expr) -> bool {
    loop {
        match value {
            Expr::Array { .. }
            | Expr::Async { .. }
            | Expr::Block(_)
            | Expr::Break { .. }
            | Expr::Closure { .. }
            | Expr::ConstBlock { .. }
            | Expr::Continue { .. }
            | Expr::For { .. }
            | Expr::If { .. }
            | Expr::Infer { .. }
            | Expr::Lit(_)
            | Expr::Loop { .. }
            | Expr::Macro { .. }
            | Expr::Match { .. }
            | Expr::Opaque(_)
            | Expr::Paren { .. }
            | Expr::Path(_)
            | Expr::RawAddr { .. }
            | Expr::Borrow { .. }
            | Expr::Repeat { .. }
            | Expr::Return { .. }
            | Expr::Become { .. }
            | Expr::Struct { .. }
            | Expr::TryBlock { .. }
            | Expr::Tuple { .. }
            | Expr::Unary { .. }
            | Expr::Unsafe { .. }
            | Expr::While { .. }
            | Expr::Yield { .. } => return true,

            Expr::Assign { left, .. } => {
                if !requires_semi_to_be_stmt(left) {
                    return false;
                }
                value = left;
            }
            Expr::Await { expr: inner, .. } => value = inner,
            Expr::Binary { left, .. } => {
                if !requires_semi_to_be_stmt(left) {
                    return false;
                }
                value = left;
            }
            Expr::Call { func, .. } => {
                if !requires_semi_to_be_stmt(func) {
                    return false;
                }
                value = func;
            }
            Expr::Cast { expr: inner, .. } => {
                if !requires_semi_to_be_stmt(inner) {
                    return false;
                }
                value = inner;
            }
            Expr::Field { base, .. } => value = base,
            Expr::Index { base, .. } => {
                if !requires_semi_to_be_stmt(base) {
                    return false;
                }
                value = base;
            }
            Expr::MethodCall { recv, .. } => value = recv,
            Expr::Range { start, .. } => match start {
                None => return true,
                Some(start) => {
                    if !requires_semi_to_be_stmt(start) {
                        return false;
                    }
                    value = start;
                }
            },
            Expr::Try { expr: inner, .. } => value = inner,
            Expr::Attributed { expr: inner, .. } | Expr::Group { expr: inner, .. } => value = inner,
            Expr::Labeled { expr: inner, .. } => value = inner,
        }
    }
}

impl Pretty for Expr {
    fn pretty(&self, printer: &mut Printer) {
        expr(printer, self, FixupContext::NONE);
    }
}

impl Pretty for Block {
    fn pretty(&self, printer: &mut Printer) {
        printer.cbox(INDENT);
        small_block(printer, self);
        printer.end();
    }
}

impl Pretty for Stmt {
    fn pretty(&self, printer: &mut Printer) {
        stmt(printer, self, true);
    }
}
