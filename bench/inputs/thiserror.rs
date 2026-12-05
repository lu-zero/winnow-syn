#[derive(Debug, derive_under_test::Error)]
pub enum StoreError@ {
    #[error("connection to {host}:{port} failed")]
    Connect { host: String, port: u16, #[source] cause: std::io::Error },
    #[error("record {0} not found in {1:?}")]
    NotFound(u64, &'static str),
    #[error(transparent)]
    Io(#[from] std::io::Error),
    #[error("parse error at line {line}: {msg}", msg = .message.trim())]
    Parse { line: usize, message: String },
    #[error("invalid utf-8")]
    Utf8(#[from] std::str::Utf8Error),
    #[error("limit {limit:#x} exceeded by {}", .used - .limit)]
    Limit { limit: u32, used: u32 },
    #[error("timed out")]
    Timeout,
}

#[derive(Debug, derive_under_test::Error)]
#[error("request {id} failed: {source}")]
pub struct RequestError@<E: std::error::Error + 'static> {
    pub id: u64,
    #[source]
    pub source: E,
}

#[derive(Debug, derive_under_test::Error)]
#[error("{context}")]
pub struct WithContext@ {
    context: String,
    #[source]
    inner: Option<Box<dyn std::error::Error + Send + Sync>>,
}

#[derive(Debug, derive_under_test::Error)]
#[error(transparent)]
pub struct Opaque@(#[from] StoreError@);
