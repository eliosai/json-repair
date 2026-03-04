//! JSON repairer with builder pattern API.

use crate::error::Result;
use crate::parser::Parser;
use serde_json::Value;
use std::fmt::Write;
use std::fs;
use std::io::Read;
use std::path::Path;

/// Escape non-ASCII characters in a JSON string.
fn escape_non_ascii(json: &str) -> String {
    let mut result = String::with_capacity(json.len() * 2);
    let mut in_string = false;
    let mut escape_next = false;

    for ch in json.chars() {
        if escape_next {
            result.push(ch);
            escape_next = false;
            continue;
        }

        if ch == '\\' {
            result.push(ch);
            escape_next = true;
            continue;
        }

        if ch == '"' {
            in_string = !in_string;
            result.push(ch);
            continue;
        }

        if in_string && !ch.is_ascii() {
            write!(&mut result, "\\u{:04x}", ch as u32).unwrap();
        } else {
            result.push(ch);
        }
    }

    result
}

/// JSON repairer with fluent builder API.
///
/// # Example
///
/// ```
/// use json_repair::Repairer;
/// # use serde_json::Value;
///
/// // Simple repair with defaults
/// let repaired = Repairer::new().repair("{name: 'John'}").unwrap();
///
/// // With options
/// let repaired = Repairer::new()
///     .skip_validation(true)
///     .preserve_unicode(true)
///     .repair("{name: 'John'}")
///     .unwrap();
///
/// // Direct to Value
/// let value: Value = Repairer::new().parse("{name: 'John'}").unwrap();
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Debug, Clone)]
pub struct Repairer {
    skip_validation: bool,
    preserve_unicode: bool,
    stream_mode: bool,
}

impl Default for Repairer {
    fn default() -> Self {
        Self {
            skip_validation: false,
            preserve_unicode: false,
            stream_mode: false,
        }
    }
}

impl Repairer {
    /// Creates a new repairer with default settings.
    #[inline]
    pub fn new() -> Self {
        Self::default()
    }

    /// Skip serde_json validation for performance.
    ///
    /// When `true`, the repaired JSON is not validated with serde_json.
    /// This is faster but may return invalid JSON.
    #[inline]
    pub fn skip_validation(mut self, skip: bool) -> Self {
        self.skip_validation = skip;
        self
    }

    /// Preserve Unicode characters instead of ASCII-escaping them.
    ///
    /// When `false` (default), non-ASCII characters are escaped as `\uXXXX`.
    /// When `true`, Unicode characters are preserved as-is.
    #[inline]
    pub fn preserve_unicode(mut self, preserve: bool) -> Self {
        self.preserve_unicode = preserve;
        self
    }

    /// Enable stream mode for handling incomplete/incremental JSON.
    ///
    /// This option allows the repairer to handle streaming or incomplete JSON
    /// that may be received in chunks.
    #[inline]
    pub fn stream_mode(mut self, stream: bool) -> Self {
        self.stream_mode = stream;
        self
    }

    /// Repair a JSON string.
    ///
    /// # Arguments
    ///
    /// * `input` - The broken JSON string to repair
    ///
    /// # Returns
    ///
    /// The repaired JSON as a string.
    ///
    /// # Example
    ///
    /// ```
    /// # use json_repair::Repairer;
    /// let repaired = Repairer::new().repair("{name: 'John', age: 30,}").unwrap();
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    pub fn repair(&self, input: &str) -> Result<String> {
        // Handle empty input
        if input.trim().is_empty() {
            return Ok("{}".to_string());
        }

        // Fast path: try parsing as-is first (only when preserving Unicode to avoid re-escaping)
        if !self.skip_validation && self.preserve_unicode {
            if let Ok(value) = serde_json::from_str::<Value>(input) {
                return Ok(serde_json::to_string(&value)?);
            }
        }

        // Repair using optimized parser
        let mut parser = Parser::new(input).preserve_unicode(self.preserve_unicode);
        parser.parse()?;

        let repaired = parser.into_result();

        // Validate unless skipped
        if !self.skip_validation {
            let parsed: Value = serde_json::from_str(&repaired)?;
            // Re-serialize with proper Unicode handling
            if self.preserve_unicode {
                return Ok(serde_json::to_string(&parsed)?);
            } else {
                return Ok(escape_non_ascii(&repaired));
            }
        }

        // When skipping validation but ASCII escaping is needed, still escape
        if !self.preserve_unicode {
            return Ok(escape_non_ascii(&repaired));
        }

        Ok(repaired)
    }

    /// Repair and parse a JSON string directly to a Value.
    ///
    /// # Arguments
    ///
    /// * `input` - The broken JSON string to repair and parse
    ///
    /// # Returns
    ///
    /// The parsed `serde_json::Value`.
    ///
    /// # Example
    ///
    /// ```
    /// # use json_repair::Repairer;
    /// # use serde_json::Value;
    /// let value: Value = Repairer::new().parse("{name: 'John', age: 30}").unwrap();
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    pub fn parse(&self, input: &str) -> Result<Value> {
        let repaired = self.repair(input)?;
        Ok(serde_json::from_str(&repaired)?)
    }

