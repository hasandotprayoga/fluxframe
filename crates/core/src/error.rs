use std::{fmt, path::PathBuf};

use thiserror::Error;

use crate::limits::{MAX_DIMENSION, MAX_PIXELS};

#[derive(Debug, Error, Clone, PartialEq, Eq)]
pub enum CoreError {
    #[error("frame size {width}x{height} is invalid: width and height must be in 1..={MAX_DIMENSION} and total pixels <= {MAX_PIXELS}")]
    InvalidFrameSize { width: u32, height: u32 },
}

/// Category of a validation issue; drives CLI exit codes (2 vs 3).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IssueKind {
    /// Invalid composition content.
    Invalid,
    /// Missing, unsafe or unreadable asset.
    Asset,
}

/// One validation problem with a JSON path such as `$.layers[1].opacity`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Issue {
    pub kind: IssueKind,
    pub path: String,
    pub message: String,
}

impl Issue {
    pub fn invalid(path: impl Into<String>, message: impl Into<String>) -> Self {
        Self {
            kind: IssueKind::Invalid,
            path: path.into(),
            message: message.into(),
        }
    }

    pub fn asset(path: impl Into<String>, message: impl Into<String>) -> Self {
        Self {
            kind: IssueKind::Asset,
            path: path.into(),
            message: message.into(),
        }
    }
}

impl fmt::Display for Issue {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.path, self.message)
    }
}

#[derive(Debug, Error)]
pub enum LoadError {
    #[error("cannot read composition {path}: {source}")]
    Io {
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },
    #[error("composition {path} exceeds {limit} bytes")]
    TooLarge { path: PathBuf, limit: u64 },
    /// Malformed JSON or wrong field types. `path` is a JSON path.
    #[error("{path}: {message}")]
    Parse { path: String, message: String },
    #[error("composition is invalid:\n{}", format_issues(.0))]
    Invalid(Vec<Issue>),
}

impl LoadError {
    /// True when the failure is caused only by assets (CLI exit code 3).
    pub fn is_asset_error(&self) -> bool {
        matches!(self, LoadError::Invalid(issues)
            if !issues.is_empty() && issues.iter().all(|i| i.kind == IssueKind::Asset))
    }
}

fn format_issues(issues: &[Issue]) -> String {
    issues
        .iter()
        .map(|i| format!("  {i}"))
        .collect::<Vec<_>>()
        .join("\n")
}
