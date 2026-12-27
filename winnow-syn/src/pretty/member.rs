use crate::member::{Index, Member};

use super::token::ident;
use super::{Pretty, Printer};

pub(crate) fn member(printer: &mut Printer, value: &Member) {
    match value {
        Member::Named(ident_) => ident(printer, ident_),
        Member::Unnamed(index) => printer.word(index.index.to_string()),
    }
}

impl Pretty for Member {
    fn pretty(&self, printer: &mut Printer) {
        member(printer, self);
    }
}

impl Pretty for Index {
    fn pretty(&self, printer: &mut Printer) {
        printer.word(self.index.to_string());
    }
}
