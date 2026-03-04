//! # JSON Repair for LLM Output
//!
//! A fast JSON repair library specifically designed for handling malformed JSON
//! commonly produced by Large Language Models (LLMs).
//!
//! ## Performance
//!
//! This library is optimized for speed with:
//! - **Zero-allocation parsing** using byte slicing instead of `Vec<char>`
//! - **memchr-optimized** character searching with SIMD instructions
//! - **Pre-allocated output buffers** to minimize reallocations
//! - **Single-pass markdown detection** for LLM code block extraction
//!
//! ## Quick Start
//!
//! ```rust
//! use json_repair::Repairer;
//!
//! // Simple repair (most common usage)
//! let broken = r#"{name: 'John', age: 30,}"#;
//! let repaired = Repairer::new().repair(broken).unwrap();
//! assert!(repaired.contains(r#""name":"John""#) && repaired.contains(r#""age":30"#));
//! # Ok::<(), Box<dyn std::error::Error>>(())
//! ```
//!
//! ## Builder Pattern API
//!
//! ```rust
//! use json_repair::Repairer;
//! # use serde_json::Value;
//!
//! // With options
//! let repaired = Repairer::new()
//!     .skip_validation(true)
//!     .preserve_unicode(true)
//!     .repair(r#"{中国: "测试"}"#)
//!     .unwrap();
//!
//! // Direct to Value
//! let value: Value = Repairer::new().parse(r#"{name: 'John'}"#).unwrap();
//! # Ok::<(), Box<dyn std::error::Error>>(())
//! ```
//!
//! ## Features
//!
//! LLMs frequently produce JSON with these issues—all are repaired:
//!
//! - **Missing quotes** → `{name: "John"}` → `{"name":"John"}`
//! - **Single quotes** → `{'name': 'John'}` → `{"name":"John"}`
//! - **Trailing commas** → `{"name": "John",}` → `{"name":"John"}`
//! - **Incomplete JSON** → `{"name": "John"` → `{"name":"John"}`
//! - **Unquoted keys** → `{key: "value"}` → `{"key":"value"}`
//! - **JavaScript literals** → `{value: None}` → `{"value":null}`
//! - **Comments** → `{name: "John" // comment}` → `{"name":"John"}`
//! - **Markdown code blocks** → Extracts JSON from ` ```json...``` `
//! - **Explanatory text** → Skips text before JSON like "Here's the JSON:"
//!
//! ## Convenience Functions
//!
//! ```rust
//! use json_repair::{repair, loads};
//! use serde_json::Value;
//!
//! // Simple string repair
//! let repaired = repair(r#"{name: 'John'}"#).unwrap();
//!
//! // Direct to Value
//! let value: Value = loads(r#"{name: 'John'}"#).unwrap();
//! # Ok::<(), Box<dyn std::error::Error>>(())
//! ```
//!
//! ## Options
//!
//! | Option | Default | Description |
//! |--------|---------|-------------|
//! | `skip_validation` | `false` | Skip serde_json validation for performance |
//! | `preserve_unicode` | `false` | Keep Unicode chars vs ASCII escaping (`\uXXXX`) |
//! | `stream_mode` | `false` | Handle incomplete/incremental JSON |

mod error;
mod parser;
mod repairer;

// Re-exports
pub use error::{JsonRepairError, Result};
pub use repairer::{from_file, loads, repair, Repairer};

