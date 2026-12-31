//! The ONE located JSONC grammar: manifests, locks, and the publication
//! rewrites all parse through this module.
//!
//! The law this module implements: the manifest and lock files are
//! **JSONC** — `//` line comments, `/* */` block comments (the first
//! `*/` closes; no nesting), and trailing commas after a member/value
//! only are legal. Comments and commas are parsed, never replaced or
//! shifted, so every node and member carries its byte span in the
//! ORIGINAL text and every diagnostic computes its 1-based line and
//! column over those untouched bytes.
//!
//! Duplicate keys in any object are refused at the second key's span:
//! `duplicate key \`{key}\` in {json-path}`. The json-path is the
//! document path used by the value laws (`deps`, `deps.gen`,
//! `host.providers[0]`, `style`, …); the root object is named by its
//! caller (`manifest`, `rut.lock`).
//!
//! The tree is deliberately small: [`JNode`] carries [`JKind`] plus a
//! byte [`Range`], and each object member is a [`JMember`] with its
//! decoded key, key span, value, and full member span (key opening
//! quote through value end, excluding separator commas). The rewrites
//! replace a member's value span and remove a member by its span —
//! there is no second scanner.

use std::collections::BTreeSet;
use std::ops::Range;

/// One JSONC syntax/duplicate failure: a byte offset into the original
/// text plus the diagnostic message.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct JsoncError {
    pub offset: usize,
    pub message: String,
}

/// A located JSON value.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct JNode {
    pub kind: JKind,
    pub span: Range<usize>,
}

/// The JSON value kinds: strings are decoded, numbers keep their exact
/// source spelling (so `1.0` stays `1.0` and integer checks stay exact).
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum JKind {
    Null,
    Bool(bool),
    Number(String),
    String(String),
    Array(Vec<JNode>),
    Object(Vec<JMember>),
}

/// One located object member.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct JMember {
    pub key: String,
    #[allow(dead_code)] // the located key span is part of the grammar's span contract
    pub key_span: Range<usize>,
    pub value: JNode,
    pub span: Range<usize>,
}

impl JNode {
    pub(crate) fn as_object(&self) -> Option<&[JMember]> {
        match &self.kind {
            JKind::Object(members) => Some(members),
            _ => None,
        }
    }

    pub(crate) fn as_array(&self) -> Option<&[JNode]> {
        match &self.kind {
            JKind::Array(items) => Some(items),
            _ => None,
        }
    }

    pub(crate) fn as_str(&self) -> Option<&str> {
        match &self.kind {
            JKind::String(s) => Some(s),
            _ => None,
        }
    }

    pub(crate) fn as_bool(&self) -> Option<bool> {
        match &self.kind {
            JKind::Bool(b) => Some(*b),
            _ => None,
        }
    }

    pub(crate) fn as_u64(&self) -> Option<u64> {
        match &self.kind {
            JKind::Number(raw) if raw.bytes().all(|b| b.is_ascii_digit()) => raw.parse().ok(),
            _ => None,
        }
    }

    /// The uniquely-keyed member of an object (duplicates never reach
    /// the tree — the parser refuses them).
    pub(crate) fn member(&self, key: &str) -> Option<&JMember> {
        self.as_object()?.iter().find(|m| m.key == key)
    }

    /// The value as compact JSON text — the "found X" spelling the value
    /// laws use (serde_json's `Value::to_string` shape).
    pub(crate) fn raw(&self) -> String {
        let mut out = String::new();
        self.write_raw(&mut out);
        out
    }

