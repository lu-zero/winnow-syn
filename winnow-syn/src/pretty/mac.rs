use crate::path::Path;
use proc_macro2::{Delimiter, Ident, TokenStream};

use super::path::{path, PathKind};
use super::token::{ident, token_stream_spaced};
use super::Printer;

/// Whether a macro invocation with this delimiter requires a semicolon.
pub fn requires_semi(delimiter: Delimiter) -> bool {
    matches!(delimiter, Delimiter::Parenthesis | Delimiter::Bracket)
}

pub(crate) fn mac(
    printer: &mut Printer,
    path_: &Path,
    name: Option<&Ident>,
    delimiter: Delimiter,
    args: &TokenStream,
) {
    path(printer, path_, PathKind::Expr);
    printer.word("!");
    if let Some(name) = name {
        printer.nbsp();
        ident(printer, name);
    }
    if delimiter == Delimiter::Brace {
        printer.word(" ");
    }
    delimiter_open(printer, delimiter);
    if !args.is_empty() {
        printer.cbox(super::INDENT);
        if delimiter == Delimiter::Brace {
            printer.hardbreak();
        } else {
            printer.zerobreak();
        }
        printer.ibox(0);
        token_stream_spaced(printer, args, false);
        printer.end();
        if delimiter == Delimiter::Brace {
            printer.hardbreak();
        } else {
            printer.zerobreak();
        }
        printer.offset(-super::INDENT);
        printer.end();
    }
    delimiter_close(printer, delimiter);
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
