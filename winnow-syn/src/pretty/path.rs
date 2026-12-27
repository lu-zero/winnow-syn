use crate::path::{GenericArg, GenericArgs, Path, PathSegment};
use crate::ConstArg;

use super::token::{ident, lifetime, token_group, token_literal, token_stream};
use super::ty::ty;
use super::{delimited, Pretty, Printer, INDENT};

/// The syntactic context in which a path is printed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PathKind {
    /// Omit all generic arguments.
    Simple,
    /// Print angle-bracketed generic arguments without a turbofish.
    Type,
    /// Print generic arguments with a turbofish when one was present.
    Expr,
}

pub(crate) fn path(printer: &mut Printer, value: &Path, kind: PathKind) {
    if let Some(qself) = &value.qself {
        printer.word("<");
        ty(printer, &qself.ty);
        if let Some(trait_) = &qself.trait_ {
            printer.word(" as ");
            path(printer, trait_, PathKind::Type);
        }
        printer.word(">");
        for segment in &value.segments {
            printer.word("::");
            path_segment(printer, segment, kind);
        }
        return;
    }

    if value.leading_colon {
        printer.word("::");
    }
    for (index, segment) in value.segments.iter().enumerate() {
        if index > 0 {
            printer.word("::");
        }
        path_segment(printer, segment, kind);
    }
}

fn path_segment(printer: &mut Printer, segment: &PathSegment, kind: PathKind) {
    ident(printer, &segment.ident);
    if kind != PathKind::Simple {
        generic_args(printer, &segment.args, kind);
    }
}

pub(crate) fn generic_args(printer: &mut Printer, args: &GenericArgs, kind: PathKind) {
    if args.args.is_empty() && !args.bracketed {
        return;
    }
    if kind == PathKind::Expr && args.turbofish {
        printer.word("::");
    }
    if !args.bracketed {
        return;
    }

    printer.word("<");
    printer.cbox(INDENT);
    printer.zerobreak();

    let lifetime_count = args
        .args
        .iter()
        .filter(|arg| matches!(arg, GenericArg::Lifetime(_)))
        .count();
    let has_non_lifetimes = lifetime_count < args.args.len();
    for (index, arg) in args
        .args
        .iter()
        .filter(|arg| matches!(arg, GenericArg::Lifetime(_)))
        .enumerate()
    {
        generic_arg(printer, arg);
        let is_last_lifetime = index + 1 == lifetime_count;
        printer.trailing_comma(is_last_lifetime && !has_non_lifetimes);
    }
    for item in delimited(
        args.args
            .iter()
            .filter(|arg| !matches!(arg, GenericArg::Lifetime(_))),
    ) {
        generic_arg(printer, item.value);
        printer.trailing_comma(item.is_last);
    }

    printer.offset(-INDENT);
    printer.end();
    printer.word(">");
}

pub(crate) fn generic_arg(printer: &mut Printer, arg: &GenericArg) {
    match arg {
        GenericArg::Lifetime(ident) => lifetime(printer, ident),
        GenericArg::Type(ty_) => ty(printer, ty_),
        GenericArg::Const(value) => const_arg(printer, value),
        GenericArg::Binding(binding) => {
            ident(printer, &binding.ident);
            generic_args(printer, &binding.args, PathKind::Type);
            printer.word(" = ");
            ty(printer, &binding.value);
        }
        GenericArg::Bound(bound) => {
            ident(printer, &bound.ident);
            generic_args(printer, &bound.args, PathKind::Type);
            printer.ibox(INDENT);
            for (index, bound) in bound.bounds.iter().enumerate() {
                if index == 0 {
                    printer.word(": ");
                } else {
                    printer.space();
                    printer.word("+ ");
                }
                ty(printer, bound);
            }
            printer.end();
        }
        GenericArg::Infer(_) => printer.word("_"),
    }
}

pub(crate) fn const_arg(printer: &mut Printer, arg: &ConstArg) {
    match arg {
        ConstArg::Lit(literal) => token_literal(printer, literal),
        ConstArg::Block { tokens, .. } => {
            token_group(printer, proc_macro2::Delimiter::Brace, tokens, false);
        }
        ConstArg::Expr { tokens, .. } => token_stream(printer, tokens),
    }
}

impl Pretty for Path {
    fn pretty(&self, printer: &mut Printer) {
        path(printer, self, PathKind::Type);
    }
}

impl Pretty for PathSegment {
    fn pretty(&self, printer: &mut Printer) {
        path_segment(printer, self, PathKind::Type);
    }
}

impl Pretty for GenericArgs {
    fn pretty(&self, printer: &mut Printer) {
        generic_args(printer, self, PathKind::Type);
    }
}

impl Pretty for GenericArg {
    fn pretty(&self, printer: &mut Printer) {
        generic_arg(printer, self);
    }
}