    fn write_raw(&self, out: &mut String) {
        match &self.kind {
            JKind::Null => out.push_str("null"),
            JKind::Bool(true) => out.push_str("true"),
            JKind::Bool(false) => out.push_str("false"),
            JKind::Number(raw) => out.push_str(raw),
            JKind::String(s) => {
                out.push_str(&serde_json::to_string(s).expect("a JSON string serializes"))
            }
            JKind::Array(items) => {
                out.push('[');
                for (i, item) in items.iter().enumerate() {
                    if i > 0 {
                        out.push(',');
                    }
                    item.write_raw(out);
                }
                out.push(']');
            }
            JKind::Object(members) => {
                out.push('{');
                for (i, member) in members.iter().enumerate() {
                    if i > 0 {
                        out.push(',');
                    }
                    out.push_str(
                        &serde_json::to_string(&member.key).expect("a JSON string serializes"),
                    );
                    out.push(':');
                    member.value.write_raw(out);
                }
                out.push('}');
            }
        }
    }
}

/// Parse one JSONC document. `root_path` names the root object in a
/// duplicate-key message; nested paths are dotted/indexed from it.
pub(crate) fn parse(text: &str, root_path: &str) -> Result<JNode, JsoncError> {
    let mut parser = Parser {
        text,
        bytes: text.as_bytes(),
        pos: 0,
        root_path,
    };
    parser.skip_ws_comments()?;
    let node = parser.parse_value("")?;
    parser.skip_ws_comments()?;
    if parser.pos < parser.bytes.len() {
        return Err(JsoncError {
            offset: parser.pos,
            message: "trailing characters".into(),
        });
    }
    Ok(node)
}

/// The 1-based line and column of a byte offset in the ORIGINAL text.
pub(crate) fn line_col(text: &str, offset: usize) -> (usize, usize) {
    let offset = offset.min(text.len());
    let before = &text.as_bytes()[..offset];
    let mut line = 1usize;
    let mut line_start = 0usize;
    for (i, b) in before.iter().enumerate() {
        if *b == b'\n' {
            line += 1;
            line_start = i + 1;
        }
    }
    (line, offset - line_start + 1)
}

/// One display for a located diagnostic: `path:line:column: message` when every
/// location is present, `line:column: message` for unnamed in-memory parses,
/// and `path: message` for named path-targeted value laws.
pub(crate) fn render_diagnostic(
    path: Option<&str>,
    line: Option<usize>,
    column: Option<usize>,
    message: &str,
) -> String {
    match (path, line, column) {
        (Some(path), Some(line), Some(column)) => format!("{path}:{line}:{column}: {message}"),
        (None, Some(line), Some(column)) => format!("{line}:{column}: {message}"),
        (Some(path), _, _) => format!("{path}: {message}"),
        (None, _, _) => message.to_string(),
    }
}

struct Parser<'a> {
    text: &'a str,
    bytes: &'a [u8],
    pos: usize,
    root_path: &'a str,
}

impl<'a> Parser<'a> {
    fn skip_ws_comments(&mut self) -> Result<(), JsoncError> {
        loop {
            while self.pos < self.bytes.len()
                && matches!(self.bytes[self.pos], b' ' | b'\t' | b'\r' | b'\n')
            {
                self.pos += 1;
            }
            if self.bytes[self.pos..].starts_with(b"//") {
                self.pos += 2;
                while self.pos < self.bytes.len() && self.bytes[self.pos] != b'\n' {
                    self.pos += 1;
                }
                continue;
            }
            if self.bytes[self.pos..].starts_with(b"/*") {
                let start = self.pos;
                self.pos += 2;
                loop {
                    if self.pos + 1 >= self.bytes.len() {
                        return Err(JsoncError {
                            offset: start,
                            message: "unterminated block comment".into(),
                        });
                    }
                    if self.bytes[self.pos] == b'*' && self.bytes[self.pos + 1] == b'/' {
                        self.pos += 2;
                        break;
                    }
                    self.pos += 1;
                }
                continue;
            }
            break;
        }
        Ok(())
    }

