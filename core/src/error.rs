//! The domain's error type: one enum every port returns.

use std::fmt;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CoreError {
    /// The Linux container (uProot) is not bootstrapped or not running.
    ContainerNotReady,
    /// An external process exited unsuccessfully.
    ProcessFailed { code: Option<i32>, stderr: String },
    /// A requested project name or template is invalid.
    InvalidRequest(String),
    /// An IO failure, reduced to its message so core stays IO-free.
    Io(String),
    /// The operation is not supported by this adapter.
    Unsupported(&'static str),
}

impl fmt::Display for CoreError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::ContainerNotReady => write!(f, "container not ready"),
            Self::ProcessFailed { code, stderr } => {
                write!(f, "process failed (code {:?}): {}", code, stderr.trim())
            }
            Self::InvalidRequest(msg) => write!(f, "invalid request: {}", msg),
            Self::Io(msg) => write!(f, "io error: {}", msg),
            Self::Unsupported(what) => write!(f, "unsupported: {}", what),
        }
    }
}

impl std::error::Error for CoreError {}

pub type CoreResult<T> = Result<T, CoreError>;
