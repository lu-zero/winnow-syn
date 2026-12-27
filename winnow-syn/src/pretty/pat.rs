use crate::pat::{
    Binding, FieldPat, FieldPatKind, MacroPat, Pat, PatKind, PatLit, RangePat, RefPat, StructPat,
    TupleStructPat,
};
use proc_macro2::Delimiter;

use super::attr::outer_attrs;
use super::member::member;
use super::path::{path, PathKind};
use super::token::{ident, token_literal, token_stream};
use super::ty::ty;
use super::{delimited, Pretty, Printer, INDENT};

pub(crate) fn pat(printer: &mut Printer, value: &Pat) {
    match &value.kind {
        PatKind::Wildcard => printer.word("_"),
        PatKind::Rest => printer.word(".."),
        PatKind::Lit(value) => pat_lit(printer, value),
        PatKind::Ident(value) => binding(printer, value),
        PatKind::Path(value) => path(printer, value, PathKind::Expr),
        PatKind::Struct(value) => struct_pat(printer, value),
        PatKind::TupleStruct(value) => tuple_struct_pat(printer, value),
        PatKind::Tuple(fields) => {
            printer.word("(");
            printer.cbox(INDENT);
            printer.zerobreak();
            for item in delimited(fields.iter()) {
                pat(printer, item.value);
                if fields.len() == 1 {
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
        PatKind::Grouped(inner) => {
            printer.word("(");
            pat(printer, inner);
            printer.word(")");
        }
        PatKind::Type(value) => {
            pat(printer, &value.pat);
            printer.word(": ");
            ty(printer, &value.ty);
        }
        PatKind::Slice(fields) => {
            printer.word("[");
            for item in delimited(fields.iter()) {
                pat(printer, item.value);
                printer.trailing_comma(item.is_last);
            }
            printer.word("]");
        }
        PatKind::Ref(value) => ref_pat(printer, value),
        PatKind::Or { leading, cases } => {
            if cases
                .iter()
                .any(|case| !matches!(case.kind, PatKind::Lit(_) | PatKind::Wildcard))
            {
                printer.cbox(0);
            } else {
                printer.ibox(0);
            }
            if leading.is_some() {
                printer.word("| ");
            }
            for (index, case) in cases.iter().enumerate() {
                if index > 0 {
                    printer.space();
                    printer.word("| ");
                }
                pat(printer, case);
            }
            printer.end();
        }
        PatKind::Range(value) => range_pat(printer, value),
        PatKind::Macro(value) => macro_pat(printer, value),
        PatKind::Opaque(tokens) => token_stream(printer, tokens),
    }
}

fn pat_lit(printer: &mut Printer, value: &PatLit) {
    match value {
        PatLit::Token(literal) => token_literal(printer, literal),
        PatLit::Bool(value) => printer.word(if *value { "true" } else { "false" }),
        PatLit::Negative(inner, _) => {
            printer.word("-");
            pat_lit(printer, inner);
        }
    }
}

pub(crate) fn binding(printer: &mut Printer, value: &Binding) {
    if value.by_ref {
        printer.word("ref ");
    }
    if value.mutable {
        printer.word("mut ");
    }
    ident(printer, &value.ident);
    if let Some(subpat) = &value.subpat {
        printer.word(" @ ");
        pat(printer, subpat);
    }
}

fn struct_pat(printer: &mut Printer, value: &StructPat) {
    printer.cbox(INDENT);
    path(printer, &value.path, PathKind::Expr);
    printer.word(" {");
    printer.space_if_nonempty();
    for item in delimited(value.fields.iter()) {
        field_pat(printer, item.value);
        printer.trailing_comma_or_space(item.is_last && value.rest.is_none());
    }
    if value.rest.is_some() {
        printer.word("..");
        printer.space();
    }
    printer.offset(-INDENT);
    printer.end();
    printer.word("}");
}

fn tuple_struct_pat(printer: &mut Printer, value: &TupleStructPat) {
    path(printer, &value.path, PathKind::Expr);
    printer.word("(");
    printer.cbox(INDENT);
    printer.zerobreak();
    for item in delimited(value.fields.iter()) {
        pat(printer, item.value);
        printer.trailing_comma(item.is_last);
    }
    printer.offset(-INDENT);
    printer.end();
    printer.word(")");
}

fn ref_pat(printer: &mut Printer, value: &RefPat) {
    for _ in 0..value.amp_count {
        printer.word("&");
    }
    if value.mutable {
        printer.word("mut ");
    }
    pat(printer, &value.pat);
}

fn range_pat(printer: &mut Printer, value: &RangePat) {
    if let Some(start) = &value.start {
        pat(printer, start);
    }
    printer.word(value.op.as_str());
    if let Some(end) = &value.end {
        pat(printer, end);
    }
}

fn macro_pat(printer: &mut Printer, value: &MacroPat) {
    path(printer, &value.path, PathKind::Expr);
    printer.word("!");
    match value.delimiter {
        Delimiter::Parenthesis => printer.word("("),
        Delimiter::Brace => printer.word("{"),
        Delimiter::Bracket => printer.word("["),
        Delimiter::None => {}
    }
    token_stream(printer, &value.args);
    match value.delimiter {
        Delimiter::Parenthesis => printer.word(")"),
        Delimiter::Brace => printer.word("}"),
        Delimiter::Bracket => printer.word("]"),
        Delimiter::None => {}
    }
}

pub(crate) fn field_pat(printer: &mut Printer, value: &FieldPat) {
    outer_attrs(printer, &value.attrs);
    match &value.kind {
        FieldPatKind::Field {
            member: member_,
            pat: pat_,
            ..
        } => {
            member(printer, member_);
            printer.word(": ");
            pat(printer, pat_);
        }
        FieldPatKind::Shorthand(value) => binding(printer, value),
    }
}

impl Pretty for Pat {
    fn pretty(&self, printer: &mut Printer) {
        pat(printer, self);
    }
}

impl Pretty for FieldPat {
    fn pretty(&self, printer: &mut Printer) {
        field_pat(printer, self);
    }
}
