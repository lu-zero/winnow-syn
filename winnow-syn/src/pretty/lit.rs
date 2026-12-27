use crate::expr::Lit;
use proc_macro2::Literal;

use super::token::token_stream;
use super::{Pretty, Printer};

pub(crate) fn lit(printer: &mut Printer, value: &Lit) {
    match value {
        Lit::Str(value) => printer.word(Literal::string(value.as_ref()).to_string()),
        Lit::Int(value) | Lit::Float(value) | Lit::Char(value) => printer.word(value.to_string()),
        Lit::ByteStr { bytes, .. } => {
            printer.word(Literal::byte_string(bytes).to_string());
        }
        Lit::Byte { value, .. } => {
            printer.word(Literal::byte_character(*value).to_string());
        }
        Lit::CStr { bytes, .. } => match std::ffi::CString::new(bytes.clone()) {
            Ok(value) => printer.word(Literal::c_string(&value).to_string()),
            Err(_) => interior_nul(printer, bytes),
        },
        Lit::Bool(value) => printer.word(if *value { "true" } else { "false" }),
        Lit::Other(tokens) => token_stream(printer, tokens),
    }
}

fn interior_nul(printer: &mut Printer, bytes: &[u8]) {
    let message = format!("C string literal contains an interior NUL: {bytes:?}");
    printer.word("compile_error!");
    printer.word(" {");
    printer.space();
    printer.word(Literal::string(&message).to_string());
    printer.space();
    printer.word("}");
}

impl Pretty for Lit {
    fn pretty(&self, printer: &mut Printer) {
        lit(printer, self);
    }
}
