//! Prints what the generated impls do.  Every case must print the same.

use std::error::Error as _;

#[derive(Debug, derive_under_test::Error)]
enum StoreError {
    #[error("connection to {host}:{port} failed")]
    Connect { host: String, port: u16, #[source] cause: std::io::Error },
    #[error("record {0} not found in {1:?}")]
    NotFound(u64, &'static str),
    #[error(transparent)]
    Io(#[from] std::io::Error),
    #[error("parse error at line {line}: {msg}", msg = .message.trim())]
    Parse { line: usize, message: String },
    #[error("limit {limit:#x} exceeded by {}", .used - .limit)]
    Limit { limit: u32, used: u32 },
    #[error("{type} is a keyword", type = "`type`")]
    Keyword,
    #[error(fmt = shout)]
    Shout(&'static str),
}

fn shout(text: &&'static str, formatter: &mut std::fmt::Formatter) -> std::fmt::Result {
    write!(formatter, "{}!", text.to_uppercase())
}

#[derive(Debug, derive_under_test::Error)]
#[error("request {id} failed: {source}")]
struct RequestError<E: std::error::Error + 'static> {
    id: u64,
    #[source]
    source: E,
}

#[derive(Debug, derive_under_test::Error)]
#[error("{context}")]
struct WithContext {
    context: String,
    #[source]
    inner: Option<std::io::Error>,
}

#[derive(Debug, derive_under_test::Error)]
#[error(transparent)]
struct Opaque(#[from] StoreError);

fn show(error: &dyn std::error::Error) {
    print!("{error}");
    let mut source = error.source();
    while let Some(error) = source {
        print!(" <- {error}");
        source = error.source();
    }
    println!();
}

fn main() {
    let io = || std::io::Error::other("disk");
    show(&StoreError::Connect { host: "db".into(), port: 5432, cause: io() });
    show(&StoreError::NotFound(7, "users"));
    show(&StoreError::from(io()));
    show(&StoreError::Parse { line: 3, message: "  bad  ".into() });
    show(&StoreError::Limit { limit: 255, used: 300 });
    show(&StoreError::Keyword);
    show(&StoreError::Shout("stop"));
    show(&RequestError { id: 9, source: StoreError::NotFound(1, "x") });
    show(&WithContext { context: "loading".into(), inner: Some(io()) });
    show(&WithContext { context: "empty".into(), inner: None });
    show(&Opaque::from(StoreError::from(io())));
}
