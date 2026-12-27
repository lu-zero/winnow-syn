use crate::generics::{Bound, GenericParam, Generics, WhereClause, WherePredicate};

use super::attr::outer_attrs;
use super::token::{ident, lifetime, token_stream};
use super::ty::{for_lifetime, ty};
use super::{delimited, Pretty, Printer, INDENT};

pub(crate) fn generic_params(printer: &mut Printer, generics: &Generics) {
    if generics.params.is_empty() {
        return;
    }

    printer.word("<");
    printer.cbox(0);
    printer.zerobreak();

    let lifetime_count = generics
        .params
        .iter()
        .filter(|param| matches!(param, GenericParam::Lifetime { .. }))
        .count();
    let has_non_lifetimes = lifetime_count < generics.params.len();
    for (index, param) in generics
        .params
        .iter()
        .filter(|param| matches!(param, GenericParam::Lifetime { .. }))
        .enumerate()
    {
        generic_param(printer, param);
        let is_last_lifetime = index + 1 == lifetime_count;
        printer.trailing_comma(is_last_lifetime && !has_non_lifetimes);
    }
    for item in delimited(
        generics
            .params
            .iter()
            .filter(|param| !matches!(param, GenericParam::Lifetime { .. })),
    ) {
        generic_param(printer, item.value);
        printer.trailing_comma(item.is_last);
    }

    printer.offset(-INDENT);
    printer.end();
    printer.word(">");
}

pub(crate) fn generic_param(printer: &mut Printer, param: &GenericParam) {
    match param {
        GenericParam::Lifetime {
            attrs,
            ident: ident_,
            bounds,
        } => {
            outer_attrs(printer, attrs);
            lifetime(printer, ident_);
            for (index, bound) in bounds.iter().enumerate() {
                if index == 0 {
                    printer.word(": ");
                } else {
                    printer.word(" + ");
                }
                self::bound(printer, bound);
            }
        }
        GenericParam::Type {
            attrs,
            ident: ident_,
            bounds,
            default,
        } => {
            outer_attrs(printer, attrs);
            ident(printer, ident_);
            printer.ibox(INDENT);
            for (index, bound) in bounds.iter().enumerate() {
                if index == 0 {
                    printer.word(": ");
                } else {
                    printer.space();
                    printer.word("+ ");
                }
                self::bound(printer, bound);
            }
            if let Some(default) = default {
                printer.space();
                printer.word("= ");
                token_stream(printer, default);
            }
            printer.end();
        }
        GenericParam::Const {
            attrs,
            ident: ident_,
            ty: ty_,
            default,
        } => {
            outer_attrs(printer, attrs);
            printer.word("const ");
            ident(printer, ident_);
            printer.word(": ");
            ty(printer, ty_);
            if let Some(default) = default {
                printer.word(" = ");
                token_stream(printer, default);
            }
        }
    }
}

pub(crate) fn bound(printer: &mut Printer, value: &Bound) {
    match value {
        Bound::Lifetime(ident_) => lifetime(printer, ident_),
        Bound::Trait(ty_) => ty(printer, ty_),
        Bound::Maybe { bound, .. } => {
            printer.word("?");
            self::bound(printer, bound);
        }
        Bound::For {
            lifetimes, bounds, ..
        } => {
            printer.word("for<");
            for item in delimited(lifetimes.iter()) {
                for_lifetime(printer, item.value);
                printer.trailing_comma(item.is_last);
            }
            printer.word("> ");
            for (index, bound) in bounds.iter().enumerate() {
                if index > 0 {
                    printer.word(" + ");
                }
                self::bound(printer, bound);
            }
        }
    }
}

#[cfg(feature = "derive")]
pub(crate) fn where_clause_for_body(printer: &mut Printer, clause: Option<&WhereClause>) {
    where_clause_impl(printer, clause, true, false);
}

#[cfg(feature = "derive")]
pub(crate) fn where_clause_semi(printer: &mut Printer, clause: Option<&WhereClause>) {
    where_clause_impl(printer, clause, true, true);
}

pub(crate) fn where_clause_oneline(printer: &mut Printer, clause: Option<&WhereClause>) {
    where_clause_impl(printer, clause, false, false);
}

#[cfg(feature = "item")]
pub(crate) fn where_clause_oneline_semi(printer: &mut Printer, clause: Option<&WhereClause>) {
    where_clause_impl(printer, clause, false, true);
}

fn where_clause_impl(
    printer: &mut Printer,
    clause: Option<&WhereClause>,
    hardbreaks: bool,
    semi: bool,
) {
    let predicates = clause.map_or(&[][..], |clause| clause.predicates.as_slice());
    if predicates.is_empty() {
        if semi {
            printer.word(";");
        } else {
            printer.nbsp();
        }
        return;
    }

    if hardbreaks {
        printer.hardbreak();
        printer.offset(-INDENT);
        printer.word("where");
        printer.hardbreak();
        for item in delimited(predicates.iter()) {
            where_predicate(printer, item.value);
            if item.is_last && semi {
                printer.word(";");
            } else {
                printer.word(",");
                printer.hardbreak();
            }
        }
        if !semi {
            printer.offset(-INDENT);
        }
    } else {
        printer.space();
        printer.offset(-INDENT);
        printer.word("where");
        printer.space();
        for item in delimited(predicates.iter()) {
            where_predicate(printer, item.value);
            if item.is_last && semi {
                printer.word(";");
            } else {
                printer.trailing_comma_or_space(item.is_last);
            }
        }
        if !semi {
            printer.offset(-INDENT);
        }
    }
}

pub(crate) fn where_predicate(printer: &mut Printer, predicate: &WherePredicate) {
    ty(printer, &predicate.bounded);
    printer.word(":");
    printer.ibox(if predicate.bounds.len() == 1 {
        0
    } else {
        INDENT
    });
    for (index, bound) in predicate.bounds.iter().enumerate() {
        if index == 0 {
            printer.nbsp();
        } else {
            printer.space();
            printer.word("+ ");
        }
        self::bound(printer, bound);
    }
    printer.end();
}

impl Pretty for Generics {
    fn pretty(&self, printer: &mut Printer) {
        generic_params(printer, self);
        if let Some(wc) = &self.where_clause {
            if !wc.predicates.is_empty() {
                where_clause_oneline(printer, Some(wc));
            }
        }
    }
}

impl Pretty for GenericParam {
    fn pretty(&self, printer: &mut Printer) {
        generic_param(printer, self);
    }
}

impl Pretty for WhereClause {
    fn pretty(&self, printer: &mut Printer) {
        if self.predicates.is_empty() {
            return;
        }
        where_clause_oneline(printer, Some(self));
    }
}

impl Pretty for WherePredicate {
    fn pretty(&self, printer: &mut Printer) {
        where_predicate(printer, self);
    }
}