    fn parse_value(&mut self, path: &str) -> Result<JNode, JsoncError> {
        self.skip_ws_comments()?;
        let start = self.pos;
        if start >= self.bytes.len() {
            return Err(JsoncError {
                offset: start,
                message: "EOF while parsing a value".into(),
            });
        }
        match self.bytes[start] {
            b'{' => self.parse_object(path),
            b'[' => self.parse_array(path),
            b'"' => {
                let s = self.parse_string()?;
                Ok(JNode {
                    kind: JKind::String(s),
                    span: start..self.pos,
                })
            }
            b't' => self.parse_literal("true", JKind::Bool(true)),
            b'f' => self.parse_literal("false", JKind::Bool(false)),
            b'n' => self.parse_literal("null", JKind::Null),
            b'-' | b'0'..=b'9' => self.parse_number(),
            _ => Err(JsoncError {
                offset: start,
                message: "expected value".into(),
            }),
        }
    }

    fn parse_literal(&mut self, word: &str, kind: JKind) -> Result<JNode, JsoncError> {
        let start = self.pos;
        if !self.bytes[start..].starts_with(word.as_bytes()) {
            return Err(JsoncError {
                offset: start,
                message: "expected value".into(),
            });
        }
        self.pos += word.len();
        Ok(JNode {
            kind,
            span: start..self.pos,
        })
    }

    fn parse_object(&mut self, path: &str) -> Result<JNode, JsoncError> {
        let start = self.pos;
        self.pos += 1;
        let mut members: Vec<JMember> = Vec::new();
        let mut seen: BTreeSet<String> = BTreeSet::new();
        self.skip_ws_comments()?;
        if self.pos >= self.bytes.len() {
            return Err(JsoncError {
                offset: self.pos,
                message: "EOF while parsing an object".into(),
            });
        }
        if self.bytes[self.pos] == b'}' {
            self.pos += 1;
            return Ok(JNode {
                kind: JKind::Object(members),
                span: start..self.pos,
            });
        }
        loop {
            self.skip_ws_comments()?;
            if self.pos >= self.bytes.len() {
                return Err(JsoncError {
                    offset: self.pos,
                    message: "EOF while parsing an object".into(),
                });
            }
            if self.bytes[self.pos] != b'"' {
                return Err(JsoncError {
                    offset: self.pos,
                    message: "expected object key".into(),
                });
            }
            let key_start = self.pos;
            let key = self.parse_string()?;
            let key_span = key_start..self.pos;
            if !seen.insert(key.clone()) {
                let where_ = if path.is_empty() {
                    self.root_path
                } else {
                    path
                };
                return Err(JsoncError {
                    offset: key_span.start,
                    message: format!("duplicate key `{key}` in {where_}"),
                });
            }
            self.skip_ws_comments()?;
            if self.pos >= self.bytes.len() {
                return Err(JsoncError {
                    offset: self.pos,
                    message: "EOF while parsing an object".into(),
                });
            }
            if self.bytes[self.pos] != b':' {
                return Err(JsoncError {
                    offset: self.pos,
                    message: "expected `:`".into(),
                });
            }
            self.pos += 1;
            let child_path = if path.is_empty() {
                key.clone()
            } else {
                format!("{path}.{key}")
            };
            let value = self.parse_value(&child_path)?;
            let member_span = key_start..self.pos;
            members.push(JMember {
                key,
                key_span,
                value,
                span: member_span,
            });
            self.skip_ws_comments()?;
            if self.pos >= self.bytes.len() {
                return Err(JsoncError {
                    offset: self.pos,
                    message: "EOF while parsing an object".into(),
                });
            }
            match self.bytes[self.pos] {
                b',' => {
                    self.pos += 1;
                    self.skip_ws_comments()?;
                    if self.pos >= self.bytes.len() {
                        return Err(JsoncError {
                            offset: self.pos,
                            message: "EOF while parsing an object".into(),
                        });
                    }
                    if self.bytes[self.pos] == b'}' {
                        self.pos += 1;
                        break;
                    }
                }
                b'}' => {
                    self.pos += 1;
                    break;
                }
                _ => {
                    return Err(JsoncError {
                        offset: self.pos,
                        message: "expected `,` or `}`".into(),
                    });
                }
            }
        }
        Ok(JNode {
            kind: JKind::Object(members),
            span: start..self.pos,
        })
    }

