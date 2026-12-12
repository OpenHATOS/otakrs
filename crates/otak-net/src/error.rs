use std::io;

/// Transport or protocol failure.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum NetError {
    #[error("I/O error: {0}")]
    Io(#[from] io::Error),
    #[error("TLS error: {0}")]
    Tls(#[from] rustls::Error),
    #[error("invalid certificate or key file: {0}")]
    Certificate(String),
    #[error("framing error: {0}")]
    Frame(#[from] otak_proto::FrameError),
    #[error("connection closed")]
    Closed,
}
