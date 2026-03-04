//! Error types for JSON repair operations.

use std::io;
use thiserror::Error;

/// Errors that can occur during JSON repair.
#[derive(Error, Debug)]
pub enum JsonRepairError {
    /// JSON is too broken to repair
    #[error("JSON is too broken to repair")]
    UnrepairableJson,

    /// IO error during file operations
    #[error("IO error: {0}")]
    IoError(#[from] io::Error),

    /// Serde JSON error during parsing
    #[error("Serde JSON error: {0}")]
    SerdeError(#[from] serde_json::Error),

    /// Invalid UTF-8 in input
    #[error("Invalid UTF-8 in input")]
    Utf8Error,
}

/// Result type alias for JSON repair operations.
pub type Result<T> = std::result::Result<T, JsonRepairError>;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_error_display() {
        let err = JsonRepairError::UnrepairableJson;
        assert_eq!(err.to_string(), "JSON is too broken to repair");
    }

    #[test]
    fn test_error_unrepairable() {
        let err = JsonRepairError::UnrepairableJson;
        assert!(err.to_string().contains("too broken"));
    }
}