    fn parse_array(&mut self, path: &str) -> Result<JNode, JsoncError> {
        let start = self.pos;
        self.pos += 1;
        let mut items: Vec<JNode> = Vec::new();
        self.skip_ws_comments()?;
        if self.pos >= self.bytes.len() {
            return Err(JsoncError {
                offset: self.pos,
                message: "EOF while parsing an array".into(),
            });
        }
        if self.bytes[self.pos] == b']' {
            self.pos += 1;
            return Ok(JNode {
                kind: JKind::Array(items),
                span: start..self.pos,
            });
        }
        loop {
            let child_path = if path.is_empty() {
                format!("[{}]", items.len())
            } else {
                format!("{path}[{}]", items.len())
            };
            items.push(self.parse_value(&child_path)?);
            self.skip_ws_comments()?;
            if self.pos >= self.bytes.len() {
                return Err(JsoncError {
                    offset: self.pos,
                    message: "EOF while parsing an array".into(),
                });
            }
            match self.bytes[self.pos] {
                b',' => {
                    self.pos += 1;
                    self.skip_ws_comments()?;
                    if self.pos >= self.bytes.len() {
                        return Err(JsoncError {
                            offset: self.pos,
                            message: "EOF while parsing an array".into(),
                        });
                    }
                    if self.bytes[self.pos] == b']' {
                        self.pos += 1;
                        break;
                    }
                }
                b']' => {
                    self.pos += 1;
                    break;
                }
                _ => {
                    return Err(JsoncError {
                        offset: self.pos,
                        message: "expected `,` or `]`".into(),
                    });
                }
            }
        }
        Ok(JNode {
            kind: JKind::Array(items),
            span: start..self.pos,
        })
    }

    fn parse_string(&mut self) -> Result<String, JsoncError> {
        let start = self.pos;
        self.pos += 1;
        let mut out = String::new();
        loop {
            if self.pos >= self.bytes.len() {
                return Err(JsoncError {
                    offset: start,
                    message: "unterminated string".into(),
                });
            }
            let b = self.bytes[self.pos];
            match b {
                b'"' => {
                    self.pos += 1;
                    return Ok(out);
                }
                b'\\' => {
                    let esc = self.pos;
                    self.pos += 1;
                    if self.pos >= self.bytes.len() {
                        return Err(JsoncError {
                            offset: start,
                            message: "unterminated string".into(),
                        });
                    }
                    match self.bytes[self.pos] {
                        b'"' => {
                            out.push('"');
                            self.pos += 1;
                        }
                        b'\\' => {
                            out.push('\\');
                            self.pos += 1;
                        }
                        b'/' => {
                            out.push('/');
                            self.pos += 1;
                        }
                        b'b' => {
                            out.push('\u{0008}');
                            self.pos += 1;
                        }
                        b'f' => {
                            out.push('\u{000C}');
                            self.pos += 1;
                        }
                        b'n' => {
                            out.push('\n');
                            self.pos += 1;
                        }
                        b'r' => {
                            out.push('\r');
                            self.pos += 1;
                        }
                        b't' => {
                            out.push('\t');
                            self.pos += 1;
                        }
                        b'u' => {
                            self.pos += 1;
                            let hi = self.parse_hex4(esc)?;
                            let code = if (0xD800..=0xDBFF).contains(&hi) {
                                if self.bytes[self.pos..].starts_with(b"\\u") {
                                    self.pos += 2;
                                    let lo = self.parse_hex4(esc)?;
                                    if !(0xDC00..=0xDFFF).contains(&lo) {
                                        return Err(JsoncError {
                                            offset: esc,
                                            message: "invalid unicode escape".into(),
                                        });
                                    }
                                    0x10000 + (((hi as u32 - 0xD800) << 10) | (lo as u32 - 0xDC00))
                                } else {
                                    return Err(JsoncError {
                                        offset: esc,
                                        message: "invalid unicode escape".into(),
                                    });
                                }
                            } else if (0xDC00..=0xDFFF).contains(&hi) {
                                return Err(JsoncError {
                                    offset: esc,
                                    message: "invalid unicode escape".into(),
                                });
                            } else {
                                hi as u32
                            };
                            let Some(ch) = char::from_u32(code) else {
                                return Err(JsoncError {
                                    offset: esc,
                                    message: "invalid unicode escape".into(),
                                });
                            };
                            out.push(ch);
                        }
                        _ => {
                            return Err(JsoncError {
                                offset: esc,
                                message: "invalid escape".into(),
                            });
                        }
                    }
                }
                0x00..=0x1F => {
                    return Err(JsoncError {
                        offset: self.pos,
                        message: "control character in string".into(),
                    });
                }
                _ if b < 0x80 => {
                    out.push(b as char);
                    self.pos += 1;
                }
                _ => {
                    let ch = self.text[self.pos..]
                        .chars()
                        .next()
                        .expect("a non-ASCII byte starts a UTF-8 character");
                    out.push(ch);
                    self.pos += ch.len_utf8();
                }
            }
        }
    }

