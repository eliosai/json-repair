//! Fast byte-based JSON repair parser.
//!
//! Uses byte slicing and memchr for optimal performance.

use crate::error::Result;
use memchr::{memchr, memchr2};
use std::fmt::Write;

/// Parser state tracking for nested structures.
#[derive(Debug, Clone, Copy, PartialEq)]
enum ParseState {
    Root,
    Object,
    Array,
}

/// Fast JSON repair parser using byte slicing.
pub struct Parser<'a> {
    input: &'a [u8],
    pos: usize,
    output: String,
    state_stack: Vec<ParseState>,
    preserve_unicode: bool,
}

impl<'a> Parser<'a> {
    /// Create a new parser with the given input.
    pub fn new(input: &'a str) -> Self {
        Self {
            input: input.as_bytes(),
            pos: 0,
            output: String::with_capacity(input.len()),
            state_stack: vec![ParseState::Root],
            preserve_unicode: false,
        }
    }

    /// Set whether to preserve Unicode characters (vs ASCII escaping).
    pub fn preserve_unicode(mut self, preserve: bool) -> Self {
        self.preserve_unicode = preserve;
        self
    }

    /// Get current position.
    #[inline]
    pub fn pos(&self) -> usize {
        self.pos
    }

    /// Get current byte if available.
    #[inline]
    fn current(&self) -> Option<u8> {
        self.input.get(self.pos).copied()
    }

    /// Peek at byte at offset.
    #[inline]
    fn peek(&self, offset: usize) -> Option<u8> {
        self.input.get(self.pos + offset).copied()
    }

    /// Advance by one position.
    #[inline]
    fn advance(&mut self) {
        self.pos += 1;
    }

    /// Get current state.
    #[inline]
    fn current_state(&self) -> ParseState {
        *self.state_stack.last().unwrap_or(&ParseState::Root)
    }

    /// Push a new state.
    #[inline]
    fn push_state(&mut self, state: ParseState) {
        self.state_stack.push(state);
    }

    /// Pop current state.
    #[inline]
    fn pop_state(&mut self) {
        if self.state_stack.len() > 1 {
            self.state_stack.pop();
        }
    }

    /// Skip whitespace using memchr.
    fn skip_whitespace(&mut self) {
        let remaining = &self.input[self.pos..];
        // Find first non-whitespace byte
        if let Some(idx) = remaining
            .iter()
            .position(|&b| !matches!(b, b' ' | b'\t' | b'\n' | b'\r'))
        {
            self.pos += idx;
        } else {
            // All remaining is whitespace
            self.pos = self.input.len();
        }
    }

    /// Skip single-line comments.
    fn skip_line_comment(&mut self) {
        if let (Some(b'/'), Some(b'/')) = (self.current(), self.peek(1)) {
            self.pos += 2;
            // Find newline or end
            if let Some(nl_pos) = memchr(b'\n', &self.input[self.pos..]) {
                self.pos += nl_pos + 1;
            } else {
                self.pos = self.input.len();
            }
        }
    }

    /// Skip block comments.
    fn skip_block_comment(&mut self) {
        if let (Some(b'/'), Some(b'*')) = (self.current(), self.peek(1)) {
            self.pos += 2;
            // Find */
            if let Some(end) = memchr2(b'*', b'/', &self.input[self.pos..]) {
                // Need to check if */ is actually a sequence
                let remaining = &self.input[self.pos + end..];
                if remaining.first() == Some(&b'/') {
                    self.pos += end + 2;
                } else {
                    // Look for actual closing */
                    let pattern = [b'*', b'/'];
                    if let Some(pos) = self.input[self.pos..].windows(2).position(|w| w == pattern)
                    {
                        self.pos += pos + 2;
                    } else {
                        self.pos = self.input.len();
                    }
                }
            } else {
                self.pos = self.input.len();
            }
        }
    }

    /// Append byte to output.
    #[inline]
    fn append(&mut self, b: u8) {
        self.output.push(b as char);
    }

    /// Append str to output.
    #[inline]
    fn append_str(&mut self, s: &str) {
        self.output.push_str(s);
    }

    /// Append unicode escape sequence.
    fn append_unicode_escape(&mut self, ch: char) {
        write!(&mut self.output, "\\u{:04x}", ch as u32).unwrap();
    }

