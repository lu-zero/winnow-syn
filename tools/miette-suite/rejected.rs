// Each derive is wrong in one way.  Both derives must reject it with the same messages.
#![allow(dead_code, unused)]

use miette::{Diagnostic, SourceSpan};
use thiserror::Error;

#[derive(Debug, Error, Diagnostic)]
#[error("e")]
#[diagnostic]
pub struct Flag;

#[derive(Debug, Error, Diagnostic)]
#[error("e")]
#[diagnostic = "x"]
pub struct Value;

#[derive(Debug, Error, Diagnostic)]
#[error("e")]
#[diagnostic(nope)]
pub struct Unknown;

#[derive(Debug, Error, Diagnostic)]
#[error("e")]
#[diagnostic(code(x) help("y"))]
pub struct NoComma;

#[derive(Debug, Error, Diagnostic)]
#[error("e")]
#[diagnostic(code)]
pub struct CodeAlone;

#[derive(Debug, Error, Diagnostic)]
#[error("e")]
#[diagnostic(code("a" "b"))]
pub struct CodeLeftover;

#[derive(Debug, Error, Diagnostic)]
#[error("e")]
#[diagnostic(code = x)]
pub struct CodeEqIdent;

#[derive(Debug, Error, Diagnostic)]
#[error("e")]
#[diagnostic(severity(fatal))]
pub struct BadSeverity;

#[derive(Debug, Error, Diagnostic)]
#[error("e")]
#[diagnostic(severity(type))]
pub struct KeywordSeverity;

#[derive(Debug, Error, Diagnostic)]
#[error("e")]
#[diagnostic(help(x))]
pub struct HelpNotString;

#[derive(Debug, Error, Diagnostic)]
#[error("e")]
#[diagnostic(url(nope))]
pub struct BadUrl;

#[derive(Debug, Error, Diagnostic)]
#[error("e")]
#[diagnostic(forward(1u8.x))]
pub struct ForwardLeftover(u8);

#[derive(Debug, Error, Diagnostic)]
#[error("e")]
#[diagnostic(forward)]
pub struct ForwardAlone(u8);

#[derive(Debug, Error, Diagnostic)]
#[error("e")]
#[diagnostic(code(a), code(b), help("x"), help("y"))]
pub struct Twice;

#[derive(Debug, Error, Diagnostic)]
#[error("e")]
#[diagnostic(transparent, code(a))]
#[diagnostic(code(b))]
pub struct TransparentTwice(u8);

#[derive(Debug, Error, Diagnostic)]
#[error("e")]
#[diagnostic(transparent)]
pub struct TransparentTwoFields(u8, u8);

#[derive(Debug, Error, Diagnostic)]
#[error("e")]
#[diagnostic(transparent)]
pub struct TransparentUnit;

#[derive(Debug, Error, Diagnostic)]
#[error("e")]
pub struct LabelBad {
    #[label(nope, "x")]
    at: SourceSpan,
}

#[derive(Debug, Error, Diagnostic)]
#[error("e")]
pub struct LabelNumber {
    #[label(5)]
    at: SourceSpan,
}

#[derive(Debug, Error, Diagnostic)]
#[error("e")]
pub struct LabelEqNumber {
    #[label = 5]
    at: SourceSpan,
}

#[derive(Debug, Error, Diagnostic)]
#[error("e")]
pub struct TwoPrimary {
    #[label(primary, "a")]
    a: SourceSpan,
    #[label(primary, "b")]
    b: SourceSpan,
}

#[derive(Debug, Error, Diagnostic)]
#[error("e")]
#[diagnostic(help("{}", .0u8))]
pub struct SuffixedIndex(u8);

#[derive(Debug, Error, Diagnostic)]
#[error("e")]
#[diagnostic(help("{"), url("{99999999999}"))]
pub struct Unfinished;

#[derive(Debug, Error, Diagnostic)]
#[error("e")]
#[diagnostic(help = "twice")]
pub struct HelpTwice(#[help] Option<String>);

#[derive(Diagnostic)]
pub union U {
    a: u8,
}
