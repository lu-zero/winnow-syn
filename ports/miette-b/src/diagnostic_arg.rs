use crate::code::{self, Code};
use crate::forward::{self, Forward};
use crate::help::{self, Help};
use crate::severity::{self, Severity};
use crate::tokens::{fail, ident, Parsed};
use crate::url::{self, Url};
use winnow::prelude::*;
use winnow_syn::Tokens;

pub enum DiagnosticArg {
    Transparent,
    Code(Code),
    Severity(Severity),
    Help(Help),
    Url(Url),
    Forward(Forward),
}

/// One option of `#[diagnostic(...)]`.
pub fn parse(input: &mut Tokens<'_>) -> Parsed<DiagnosticArg> {
    let ident = ident(input)?;
    match ident.to_string().as_str() {
        "transparent" => Ok(DiagnosticArg::Transparent),
        "forward" => forward::parse.map(DiagnosticArg::Forward).parse_next(input),
        "code" => code::parse.map(DiagnosticArg::Code).parse_next(input),
        "severity" => severity::parse
            .map(DiagnosticArg::Severity)
            .parse_next(input),
        "help" => help::parse.map(DiagnosticArg::Help).parse_next(input),
        "url" => url::parse.map(DiagnosticArg::Url).parse_next(input),
        _ => fail(ident.span(), "Unrecognized diagnostic option"),
    }
}