    fn parse_hex4(&mut self, esc: usize) -> Result<u16, JsoncError> {
        if self.pos + 4 > self.bytes.len() {
            return Err(JsoncError {
                offset: esc,
                message: "invalid unicode escape".into(),
            });
        }
        let mut value = 0u16;
        for i in 0..4 {
            let b = self.bytes[self.pos + i];
            let digit = match b {
                b'0'..=b'9' => b - b'0',
                b'a'..=b'f' => b - b'a' + 10,
                b'A'..=b'F' => b - b'A' + 10,
                _ => {
                    return Err(JsoncError {
                        offset: esc,
                        message: "invalid unicode escape".into(),
                    });
                }
            };
            value = (value << 4) | digit as u16;
        }
        self.pos += 4;
        Ok(value)
    }

    fn parse_number(&mut self) -> Result<JNode, JsoncError> {
        let start = self.pos;
        if self.bytes[self.pos] == b'-' {
            self.pos += 1;
            if self.pos >= self.bytes.len() {
                return Err(JsoncError {
                    offset: start,
                    message: "invalid number".into(),
                });
            }
        }
        match self.bytes[self.pos] {
            b'0' => {
                self.pos += 1;
                if self.pos < self.bytes.len() && self.bytes[self.pos].is_ascii_digit() {
                    return Err(JsoncError {
                        offset: start,
                        message: "invalid number".into(),
                    });
                }
            }
            b'1'..=b'9' => {
                self.pos += 1;
                while self.pos < self.bytes.len() && self.bytes[self.pos].is_ascii_digit() {
                    self.pos += 1;
                }
            }
            _ => {
                return Err(JsoncError {
                    offset: start,
                    message: "invalid number".into(),
                });
            }
        }
        if self.pos < self.bytes.len() && self.bytes[self.pos] == b'.' {
            self.pos += 1;
            if self.pos >= self.bytes.len() || !self.bytes[self.pos].is_ascii_digit() {
                return Err(JsoncError {
                    offset: start,
                    message: "invalid number".into(),
                });
            }
            while self.pos < self.bytes.len() && self.bytes[self.pos].is_ascii_digit() {
                self.pos += 1;
            }
        }
        if self.pos < self.bytes.len() && matches!(self.bytes[self.pos], b'e' | b'E') {
            self.pos += 1;
            if self.pos < self.bytes.len() && matches!(self.bytes[self.pos], b'+' | b'-') {
                self.pos += 1;
            }
            if self.pos >= self.bytes.len() || !self.bytes[self.pos].is_ascii_digit() {
                return Err(JsoncError {
                    offset: start,
                    message: "invalid number".into(),
                });
            }
            while self.pos < self.bytes.len() && self.bytes[self.pos].is_ascii_digit() {
                self.pos += 1;
            }
        }
        Ok(JNode {
            kind: JKind::Number(self.text[start..self.pos].to_string()),
            span: start..self.pos,
        })
    }
}