    /// Parse a string value (quoted or unquoted).
    fn parse_string(&mut self) -> Result<()> {
        let quote = match self.current() {
            Some(b'"') | Some(b'\'') => self.current().unwrap(),
            _ => {
                // Unquoted string - add opening quote
                self.append(b'"');
                return self.parse_unquoted_string();
            }
        };

        self.append(b'"');
        self.advance(); // Skip opening quote

        while let Some(b) = self.current() {
            if b == quote {
                self.advance();
                self.append(b'"');
                return Ok(());
            } else if b == b'\\' {
                self.append(b'\\');
                self.advance();
                if let Some(escaped) = self.current() {
                    self.append(escaped);
                    self.advance();
                }
            } else if b == b'"' && quote == b'\'' {
                self.append_str("\\\"");
                self.advance();
            } else {
                let ch = b as char;
                if self.preserve_unicode || ch.is_ascii() {
                    self.append(b);
                } else {
                    self.append_unicode_escape(ch);
                }
                self.advance();
            }
        }

        // Unclosed string - close it
        self.append(b'"');
        Ok(())
    }

    /// Parse an unquoted string value.
    fn parse_unquoted_string(&mut self) -> Result<()> {
        while let Some(b) = self.current() {
            match b {
                b',' | b'}' | b']' | b':' => break,
                b'"' => {
                    self.append_str("\\\"");
                    self.advance();
                }
                b'\\' => {
                    self.append_str("\\\\");
                    self.advance();
                }
                b' ' | b'\t' | b'\n' | b'\r' => {
                    // Check for trailing whitespace
                    let mut temp_pos = self.pos + 1;
                    let mut found_delimiter = false;
                    while let Some(&tb) = self.input.get(temp_pos) {
                        if matches!(tb, b',' | b'}' | b']' | b':') {
                            found_delimiter = true;
                            break;
                        } else if !matches!(tb, b' ' | b'\t' | b'\n' | b'\r') {
                            break;
                        }
                        temp_pos += 1;
                    }
                    if found_delimiter {
                        break;
                    }
                    self.append(b);
                    self.advance();
                }
                _ => {
                    let ch = b as char;
                    if self.preserve_unicode || ch.is_ascii() {
                        self.append(b);
                    } else {
                        self.append_unicode_escape(ch);
                    }
                    self.advance();
                }
            }
        }
        self.append(b'"');
        Ok(())
    }

    /// Parse a number value.
    fn parse_number(&mut self) -> Result<()> {
        let start_pos = self.pos;

        // Negative sign
        if self.current() == Some(b'-') {
            self.append(b'-');
            self.advance();
        }

        // Integer part
        if self.current() == Some(b'0') {
            self.append(b'0');
            self.advance();
        } else {
            while let Some(b) = self.current() {
                if b.is_ascii_digit() {
                    self.append(b);
                    self.advance();
                } else {
                    break;
                }
            }
        }

        // Decimal part
        if self.current() == Some(b'.') {
            self.append(b'.');
            self.advance();

            let before_decimal = self.pos;
            while let Some(b) = self.current() {
                if b.is_ascii_digit() {
                    self.append(b);
                    self.advance();
                } else {
                    break;
                }
            }

            // No digits after decimal?
            if self.pos == before_decimal {
                self.append(b'0');
            }
        }

        // Exponent part
        if matches!(self.current(), Some(b'e') | Some(b'E')) {
            self.append(self.current().unwrap());
            self.advance();

            if matches!(self.current(), Some(b'+') | Some(b'-')) {
                self.append(self.current().unwrap());
                self.advance();
            }

            let before_exp = self.pos;
            while let Some(b) = self.current() {
                if b.is_ascii_digit() {
                    self.append(b);
                    self.advance();
                } else {
                    break;
                }
            }

            if self.pos == before_exp {
                self.append(b'0');
            }
        }

        // If we didn't parse a valid number, treat as unquoted string
        if self.pos == start_pos || (self.pos == start_pos + 1 && self.input[start_pos] == b'-') {
            self.pos = start_pos;
            // Truncate any partial output
            // (simplified - we'll just add quotes)
            self.append(b'"');
            return self.parse_unquoted_string();
        }

        Ok(())
    }

