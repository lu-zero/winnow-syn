//! Prints what the generated impls do.  Every case must print the same.

use miette::Diagnostic;

#[derive(Debug, derive_under_test::Diagnostic)]
#[diagnostic(code(store::connect), help("check {host}:{port}"), url("https://example.com/{port}"))]
pub struct Connect {
    pub host: String,
    pub port: u16,
    #[source_code]
    pub src: String,
    #[label(primary, "at {port}")]
    pub at: miette::SourceSpan,
    #[label("and here")]
    pub other: Option<miette::SourceSpan>,
}

#[derive(Debug, derive_under_test::Diagnostic)]
pub enum Parse {
    #[diagnostic(code(parse::eof), severity(Warning))]
    Eof { #[source_code] src: String, #[label = "ends here"] at: miette::SourceSpan },
    #[diagnostic(code(parse::token), help("expected {}", .1))]
    Token(#[label("this")] miette::SourceSpan, String),
    #[diagnostic(transparent)]
    Inner(Connect),
    #[diagnostic(severity("advice"), url("https://example.com/{0}"))]
    Other(u32, #[related] Vec<Connect>),
}

#[derive(Debug, derive_under_test::Diagnostic)]
#[diagnostic(forward(inner), code(wrap))]
pub struct Wrap<T: std::fmt::Debug> {
    inner: Parse,
    #[help]
    advice: Option<String>,
    #[label(collection, "item")]
    spans: Vec<miette::SourceSpan>,
    #[diagnostic_source]
    cause: Connect,
    value: T,
}

impl std::fmt::Display for Connect {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("connect")
    }
}
impl std::error::Error for Connect {}
impl std::fmt::Display for Parse {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("parse")
    }
}
impl std::error::Error for Parse {}
impl<T: std::fmt::Debug> std::fmt::Display for Wrap<T> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("wrap")
    }
}
impl<T: std::fmt::Debug> std::error::Error for Wrap<T> {}

fn show(d: &dyn Diagnostic) {
    let text = |x: Option<Box<dyn std::fmt::Display + '_>>| x.map(|x| x.to_string());
    print!("{:?} {:?} {:?} {:?}", text(d.code()), d.severity(), text(d.help()), text(d.url()));
    for label in d.labels().into_iter().flatten() {
        print!(" [{} {} {:?} {}]", label.offset(), label.len(), label.label(), label.primary());
    }
    let related = d.related().map(|r| r.count());
    let source = d.diagnostic_source().map(|s| text(s.code()));
    println!(" src={} related={related:?} source={source:?}", d.source_code().is_some());
}

fn connect() -> Connect {
    Connect {
        host: "db".into(),
        port: 5432,
        src: "connect db".into(),
        at: (8, 2).into(),
        other: Some((0, 7).into()),
    }
}

fn main() {
    show(&connect());
    show(&Parse::Eof { src: "abc".into(), at: (3, 0).into() });
    show(&Parse::Token((1, 1).into(), "`)`".into()));
    show(&Parse::Inner(connect()));
    show(&Parse::Other(42, vec![connect(), connect()]));
    let wrap = |advice: Option<&str>| Wrap {
        inner: Parse::Other(1, vec![]),
        advice: advice.map(Into::into),
        spans: vec![(0, 1).into(), (2, 3).into()],
        cause: connect(),
        value: 7u8,
    };
    show(&wrap(Some("try again")));
    show(&wrap(None));
}
