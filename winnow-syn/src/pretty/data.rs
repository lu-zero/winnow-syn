use crate::derive::{Data, DeriveInput, Field, Fields, Variant};
use crate::generics::Generics;
use proc_macro2::{Ident, TokenStream};

use super::attr::leading_attrs;
use super::generics::{generic_params, where_clause_for_body, where_clause_semi};
use super::token::{ident, token_stream};
use super::ty::ty;
use super::{delimited, Pretty, Printer, INDENT};

pub(crate) fn visibility(printer: &mut Printer, vis: &TokenStream) {
    if !vis.is_empty() {
        token_stream(printer, vis);
        printer.nbsp();
    }
}

pub(crate) fn derive_body(printer: &mut Printer, value: &DeriveInput) {
    match &value.data {
        Data::Struct(fields) => {
            derive_struct_like(printer, "struct", &value.ident, &value.generics, fields);
        }
        Data::Enum(variants) => {
            printer.cbox(INDENT);
            printer.word("enum ");
            ident(printer, &value.ident);
            generic_params(printer, &value.generics);
            where_clause_for_body(printer, value.generics.where_clause.as_ref());
            printer.word("{");
            printer.hardbreak_if_nonempty();
            for value in variants {
                variant(printer, value);
                printer.word(",");
                printer.hardbreak();
            }
            printer.offset(-INDENT);
            printer.end();
            printer.word("}");
            printer.hardbreak();
        }
        Data::Union(fields) => {
            derive_struct_like(printer, "union", &value.ident, &value.generics, fields);
        }
    }
}

fn derive_struct_like(
    printer: &mut Printer,
    keyword: &'static str,
    ident_: &Ident,
    generics: &Generics,
    fields: &Fields,
) {
    printer.cbox(INDENT);
    printer.word(keyword);
    printer.word(" ");
    ident(printer, ident_);
    generic_params(printer, generics);
    match fields {
        Fields::Named(fields) => {
            where_clause_for_body(printer, generics.where_clause.as_ref());
            printer.word("{");
            printer.hardbreak_if_nonempty();
            for field in fields {
                self::field(printer, field);
                printer.word(",");
                printer.hardbreak();
            }
            printer.offset(-INDENT);
            printer.end();
            printer.word("}");
        }
        Fields::Unnamed(fields) => {
            fields_unnamed(printer, fields);
            where_clause_semi(printer, generics.where_clause.as_ref());
            printer.end();
        }
        Fields::Unit => {
            where_clause_semi(printer, generics.where_clause.as_ref());
            printer.end();
        }
    }
    printer.hardbreak();
}

pub(crate) fn field(printer: &mut Printer, value: &Field) {
    leading_attrs(printer, &value.attrs);
    visibility(printer, &value.vis);
    if let Some(ident_) = &value.ident {
        ident(printer, ident_);
        printer.word(": ");
    }
    ty(printer, &value.ty);
}

pub(crate) fn fields_unnamed(printer: &mut Printer, fields: &[Field]) {
    printer.word("(");
    printer.zerobreak();
    for item in delimited(fields.iter()) {
        field(printer, item.value);
        printer.trailing_comma(item.is_last);
    }
    printer.offset(-INDENT);
    printer.word(")");
}

pub(crate) fn variant(printer: &mut Printer, value: &Variant) {
    leading_attrs(printer, &value.attrs);
    ident(printer, &value.ident);
    match &value.fields {
        Fields::Named(fields) => {
            printer.nbsp();
            printer.word("{");
            printer.cbox(INDENT);
            printer.space();
            for item in delimited(fields.iter()) {
                field(printer, item.value);
                printer.trailing_comma_or_space(item.is_last);
            }
            printer.offset(-INDENT);
            printer.end();
            printer.word("}");
        }
        Fields::Unnamed(fields) => {
            printer.cbox(INDENT);
            fields_unnamed(printer, fields);
            printer.end();
        }
        Fields::Unit => {}
    }
    if let Some(discriminant) = &value.discriminant {
        printer.word(" = ");
        token_stream(printer, discriminant);
    }
}

impl Pretty for DeriveInput {
    fn pretty(&self, printer: &mut Printer) {
        leading_attrs(printer, &self.attrs);
        visibility(printer, &self.vis);
        derive_body(printer, self);
    }
}

impl Pretty for Field {
    fn pretty(&self, printer: &mut Printer) {
        field(printer, self);
    }
}

impl Pretty for Variant {
    fn pretty(&self, printer: &mut Printer) {
        variant(printer, self);
    }
}

impl Pretty for Fields {
    fn pretty(&self, printer: &mut Printer) {
        match self {
            Fields::Named(fields) => {
                printer.word("{");
                printer.cbox(INDENT);
                printer.space();
                for item in delimited(fields.iter()) {
                    field(printer, item.value);
                    printer.trailing_comma_or_space(item.is_last);
                }
                printer.offset(-INDENT);
                printer.end();
                printer.word("}");
            }
            Fields::Unnamed(fields) => fields_unnamed(printer, fields),
            Fields::Unit => {}
        }
    }
}