    /// Parse a literal (true/false/null/none/undefined).
    fn parse_literal(&mut self) -> Result<()> {
        let start_pos = self.pos;

        while let Some(b) = self.current() {
            if matches!(b, b',' | b'}' | b']' | b':') || b.is_ascii_whitespace() {
                break;
            }
            self.advance();
        }

        let literal_bytes = &self.input[start_pos..self.pos];
        let literal = std::str::from_utf8(literal_bytes)
            .unwrap_or("")
            .to_lowercase();

        match literal.as_str() {
            "true" => self.append_str("true"),
            "false" => self.append_str("false"),
            "null" | "none" | "undefined" => self.append_str("null"),
            _ => {
                // Not a recognized literal - treat as unquoted string
                self.pos = start_pos;
                self.append(b'"');
                return self.parse_unquoted_string();
            }
        }

        Ok(())
    }

    /// Parse a JSON value.
    fn parse_value(&mut self) -> Result<()> {
        self.skip_whitespace();
        self.skip_line_comment();
        self.skip_block_comment();
        self.skip_whitespace();

        match self.current() {
            None => {
                // End of input - provide default
                self.append_str("null");
            }
            Some(b'"') | Some(b'\'') => {
                self.parse_string()?;
            }
            Some(b) if b.is_ascii_digit() || b == b'-' => {
                self.parse_number()?;
            }
            Some(b'{') => {
                self.parse_object()?;
            }
            Some(b'[') => {
                self.parse_array()?;
            }
            Some(b) if b.is_ascii_alphabetic() => {
                self.parse_literal()?;
            }
            _ => {
                // Invalid char - treat as unquoted string
                self.append(b'"');
                self.parse_unquoted_string()?;
            }
        }

        Ok(())
    }

    /// Parse an object.
    fn parse_object(&mut self) -> Result<()> {
        self.append(b'{');
        self.advance(); // Skip '{'
        self.push_state(ParseState::Object);

        let mut expecting_key = true;
        let mut needs_comma = false;

        loop {
            let pos_before = self.pos;

            self.skip_whitespace();
            self.skip_line_comment();
            self.skip_block_comment();
            self.skip_whitespace();

            // Auto-insert comma before next key/value
            if needs_comma && !expecting_key {
                if let Some(b) = self.current() {
                    if matches!(b, b'"' | b'\'' | b'a'..=b'z' | b'A'..=b'Z' | b'_') {
                        self.append(b',');
                        expecting_key = true;
                        needs_comma = false;
                    }
                }
            }

            match self.current() {
                None => {
                    // Incomplete object - close it
                    self.append(b'}');
                    break;
                }
                Some(b'}') => {
                    self.advance();
                    self.append(b'}');
                    break;
                }
                Some(b',') => {
                    self.advance();
                    self.skip_whitespace();
                    if matches!(self.current(), Some(b'}') | None) {
                        // Trailing comma - skip
                        continue;
                    }
                    if !expecting_key {
                        self.append(b',');
                        expecting_key = true;
                        needs_comma = false;
                    }
                    continue;
                }
                _ => {
                    if needs_comma {
                        self.append(b',');
                    }

                    if expecting_key {
                        // Parse key
                        if matches!(self.current(), Some(b'"') | Some(b'\'')) {
                            self.parse_string()?;
                        } else {
                            self.append(b'"');
                            self.parse_unquoted_string()?;
                        }

                        // Expect colon
                        self.skip_whitespace();
                        if self.current() == Some(b':') {
                            self.advance();
                            self.append(b':');
                        } else {
                            self.append(b':');
                        }

                        // Parse value
                        self.parse_value()?;

                        expecting_key = false;
                        needs_comma = true;
                    } else {
                        // Value without key - add default key
                        self.append_str("\"unknown\":");
                        self.parse_value()?;
                        expecting_key = false;
                        needs_comma = true;
                    }
                }
            }

            // Safety check
            if self.pos == pos_before && self.pos < self.input.len() {
                self.advance();
            }
        }

        self.pop_state();
        Ok(())
    }