    /// Repair and parse JSON from a file.
    ///
    /// # Arguments
    ///
    /// * `path` - Path to the JSON file
    ///
    /// # Returns
    ///
    /// The parsed `serde_json::Value`.
    ///
    /// # Example
    ///
    /// ```no_run
    /// # use json_repair::Repairer;
    /// let value = Repairer::new().from_file("broken.json").unwrap();
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    pub fn from_file<P: AsRef<Path>>(&self, path: P) -> Result<Value> {
        let content = fs::read_to_string(path)?;
        self.parse(&content)
    }

    /// Repair and parse JSON from a reader.
    ///
    /// # Arguments
    ///
    /// * `reader` - A reader containing JSON data
    ///
    /// # Returns
    ///
    /// The parsed `serde_json::Value`.
    ///
    /// # Example
    ///
    /// ```
    /// # use json_repair::Repairer;
    /// # use std::io::Cursor;
    /// # use serde_json::Value;
    /// let cursor = Cursor::new(b"{name: 'John'}");
    /// let value: Value = Repairer::new().load(cursor).unwrap();
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    pub fn load<R: Read>(&self, mut reader: R) -> Result<Value> {
        let mut content = String::new();
        reader.read_to_string(&mut content)?;
        self.parse(&content)
    }
}

/// Convenience function to repair JSON with default options.
///
/// # Example
///
/// ```
/// # use json_repair::repair;
/// let repaired = repair("{name: 'John', age: 30,}").unwrap();
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
pub fn repair(json_str: &str) -> Result<String> {
    Repairer::new().repair(json_str)
}

/// Convenience function to repair and parse JSON with default options.
///
/// # Example
///
/// ```
/// # use json_repair::loads;
/// # use serde_json::Value;
/// let value: Value = loads("{name: 'John', age: 30}").unwrap();
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
pub fn loads(json_str: &str) -> Result<Value> {
    Repairer::new().parse(json_str)
}

/// Convenience function to repair and parse JSON from a file.
///
/// # Example
///
/// ```no_run
/// # use json_repair::from_file;
/// # use serde_json::Value;
/// let value: Value = from_file("broken.json").unwrap();
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
pub fn from_file<P: AsRef<Path>>(path: P) -> Result<Value> {
    Repairer::new().from_file(path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_repairer_new() {
        let repairer = Repairer::new();
        assert_eq!(repairer.skip_validation, false);
        assert_eq!(repairer.preserve_unicode, false);
    }

    #[test]
    fn test_repairer_builder() {
        let repairer = Repairer::new().skip_validation(true).preserve_unicode(true);

        assert!(repairer.skip_validation);
        assert!(repairer.preserve_unicode);
    }

    #[test]
    fn test_repair_basic() {
        let repaired = Repairer::new().repair(r#"{name: "John"}"#).unwrap();
        assert!(repaired.contains("name") && repaired.contains("John"));
    }

    #[test]
    fn test_repair_single_quotes() {
        let repaired = Repairer::new().repair(r#"{'name': 'John'}"#).unwrap();
        assert!(repaired.contains("name") && repaired.contains("John"));
    }

    #[test]
    fn test_repair_trailing_comma() {
        let repaired = Repairer::new().repair(r#"{"name": "John",}"#).unwrap();
        let value: Value = serde_json::from_str(&repaired).unwrap();
        assert_eq!(value["name"], "John");
    }

    #[test]
    fn test_parse() {
        let value = Repairer::new().parse(r#"{name: "John", age: 30}"#).unwrap();
        if let Value::Object(obj) = value {
            assert_eq!(obj["name"], "John");
            assert_eq!(obj["age"], 30);
        } else {
            panic!("Expected object");
        }
    }

    #[test]
    fn test_convenience_function() {
        let repaired = repair(r#"{test: true}"#).unwrap();
        assert!(repaired.contains("test") && repaired.contains("true"));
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

    #[test]
    fn test_empty_input() {
        let repaired = Repairer::new().repair("").unwrap();
        assert_eq!(repaired, "{}");

        let repaired = Repairer::new().repair("   ").unwrap();
        assert_eq!(repaired, "{}");
    }

    #[test]
    fn test_skip_validation() {
        let repaired = Repairer::new()
            .skip_validation(true)
            .repair(r#"{test: true}"#)
            .unwrap();
        assert!(repaired.contains("test"));
    }

    #[test]
    fn test_preserve_unicode() {
        let repaired = Repairer::new()
            .preserve_unicode(true)
            .repair(r#"{"中国": "测试"}"#)
            .unwrap();
        assert!(repaired.contains("中国"));
    }

    #[test]
    fn test_ensure_ascii() {
        let repaired = Repairer::new()
            .preserve_unicode(false)
            .repair(r#"{"中国": "测试"}"#)
            .unwrap();
        // Should have unicode escapes, not the actual characters
        assert!(!repaired.contains("中国"));
    }
}
