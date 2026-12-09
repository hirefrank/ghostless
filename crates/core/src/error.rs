//! Core error types shared across CLI and GUI layers.

use thiserror::Error;

/// Unified error type returned by `ghostless-core` operations.
#[derive(Debug, Error)]
pub enum CoreError {
    /// A voice project is missing, unreadable, or violates a contract invariant.
    /// Mirrors Python's `ProjectError` (CLI exit code 2).
    #[error("{0}")]
    Project(String),

    /// Filesystem or OS I/O error. Mirrors Python's `OSError` (CLI exit code 2).
    #[error("{0}")]
    Io(#[from] std::io::Error),

    /// JSON serialization or deserialization error.
    #[error("{0}")]
    Json(#[from] serde_json::Error),
}

impl CoreError {
    /// Construct a `Project` error from any message string.
    pub fn project(msg: impl Into<String>) -> Self {
        Self::Project(msg.into())
    }
}
