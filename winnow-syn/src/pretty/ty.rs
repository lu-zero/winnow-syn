use crate::ty::{BareFnArg, ForLifetime, Type};
use proc_macro2::Delimiter;

use super::attr::outer_attrs;
use super::path::{generic_arg, path, PathKind};
use super::token::{ident, lifetime, token_literal, token_stream};
use super::{delimited, Pretty, Printer, INDENT};

pub(crate) fn ty(printer: &mut Printer, value: &Type) {
    match value {
        Type::Path(value) => path(printer, value, PathKind::Type),
        Type::Ref {
            lifetime: lifetime_,
            mutable,
            inner,
        } => {
            printer.word("&");
            if let Some(lifetime_) = lifetime_ {
                lifetime(printer, lifetime_);
                printer.nbsp();
            }
            if *mutable {
                printer.word("mut ");
            }
            ty(printer, inner);
        }
        Type::Ptr { mutable, inner } => {
            printer.word("*");
            printer.word(if *mutable { "mut " } else { "const " });
            ty(printer, inner);
        }
        Type::SelfType(_) => printer.word("Self"),
        Type::Tuple {
            elems: elements, ..
        } => {
            printer.word("(");
            printer.cbox(INDENT);
            printer.zerobreak();
            for item in delimited(elements.iter()) {
                ty(printer, item.value);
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
        Type::Array { elem, len } => {
            printer.word("[");
            ty(printer, elem);
            printer.word("; ");
            token_stream(printer, len);
            printer.word("]");
        }
        Type::Slice(inner) => {
            printer.word("[");
            ty(printer, inner);
            printer.word("]");
        }
        Type::Macro {
            path: path_,
            delimiter,
            args,
            ..
        } => {
            path(printer, path_, PathKind::Type);
            printer.word("!");
            delimiter_open(printer, *delimiter);
            token_stream(printer, args);
            delimiter_close(printer, *delimiter);
        }
        Type::BareFn {
            unsafety,
            abi,
            inputs,
            variadic,
            output,
        } => {
            if *unsafety {
                printer.word("unsafe ");
            }
            if let Some(abi) = abi {
                printer.word("extern");
                if let Some(name) = &abi.name {
                    printer.word(" ");
                    token_literal(printer, name);
                }
                printer.nbsp();
            }
            printer.word("fn(");
            printer.cbox(INDENT);
            printer.zerobreak();
            for item in delimited(inputs.iter()) {
                bare_fn_arg(printer, item.value);
                printer.trailing_comma(item.is_last && !variadic);
            }
            if *variadic {
                printer.word("...");
                printer.zerobreak();
            }
            printer.offset(-INDENT);
            printer.end();
            printer.word(")");
            if let Some(output) = output {
                printer.word(" -> ");
                ty(printer, output);
            }
        }
        Type::TraitFn {
            path: path_,
            inputs,
            output,
        } => {
            path(printer, path_, PathKind::Type);
            printer.word("(");
            printer.cbox(INDENT);
            printer.zerobreak();
            for item in delimited(inputs.iter()) {
                ty(printer, item.value);
                printer.trailing_comma(item.is_last);
            }
            printer.offset(-INDENT);
            printer.end();
            printer.word(")");
            if let Some(output) = output {
                printer.word(" -> ");
                ty(printer, output);
            }
        }
        Type::Forall { lifetimes, inner } => {
            printer.word("for<");
            for item in delimited(lifetimes.iter()) {
                for_lifetime(printer, item.value);
                printer.trailing_comma(item.is_last);
            }
            printer.word("> ");
            ty(printer, inner);
        }
        Type::Lifetime(ident_) => lifetime(printer, ident_),
        Type::Maybe(inner) => {
            printer.word("?");
            ty(printer, inner);
        }
        Type::TraitObject { dyn_, bounds } => {
            if *dyn_ {
                printer.word("dyn ");
            }
            bounds_list(printer, bounds);
        }
        Type::ImplTrait(bounds) => {
            printer.word("impl ");
            bounds_list(printer, bounds);
        }
        Type::PreciseCapture(args) => {
            printer.word("use<");
            for item in delimited(args.iter()) {
                generic_arg(printer, item.value);
                if !item.is_last {
                    printer.word(", ");
                }
            }
            printer.word(">");
        }
        Type::Paren(inner) => {
            printer.word("(");
            ty(printer, inner);
            printer.word(")");
        }
        Type::Never(_) => printer.word("!"),
        Type::Infer(_) => printer.word("_"),
        Type::Group { elem, .. } => ty(printer, elem),
        Type::Opaque(tokens) => token_stream(printer, tokens),
    }
}

fn delimiter_open(printer: &mut Printer, delimiter: Delimiter) {
    match delimiter {
        Delimiter::Parenthesis => printer.word("("),
        Delimiter::Brace => printer.word("{"),
        Delimiter::Bracket => printer.word("["),
        Delimiter::None => {}
    }
}

fn delimiter_close(printer: &mut Printer, delimiter: Delimiter) {
    match delimiter {
        Delimiter::Parenthesis => printer.word(")"),
        Delimiter::Brace => printer.word("}"),
        Delimiter::Bracket => printer.word("]"),
        Delimiter::None => {}
    }
}

pub(crate) fn bounds_list(printer: &mut Printer, bounds: &[Type]) {
    for (index, bound) in bounds.iter().enumerate() {
        if index > 0 {
            printer.word(" + ");
        }
        ty(printer, bound);
    }
}

fn bare_fn_arg(printer: &mut Printer, arg: &BareFnArg) {
    if let Some(name) = &arg.name {
        ident(printer, name);
        printer.word(": ");
    }
    ty(printer, &arg.ty);
}

pub(crate) fn for_lifetime(printer: &mut Printer, value: &ForLifetime) {
    outer_attrs(printer, &value.attrs);
    lifetime(printer, &value.ident);
    for (index, bound) in value.bounds.iter().enumerate() {
        if index == 0 {
            printer.word(": ");
        } else {
            printer.word(" + ");
        }
        lifetime(printer, bound);
    }
}

#[cfg(feature = "expr")]
pub(crate) fn trailing_unparameterized_path(value: &Type) -> bool {
    match value {
        Type::Path(path) => path
            .segments
            .last()
            .is_some_and(|segment| segment.args.args.is_empty() && !segment.args.bracketed),
        Type::BareFn { output, .. } => output.as_deref().is_some_and(trailing_unparameterized_path),
        Type::TraitObject { bounds, .. } | Type::ImplTrait(bounds) => {
            bounds.last().is_some_and(trailing_unparameterized_path)
        }
        Type::Ptr { inner, .. } | Type::Ref { inner, .. } => trailing_unparameterized_path(inner),
        Type::Group { elem, .. } => trailing_unparameterized_path(elem),
        Type::SelfType(_)
        | Type::Tuple { .. }
        | Type::Array { .. }
        | Type::Slice(_)
        | Type::Macro { .. }
        | Type::TraitFn { .. }
        | Type::Forall { .. }
        | Type::Lifetime(_)
        | Type::Maybe(_)
        | Type::PreciseCapture(_)
        | Type::Paren(_)
        | Type::Never(_)
        | Type::Infer(_)
        | Type::Opaque(_) => false,
    }
}

impl Pretty for Type {
    fn pretty(&self, printer: &mut Printer) {
        ty(printer, self);
    }
}

impl Pretty for BareFnArg {
    fn pretty(&self, printer: &mut Printer) {
        bare_fn_arg(printer, self);
    }
}

impl Pretty for ForLifetime {
    fn pretty(&self, printer: &mut Printer) {
        for_lifetime(printer, self);
    }
}