// Re-export serde_json::Value for convenience
pub use serde_json::Value;

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    use tempfile::NamedTempFile;

    #[test]
    fn test_basic_repair() {
        // Missing quotes around keys
        let result = repair(r#"{name: "John", age: 30}"#).unwrap();
        assert!(result.contains(r#""name":"John""#) && result.contains(r#""age":30"#));

        // Single quotes
        let result = repair(r#"{'name': 'John', 'age': 30}"#).unwrap();
        assert!(result.contains("John") && result.contains("30"));

        // Trailing comma
        let result = repair(r#"{"name": "John", "age": 30,}"#).unwrap();
        let value: Value = serde_json::from_str(&result).unwrap();
        assert_eq!(value["name"], "John");
        assert_eq!(value["age"], 30);
    }

    #[test]
    fn test_incomplete_json() {
        // Missing closing brace
        let result = repair(r#"{"name": "John", "age": 30"#).unwrap();
        let value: Value = serde_json::from_str(&result).unwrap();
        assert_eq!(value["name"], "John");

        // Missing closing bracket
        let result = repair(r#"["a", "b", "c""#).unwrap();
        let value: Value = serde_json::from_str(&result).unwrap();
        assert_eq!(value.as_array().unwrap().len(), 3);

        // Completely incomplete object
        let result = repair(r#"{"name": "John"#).unwrap();
        let value: Value = serde_json::from_str(&result).unwrap();
        assert_eq!(value["name"], "John");
    }

    #[test]
    fn test_literals() {
        // Boolean values
        let result = repair(r#"{"active": true, "inactive": false}"#).unwrap();
        assert!(result.contains("true") && result.contains("false"));

        // Null values
        let result = repair(r#"{"value": null}"#).unwrap();
        assert!(result.contains("null"));

        // Alternative null representations
        let result = repair(r#"{"value": None}"#).unwrap();
        assert!(result.contains(r#""value":null"#));

        let result = repair(r#"{"value": undefined}"#).unwrap();
        assert!(result.contains(r#""value":null"#));
    }

    #[test]
    fn test_arrays() {
        // Mixed array
        let result = repair(r#"[1, "two", true, null]"#).unwrap();
        let value: Value = serde_json::from_str(&result).unwrap();
        assert_eq!(value.as_array().unwrap().len(), 4);

        // Array with trailing comma
        let result = repair(r#"[1, 2, 3,]"#).unwrap();
        let value: Value = serde_json::from_str(&result).unwrap();
        assert_eq!(value.as_array().unwrap().len(), 3);

        // Array with single trailing comma only
        let result = repair(r#"[1, 2, 3]"#).unwrap();
        let value: Value = serde_json::from_str(&result).unwrap();
        assert_eq!(value.as_array().unwrap().len(), 3);
    }

    #[test]
    fn test_numbers() {
        // Test simple numbers individually
        let result = repair(r#"{"int": 42}"#).unwrap();
        let value: Value = serde_json::from_str(&result).unwrap();
        assert_eq!(value["int"], 42);

        let result = repair(r#"{"float": 3.14}"#).unwrap();
        let value: Value = serde_json::from_str(&result).unwrap();
        assert_eq!(value["float"], 3.14);

        let result = repair(r#"{"negative": -10}"#).unwrap();
        let value: Value = serde_json::from_str(&result).unwrap();
        assert_eq!(value["negative"], -10);

        // Invalid numbers should become strings
        let result = repair(r#"{invalid: abc123}"#).unwrap();
        assert!(result.contains(r#""invalid":"abc123""#));
    }

    #[test]
    fn test_loads_function() {
        let value = loads(r#"{name: "John", age: 30}"#).unwrap();

        if let Value::Object(obj) = value {
            assert_eq!(obj["name"], "John");
            assert_eq!(obj["age"], 30);
        } else {
            panic!("Expected object");
        }
    }

    #[test]
    fn test_unicode_preservation() {
        let result = Repairer::new()
            .preserve_unicode(true)
            .repair(r#"{"chinese": "统一码"}"#)
            .unwrap();
        assert!(result.contains("统一码"));
    }

    #[test]
    fn test_comments_removal() {
        // Line comments
        let result = repair(
            r#"{"name": "John", // this is a comment
        "age": 30}"#,
        )
        .unwrap();
        assert!(result.contains(r#""name""#) && result.contains(r#""age""#));

        // Block comments
        let result = repair(r#"{"name": "John", /* comment */ "age": 30}"#).unwrap();
        assert!(result.contains(r#""name""#) && result.contains(r#""age""#));
    }

    #[test]
    fn test_empty_input() {
        let result = repair("").unwrap();
        assert_eq!(result, "{}");

        let result = repair("   ").unwrap();
        assert_eq!(result, "{}");
    }

    #[test]
    fn test_nested_structures() {
        let result =
            repair(r#"{users: [{name: "John", active: true}, {name: "Jane", active: false}]}"#)
                .unwrap();
        let value: Value = serde_json::from_str(&result).unwrap();
        assert!(value["users"].is_array());
        assert_eq!(value["users"].as_array().unwrap().len(), 2);
    }

    #[test]
    fn test_llm_common_errors() {
        // LLM often adds markdown code blocks
        let result = repair(
            r#"```json
        {
            "name": "John",
            "age": 30
        }
        ```"#,
        )
        .unwrap();
        assert!(result.contains(r#""name""#) && result.contains(r#""age""#));

        // LLM sometimes adds explanatory text
        let result = repair(r#"Here's the JSON: {"name": "John", "age": 30}"#).unwrap();
        assert!(result.contains(r#""name""#) && result.contains(r#""age""#));

        // Mixed quotes and missing commas
        let result = repair(r#"{"name": 'John' "age": 30}"#).unwrap();
        assert!(result.contains(r#""name""#) && result.contains(r#""age""#));
    }

    #[test]
    fn test_string_escaping() {
        // String with embedded quotes
        let result = repair(r#"{"message": "He said \"Hello\""}"#).unwrap();
        assert!(result.contains(r#""message""#) && result.contains("Hello"));

        // Unescaped quotes in single-quoted strings
        let result = repair(r#"{'message': 'He said "Hello"'}"#).unwrap();
        assert!(result.contains(r#""message""#) && result.contains("Hello"));
    }

    #[test]
    fn test_file_operations() {
        // Test from_file function
        let mut temp_file = NamedTempFile::new().unwrap();
        let broken_json = r#"{name: "John", age: 30}"#;
        temp_file.write_all(broken_json.as_bytes()).unwrap();

        let value = from_file(temp_file.path()).unwrap();

        if let Value::Object(obj) = value {
            assert_eq!(obj["name"], "John");
            assert_eq!(obj["age"], 30);
        } else {
            panic!("Expected object");
        }
    }

    #[test]
    fn test_skip_validation() {
        // This should work even if we skip validation
        let result = Repairer::new()
            .skip_validation(true)
            .repair(r#"{name: "John"}"#);
        assert!(result.is_ok());
    }

    #[test]
    fn test_extremely_broken_json() {
        // Multiple issues at once
        let result = repair(
            r#"
        {
            name: 'John',
            age: 30,
            hobbies: ['reading', 'swimming'],
            address: {
                street: "123 Main St",
                city: 'New York'
            },
            active: true,
            balance: null
        }"#,
        )
        .unwrap();

        // Verify it's valid JSON
        let parsed: Value = serde_json::from_str(&result).unwrap();
        assert!(parsed.is_object());
        assert_eq!(parsed["name"], "John");
        assert_eq!(parsed["age"], 30);
    }

    #[test]
    fn test_scientific_notation() {
        let result = repair(r#"{"small": 1e-10, "large": 1.23e+15}"#).unwrap();
        let value: Value = serde_json::from_str(&result).unwrap();
        assert_eq!(value["small"], 1e-10);
        assert_eq!(value["large"], 1.23e15);
    }

    #[test]
    fn test_repairer_builder() {
        let repairer = Repairer::new().skip_validation(true).preserve_unicode(true);

        // Test that builder methods work by actually using the repairer
        let result = repairer.repair(r#"{test: true}"#);
        assert!(result.is_ok());
    }

    #[test]
    fn test_convenience_repair_function() {
        let result = repair(r#"{test: true}"#).unwrap();
        assert!(result.contains(r#""test""#) && result.contains("true"));
    }

    #[test]
    fn test_loads_convenience() {
        let value = loads(r#"{test: true}"#).unwrap();
        if let Value::Object(obj) = value {
            assert_eq!(obj["test"], true);
        } else {
            panic!("Expected object");
        }
    }
}
