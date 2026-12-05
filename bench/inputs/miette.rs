#[derive(Debug, derive_under_test::Diagnostic)]
#[diagnostic(code(store::connect), help("check {host}:{port}"), url("https://example.com/{port}"))]
pub struct Connect@ {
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
pub enum Parse@ {
    #[diagnostic(code(parse::eof), severity(Warning))]
    Eof { #[source_code] src: String, #[label = "ends here"] at: miette::SourceSpan },
    #[diagnostic(code(parse::token), help("expected {}", .1))]
    Token(#[label("this")] miette::SourceSpan, String),
    #[diagnostic(transparent)]
    Inner(Connect@),
    #[diagnostic(severity("advice"), url("https://example.com/{0}"))]
    Other(u32, #[related] Vec<Connect@>),
}

#[derive(Debug, derive_under_test::Diagnostic)]
#[diagnostic(forward(inner), code(wrap))]
pub struct Wrap@<T: std::fmt::Debug> {
    inner: Parse@,
    #[help]
    advice: Option<String>,
    #[label(collection, "item")]
    spans: Vec<miette::SourceSpan>,
    #[diagnostic_source]
    cause: Connect@,
    value: T,
}

impl std::fmt::Display for Connect@ {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("connect")
    }
}
impl std::error::Error for Connect@ {}
impl std::fmt::Display for Parse@ {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("parse")
    }
}
impl std::error::Error for Parse@ {}
impl<T: std::fmt::Debug> std::fmt::Display for Wrap@<T> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("wrap")
    }
}
impl<T: std::fmt::Debug> std::error::Error for Wrap@<T> {}
