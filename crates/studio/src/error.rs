//! Structured IPC errors shared by headless handlers and Tauri commands.

use ghostless_core::CoreError;
use serde::{Deserialize, Serialize};

/// Structured error serialized across the Tauri IPC boundary.
///
/// Every variant serializes as `{ "code": "...", "message": "...", ... }` so
/// the frontend can branch deterministically on conflict and protection errors
/// without string parsing.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, thiserror::Error)]
#[serde(tag = "code", rename_all = "camelCase")]
pub enum StudioError {
    #[error("{message}")]
    Project { message: String },
    #[error("{message}")]
    NotFound { message: String },
    #[error("{message}")]
    ProtectedPath { message: String },
    #[error("{message}")]
    OutsideWorkspace { message: String },
    #[error("{message}")]
    Conflict {
        message: String,
        #[serde(rename = "expectedSha256")]
        expected_sha256: String,
        #[serde(rename = "actualSha256")]
        actual_sha256: String,
    },
    #[error("{message}")]
    InvalidInput { message: String },
    #[error("{message}")]
    Io { message: String },
}

impl StudioError {
    pub fn project(message: impl Into<String>) -> Self {
        Self::Project {
            message: message.into(),
        }
    }

    pub fn not_found(message: impl Into<String>) -> Self {
        Self::NotFound {
            message: message.into(),
        }
    }

    pub fn protected_path(message: impl Into<String>) -> Self {
        Self::ProtectedPath {
            message: message.into(),
        }
    }

    pub fn outside_workspace(message: impl Into<String>) -> Self {
        Self::OutsideWorkspace {
            message: message.into(),
        }
    }

    pub fn conflict(
        message: impl Into<String>,
        expected_sha256: impl Into<String>,
        actual_sha256: impl Into<String>,
    ) -> Self {
        Self::Conflict {
            message: message.into(),
            expected_sha256: expected_sha256.into(),
            actual_sha256: actual_sha256.into(),
        }
    }

    pub fn invalid_input(message: impl Into<String>) -> Self {
        Self::InvalidInput {
            message: message.into(),
        }
    }

    pub fn io(message: impl Into<String>) -> Self {
        Self::Io {
            message: message.into(),
        }
    }
}

impl From<CoreError> for StudioError {
    fn from(err: CoreError) -> Self {
        match err {
            CoreError::Project(msg) => Self::project(msg),
            CoreError::Io(io_err) if io_err.kind() == std::io::ErrorKind::NotFound => {
                Self::not_found(io_err.to_string())
            }
            CoreError::Io(io_err) => Self::io(io_err.to_string()),
            CoreError::Json(json_err) => Self::io(json_err.to_string()),
        }
    }
}

impl From<std::io::Error> for StudioError {
    fn from(err: std::io::Error) -> Self {
        if err.kind() == std::io::ErrorKind::NotFound {
            Self::not_found(err.to_string())
        } else {
            Self::io(err.to_string())
        }
    }
}
