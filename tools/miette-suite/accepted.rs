// Forms miette's own tests do not use.  Both derives must expand them the same way.
#![allow(dead_code, unused)]

use miette::{Diagnostic, SourceSpan};
use thiserror::Error;

#[derive(Debug, Error, Diagnostic)]
#[error("e")]
#[diagnostic(code = "eq::code", severity = "warn", help = "plain", url = "https://x/{0}")]
pub struct EqForms(u8);

#[derive(Debug, Error, Diagnostic)]
#[error("e")]
#[diagnostic(code(a::b::<T>::c), severity(Advice), url(docsrs))]
pub struct PathCode;

#[derive(Debug, Error, Diagnostic)]
#[error("e")]
#[diagnostic[code("brackets")]]
pub struct Brackets;

#[derive(Debug, Error, Diagnostic)]
#[error("e")]
#[diagnostic(help("{} {x:?} {0} {{lit}} {r#type}", .x + 1, x = 2,), severity("ERR"))]
pub struct Help {
    x: u32,
    r#type: String,
}

#[derive(Debug, Error, Diagnostic)]
#[error("e")]
#[diagnostic(help("{0} {1} {} {}", (.1).len(), [.0, 1u8][0]))]
pub struct TupleHelp(u8, String);

#[derive(Debug, Error, Diagnostic)]
#[error("e")]
pub enum Variants {
    #[diagnostic(code(v::a), help("named {name}"))]
    A {
        name: String,
        #[label(primary, "here {name}")]
        at: SourceSpan,
        #[label("also")]
        other: Option<SourceSpan>,
        #[label(collection, "many")]
        many: Vec<SourceSpan>,
        #[source_code]
        src: Option<String>,
    },
    #[diagnostic(transparent)]
    B(#[from] std::io::Error),
    #[diagnostic(forward(1), code(v::c))]
    C(u8, Box<dyn Diagnostic + Send + Sync>),
    #[diagnostic(url(docsrs), severity(warning))]
    D,
    #[diagnostic(severity = "info")]
    E(#[help] Option<String>, #[related] Vec<Inner>, #[diagnostic_source] Inner),
}

#[derive(Debug, Error, Diagnostic)]
#[error("inner")]
pub struct Inner;

#[derive(Debug, Error, Diagnostic)]
#[error("e")]
#[diagnostic(forward(inner))]
pub struct Forwarded<T: std::fmt::Debug + 'static> where T: Clone {
    inner: Inner,
    t: T,
    #[label = "eq label"]
    at: SourceSpan,
    #[label]
    bare: SourceSpan,
    #[label(collection)]
    spans: Vec<SourceSpan>,
}