    /// Parse an array.
    fn parse_array(&mut self) -> Result<()> {
        self.append(b'[');
        self.advance(); // Skip '['
        self.push_state(ParseState::Array);

        let mut needs_comma = false;

        loop {
            self.skip_whitespace();
            self.skip_line_comment();
            self.skip_block_comment();
            self.skip_whitespace();

            match self.current() {
                None => {
                    // Incomplete array - close it
                    self.append(b']');
                    break;
                }
                Some(b']') => {
                    self.advance();
                    self.append(b']');
                    break;
                }
                Some(b',') => {
                    self.advance();
                    self.skip_whitespace();
                    if matches!(self.current(), Some(b']') | None) {
                        // Trailing comma - skip
                        continue;
                    }
                    if needs_comma {
                        self.append(b',');
                        needs_comma = false;
                    }
                    continue;
                }
                _ => {
                    if needs_comma {
                        self.append(b',');
                    }
                    self.parse_value()?;
                    needs_comma = true;
                }
            }
        }

        self.pop_state();
        Ok(())
    }

    /// Extract JSON from markdown code block if present.
    fn extract_markdown_json(&mut self) {
        let start_marker = b"```json";
        let end_marker = b"```";

        // Find start
        let input_slice = &self.input[self.pos..];
        if input_slice.len() < start_marker.len() {
            return;
        }

        if let Some(start) = input_slice
            .windows(start_marker.len())
            .position(|w| w == start_marker)
        {
            let actual_start = self.pos + start + start_marker.len();

            // Find end after start
            if actual_start >= self.input.len() {
                return;
            }

            let remaining = &self.input[actual_start..];
            if remaining.len() < end_marker.len() {
                return;
            }

            if let Some(end) = remaining
                .windows(end_marker.len())
                .position(|w| w == end_marker)
            {
                self.input = &self.input[..actual_start + end];
                self.pos = 0;
                return;
            }
        }
    }

    /// Skip to JSON content, skipping explanatory text.
    fn skip_to_json_content(&mut self) {
        self.skip_whitespace();

        while let Some(b) = self.current() {
            if matches!(b, b'{' | b'[' | b'"' | b'\'' | b'-')
                || b.is_ascii_digit()
                || b.is_ascii_alphabetic()
            {
                break;
            }
            self.advance();
        }

        // Look for { or [ in remaining
        let remaining = &self.input[self.pos..];
        if let Some(brace_pos) = memchr2(b'{', b'[', remaining) {
            self.pos += brace_pos;
        }
    }

    /// Main parse entry point.
    pub fn parse(&mut self) -> Result<()> {
        // Extract from markdown if present
        self.extract_markdown_json();

        // Skip to actual JSON content
        self.skip_to_json_content();

        // Parse the value
        self.parse_value()?;

        // Skip trailing content
        self.skip_whitespace();

        Ok(())
    }

    /// Get the repaired JSON string.
    pub fn into_result(self) -> String {
        self.output
    }

    /// Get the repaired JSON string as a slice.
    pub fn get_result(&self) -> &str {
        &self.output
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_parser_creation() {
        let parser = Parser::new("{test}");
        assert_eq!(parser.input, b"{test}");
        assert!(parser.output.is_empty());
    }

    #[test]
    fn test_skip_whitespace() {
        let mut parser = Parser::new("   {");
        parser.skip_whitespace();
        assert_eq!(parser.current(), Some(b'{'));
    }

    #[test]
    fn test_preserve_unicode() {
        let mut parser = Parser::new("test");
        parser.preserve_unicode = true;
        assert!(parser.preserve_unicode);
    }

    #[test]
    fn test_current_peek() {
        let parser = Parser::new("abc");
        assert_eq!(parser.current(), Some(b'a'));
        assert_eq!(parser.peek(1), Some(b'b'));
        assert_eq!(parser.peek(2), Some(b'c'));
    }

    #[test]
    fn test_advance() {
        let mut parser = Parser::new("abc");
        assert_eq!(parser.current(), Some(b'a'));
        parser.advance();
        assert_eq!(parser.current(), Some(b'b'));
        assert_eq!(parser.pos(), 1);
    }

    #[test]
    fn test_simple_parse() {
        let mut parser = Parser::new(r#"{"key": "value"}"#);
        parser.parse().unwrap();
        let result = parser.into_result();
        assert!(result.contains("key") && result.contains("value"));
    }

    #[test]
    fn test_extract_markdown() {
        let mut parser = Parser::new(r#"```json{"test": true}```"#);
        parser.extract_markdown_json();
        parser.parse().unwrap();
        let result = parser.into_result();
        // Should successfully extract and parse the JSON from markdown
        assert!(result.contains(r#""test""#) && result.contains("true"));
    }
}
