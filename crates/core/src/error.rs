//! Structured error type for all core APIs.
//!
//! Per the repo engineering rules: core APIs return this enum instead of
//! strings, and cancellation is a dedicated variant — never a string
//! sentinel.

/// Result alias used throughout the core crate.
pub type Result<T> = std::result::Result<T, Error>;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),

    #[error("FFmpeg not found. Run binaries/fetch_binaries script (or install FFmpeg on PATH).")]
    FfmpegNotFound,

    #[error("media runtime required for '{tool}': {reason}")]
    RuntimeRequired { tool: &'static str, reason: String },

    #[error("download failed: {0}")]
    Download(String),

    #[error("SHA256 mismatch for {file}: expected {expected}, got {actual}")]
    ChecksumMismatch {
        file: String,
        expected: String,
        actual: String,
    },

    #[error("FFmpeg failed:\n{0}")]
    FfmpegFailed(String),

    #[error("ffprobe failed: {0}")]
    ProbeFailed(String),

    #[error("the job was cancelled")]
    Cancelled,

    #[error("invalid input: {0}")]
    InvalidInput(String),

    #[error("invalid option: {0}")]
    InvalidOption(String),

    #[error("unsupported: {0}")]
    Unsupported(String),

    #[error("decode failed: {0}")]
    Decode(String),

    #[error("encode failed: {0}")]
    Encode(String),

    #[error("no writable output folder found")]
    NoWritableOutput,

    #[error("update feed error: {0}")]
    UpdateFeed(String),

    #[error("update package is unsigned (missing sparkle:edSignature)")]
    UpdateUnsigned,

    #[error("update signature verification failed")]
    UpdateSignatureInvalid,

    #[error("internal error: {0}")]
    Internal(String),
}

impl Error {
    /// Convenience constructor for one-off readable messages.
    pub fn msg(message: impl Into<String>) -> Self {
        Error::Internal(message.into())
    }
}
