//! Shared token-recognition lexemes and their private predicates: the
//! comment/char/ident/number/suffix/punctuation scanners on `Lexer`.

use super::super::source::{count_line_breaks, is_line_break_byte, offset_u32};
use super::super::token::{Comment, Tok, Token};
use super::ops::{Suffix, OPS_DFA, SUFFIX_DFA};
use super::Lexer;

impl<'a> Lexer<'a> {
    // ---- root token lexemes ----

    /// If a `//` or `/*` comment head is at the cursor, consume the
    /// comment under the caller's level policy and return true.
    pub(super) fn scan_comment_at(&mut self, level0: bool) -> bool {
        let mut buf = [0u8; 2];
        let n = self.peek_n(&mut buf);
        if n == 2 && buf[0] == b'/' && (buf[1] == b'/' || buf[1] == b'*') {
            self.scan_comment(level0);
            true
        } else {
            false
        }
    }

    /// Skip one comment directly with the cursor. At level 0 a block
    /// comment stops BEFORE its first raw line break (the owning
    /// literal's line-break transition does the rest); all other
    /// comments consume their full extent, updating the raw line table.
    pub(super) fn scan_comment(&mut self, level0: bool) {
        let lo = self.pos();
        let mut buf = [0u8; 2];
        let n = self.peek_n(&mut buf);
        debug_assert!(
            n == 2 && buf[0] == b'/' && (buf[1] == b'/' || buf[1] == b'*'),
            "scan_comment requires `//` or `/*` at byte {lo}"
        );
        if buf[1] == b'/' {
            self.skip_inline(2);
            while !self.is_eof() && !self.at_line_break() {
                let _ = self.skip();
            }
            let hi = self.pos();
            self.note_comment(lo, hi, true);
            return;
        }
        self.skip_inline(2);
        let mut closed = false;
        loop {
            if self.is_eof() {
                break;
            }
            if self.at_line_break() {
                if level0 {
                    let hi = self.pos();
                    let span = self.span(lo, hi);
                    self.err(span, "unterminated block comment");
                    self.note_comment(lo, hi, false);
                    return;
                }
                let _ = self.skip();
                continue;
            }
            let b = self.peek().expect("not at end");
            if b == b'*' {
                let mut probe = [0u8; 2];
                let got = self.peek_n(&mut probe);
                if got == 2 && probe[1] == b'/' {
                    self.skip_inline(2);
                    closed = true;
                    break;
                }
            }
            let _ = self.skip();
        }
        if !closed {
            let hi = self.pos();
            let span = self.span(lo, hi);
            self.err(span, "unterminated block comment");
        }
        let hi = self.pos();
        self.note_comment(lo, hi, false);
    }

    fn note_comment(&mut self, lo: usize, raw_hi: usize, line: bool) {
        let raw = self.slice(lo..raw_hi);
        let marker = raw.as_bytes();
        if line {
            debug_assert!(
                marker.len() >= 2 && marker[0] == b'/' && marker[1] == b'/',
                "a line comment span starts at `//`"
            );
            debug_assert!(
                !marker.iter().any(|&b| is_line_break_byte(b)),
                "a line comment span excludes its raw line break"
            );
        } else {
            debug_assert!(
                marker.len() >= 2 && marker[0] == b'/' && marker[1] == b'*',
                "a block comment span starts at `/*`"
            );
        }
        let hi = if line {
            let mut end = marker.len();
            while end > 0 && matches!(marker[end - 1], b' ' | b'\t') {
                end -= 1;
            }
            debug_assert!(end >= 2, "line-comment trimming never eats the `//` marker");
            lo + end
        } else {
            raw_hi
        };
        let whole = self.slice(lo..hi);
        if line {
            debug_assert!(
                !matches!(whole.as_bytes().last(), Some(b' ' | b'\t')),
                "a line comment span trims its trailing ASCII space/tab"
            );
        }
        let span = self.span(lo, hi);
        let tail = &self.src.as_bytes()[hi..];
        let next = tail.iter().position(|&b| !is_ascii_code_gap_byte(b));
        let (next_code, nl_after) = match next {
            Some(i) => {
                let at = hi + i;
                (offset_u32(at), count_line_breaks(&self.src[hi..at]))
            }
            None => (u32::MAX, 0),
        };
        let attachable = line && {
            let line_idx = self.line_starts.partition_point(|&p| p as usize <= lo);
            debug_assert!(line_idx > 0, "line table anchors at byte 0");
            let line_start = self.line_starts[line_idx - 1] as usize;
            debug_assert!(
                self.src.is_char_boundary(line_start),
                "a line start is a char boundary"
            );
            // one leading BOM is skipped trivia at scan start; ignore it
            // when asking whether the first line's comment starts its line
            let prefix_start =
                if line_start == 0 && matches!(self.src.as_bytes(), [0xEF, 0xBB, 0xBF, ..]) {
                    debug_assert!(lo >= 3, "a comment follows the skipped leading BOM");
                    3
                } else {
                    line_start
                };
            debug_assert!(
                prefix_start <= lo,
                "a comment never precedes its own line start"
            );
            let prefix = &self.src.as_bytes()[prefix_start..lo];
            debug_assert!(
                self.src.is_char_boundary(lo),
                "a comment starts on a char boundary"
            );
            prefix.iter().all(|&b| b == b' ' || b == b'\t')
        };
        if let Some(prev) = self.comments.last() {
            debug_assert!(
                prev.span.hi <= span.lo,
                "comments are ordered and non-overlapping"
            );
        }
        self.comments.push(Comment {
            span,
            next_code,
            nl_after,
            attachable,
        });
    }

    pub(super) fn scan_ident(&mut self) -> &'a str {
        let start = self.pos();
        let first = self.peek_char().expect("identifier start is in source");
        debug_assert!(
            is_ident_start_char(first),
            "scan_ident requires an identifier-start character"
        );
        let _ = self.skip();
        while let Some(c) = self.peek_char() {
            if !is_ident_continue_char(c) {
                break;
            }
            let _ = self.skip();
        }
        let hi = self.pos();
        let word = self.slice(start..hi);
        debug_assert!(!word.is_empty(), "an identifier scan always consumes bytes");
        debug_assert!(
            word.chars().next().is_some_and(is_ident_start_char)
                && word.chars().skip(1).all(is_ident_continue_char),
            "an identifier scan yields one identifier word"
        );
        word
    }

    pub(super) fn scan_number(&mut self, lo: usize) -> Tok {
        debug_assert!(
            matches!(self.peek(), Some(b'0'..=b'9')),
            "scan_number requires a leading decimal digit"
        );
        let mut is_float = false;
        let mut head = [0u8; 2];
        let head_n = self.peek_n(&mut head);
        if head_n == 2
            && head[0] == b'0'
            && matches!(head[1], b'x' | b'X' | b'b' | b'B' | b'o' | b'O')
        {
            let radix = match head[1] {
                b'x' | b'X' => 16,
                b'o' | b'O' => 8,
                _ => 2,
            };
            self.skip_inline(2);
            let start = self.pos();
            let valid = |b: u8| match radix {
                16 => b.is_ascii_hexdigit(),
                8 => (b'0'..=b'7').contains(&b),
                _ => b == b'0' || b == b'1',
            };
            let mut invalid_digit = None;
            let mut valid_end = start;
            while !self.is_eof() {
                let b = self.peek().expect("not at end");
                if valid(b) || b == b'_' {
                    self.skip_inline(1);
                    if invalid_digit.is_none() {
                        valid_end = self.pos();
                    }
                } else if b.is_ascii_digit() {
                    if invalid_digit.is_none() {
                        invalid_digit = Some(b);
                    }
                    self.skip_inline(1);
                } else {
                    break;
                }
            }
            let hi = self.pos();
            let mut primary_diag = false;
            let value = if let Some(digit) = invalid_digit {
                let shown = char::from(digit);
                let span = self.span(lo, hi);
                self.err_with(span, || {
                    format!("invalid digit `{shown}` for base {radix} literal")
                });
                primary_diag = true;
                0
            } else {
                let digits_src = self.slice(start..valid_end);
                let empty = digits_src.as_bytes().iter().all(|&b| b == b'_');
                if empty {
                    let span = self.span(lo, hi);
                    self.err(span, "missing digits after base prefix");
                    primary_diag = true;
                    0
                } else {
                    let parsed = if digits_src.as_bytes().contains(&b'_') {
                        let digits = strip_underscores(digits_src);
                        u64::from_str_radix(&digits, radix)
                    } else {
                        u64::from_str_radix(digits_src, radix)
                    };
                    match parsed {
                        Ok(v) => v,
                        Err(_) => {
                            let span = self.span(lo, hi);
                            self.err(span, "integer literal out of range");
                            primary_diag = true;
                            0
                        }
                    }
                }
            };
            return self.finish_number(lo, SuffixClass::Int, value, primary_diag);
        }
        // decimal
        while !self.is_eof() {
            let b = self.peek().expect("not at end");
            if !(b.is_ascii_digit() || b == b'_') {
                break;
            }
            self.skip_inline(1);
        }
        let mut dot = [0u8; 2];
        let dot_n = self.peek_n(&mut dot);
        if dot_n == 2 && dot[0] == b'.' && dot[1].is_ascii_digit() {
            is_float = true;
            self.skip_inline(1);
            while !self.is_eof() {
                let b = self.peek().expect("not at end");
                if !(b.is_ascii_digit() || b == b'_') {
                    break;
                }
                self.skip_inline(1);
            }
        }
        let exp = {
            let mut buf = [0u8; 3];
            let n = self.peek_n(&mut buf);
            let starts_exp = n >= 1 && matches!(buf[0], b'e' | b'E');
            let digit_after = n >= 2 && buf[1].is_ascii_digit();
            let signed_digit_after =
                n >= 3 && matches!(buf[1], b'+' | b'-') && buf[2].is_ascii_digit();
            starts_exp && (digit_after || signed_digit_after)
        };
        if exp {
            is_float = true;
            self.skip_inline(1);
            if matches!(self.peek(), Some(b'+' | b'-')) {
                self.skip_inline(1);
            }
            while !self.is_eof() {
                let b = self.peek().expect("not at end");
                if !(b.is_ascii_digit() || b == b'_') {
                    break;
                }
                self.skip_inline(1);
            }
        }
        let hi = self.pos();
        let text = self.slice(lo..hi);
        let has_underscore = text.as_bytes().contains(&b'_');
        if is_float {
            let f: f64 = if has_underscore {
                let raw = strip_underscores(text);
                match raw.parse() {
                    Ok(v) => v,
                    Err(_) => unreachable!("validated decimal float literal parses: {raw:?}"),
                }
            } else {
                match text.parse() {
                    Ok(v) => v,
                    Err(_) => unreachable!("validated decimal float literal parses: {text:?}"),
                }
            };
            self.finish_number(lo, SuffixClass::Float, f.to_bits(), false)
        } else {
            let parsed = if has_underscore {
                let raw = strip_underscores(text);
                raw.parse::<u64>()
            } else {
                text.parse::<u64>()
            };
            let mut primary_diag = false;
            let v = match parsed {
                Ok(v) => v,
                Err(_) => {
                    let span = self.span(lo, hi);
                    self.err(span, "integer literal out of range");
                    primary_diag = true;
                    0
                }
            };
            self.finish_number(lo, SuffixClass::Int, v, primary_diag)
        }
    }

    /// Scan one numeric literal and return its spanned token.
    pub(super) fn number_token(&mut self, lo: usize) -> Token {
        let tok = self.scan_number(lo);
        let span = self.span(lo, self.pos());
        Token { tok, span }
    }

    /// Complete one numeric literal: scan its class suffix, reject an
    /// adjacent ASCII suffix-boundary byte when no suffix matched, and
    /// build the token with the same `sfx.is_none()` rule for int,
    /// radix, and float literals. When the numeric body already emitted
    /// its primary row (`invalid digit`, `missing digits after base
    /// prefix`, or `integer literal out of range`) the suffix-boundary
    /// row is suppressed so one malformed literal draws one row.
    fn finish_number(
        &mut self,
        lo: usize,
        class: SuffixClass,
        value: u64,
        primary_diag: bool,
    ) -> Tok {
        let suffix = self.scan_suffix(class);
        self.reject_invalid_suffix(lo, suffix.is_none() && !primary_diag);
        match (class, suffix) {
            (SuffixClass::Int, Some(Suffix::Int(sfx))) => Tok::Int(value, Some(sfx)),
            (SuffixClass::Int, None) => Tok::Int(value, None),
            (SuffixClass::Float, Some(Suffix::Float(sfx))) => Tok::Float(value, Some(sfx)),
            (SuffixClass::Float, None) => Tok::Float(value, None),
            (SuffixClass::Int, Some(Suffix::Float(_)))
            | (SuffixClass::Float, Some(Suffix::Int(_))) => {
                unreachable!("a numeric literal scans only its class's suffixes")
            }
        }
    }

    fn reject_invalid_suffix(&mut self, lo: usize, no_suffix: bool) {
        if no_suffix
            && self
                .src
                .as_bytes()
                .get(self.pos())
                .is_some_and(|&b| is_suffix_boundary_byte(b))
        {
            let hi = self.pos();
            let span = self.span(lo, hi);
            self.err(span, "invalid numeric suffix");
        }
    }

    /// Suffix DFA scan; the ASCII boundary check keeps a suffix from
    /// swallowing a longer word (`10uint8x` is an invalid suffix).
    fn scan_suffix(&mut self, class: SuffixClass) -> Option<Suffix> {
        let start = self.pos();
        let mut buf = [0u8; 7];
        let n = self.peek_n(&mut buf);
        let (suffix, len) = match SUFFIX_DFA.longest_match(&buf[..n]) {
            Some((suffix, len)) => (suffix, len),
            None => return None,
        };
        let allowed = matches!(
            (class, *suffix),
            (SuffixClass::Int, Suffix::Int(_)) | (SuffixClass::Float, Suffix::Float(_))
        );
        if !allowed {
            return None;
        }
        debug_assert!(
            start + len <= self.src.len(),
            "a matched suffix fits inside the source"
        );
        if self
            .src
            .as_bytes()
            .get(start + len)
            .is_some_and(|&b| is_suffix_boundary_byte(b))
        {
            return None;
        }
        self.skip_inline(len);
        Some(*suffix)
    }

    /// Punctuation/operator scan over the compile-time op DFA.
    pub(super) fn scan_punct(&mut self, lo: usize) -> Option<Tok> {
        let mut buf = [0u8; 3];
        let n = self.peek_n(&mut buf);
        match OPS_DFA.longest_match(&buf[..n]) {
            Some((tok, len)) => {
                self.skip_inline(len);
                Some(tok.clone())
            }
            None => {
                let c = self.skip();
                debug_assert!(c != '\n' && c != '\r', "punct scan sees non-line-break");
                let hi = self.pos();
                let span = self.span(lo, hi);
                self.err_with(span, || {
                    format!("unexpected character `{}`", render_char(c))
                });
                None
            }
        }
    }
    /// Scan one punctuation/operator token and return its spanned token.
    pub(super) fn punct_token(&mut self, lo: usize) -> Option<Token> {
        let tok = self.scan_punct(lo)?;
        let span = self.span(lo, self.pos());
        Some(Token { tok, span })
    }
}

/// Strip `_` digit separators into an owned copy; only the rare
/// underscore spelling takes this allocation path.
fn strip_underscores(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for &b in s.as_bytes() {
        if b != b'_' {
            out.push(b as char);
        }
    }
    out
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum SuffixClass {
    Int,
    Float,
}

/// The ASCII layout bytes that may sit between a comment and the next
/// code byte (or before a line comment on its line): space, tab, and
/// the two raw line-break bytes. Every other byte — including controls
/// and non-ASCII whitespace like NBSP/U+3000 — is code.
fn is_ascii_code_gap_byte(b: u8) -> bool {
    matches!(b, b' ' | b'\t' | b'\n' | b'\r')
}

/// The ASCII byte class that continues a word after a numeric suffix or
/// literal head: suffix matching stops (and an unmatched head is refused)
/// before any ASCII alphanumeric, `_`, or `$`; non-ASCII scalars are not
/// part of this boundary.
fn is_suffix_boundary_byte(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_' || b == b'$'
}

pub(super) fn is_ident_start_char(c: char) -> bool {
    c == '_' || c == '$' || unicode_ident::is_xid_start(c)
}

fn is_ident_continue_char(c: char) -> bool {
    is_ident_start_char(c) || unicode_ident::is_xid_continue(c)
}

/// The one ordinary-word token mapping used by Root and Interpolation:
/// boolean literals or a span-only `Ident`.
pub(super) fn word_token(word: &str) -> Tok {
    match word {
        "true" => Tok::Bool(true),
        "false" => Tok::Bool(false),
        _ => Tok::Ident,
    }
}

/// is `s` exactly ONE lexer identifier? The character predicate is the
/// lexer's own (`is_ident_start_char`/`is_ident_continue_char`: Unicode
/// XID_Start/XID_Continue plus `_` and `$`) — `$` is an ordinary
/// identifier character, and an empty string is no ident. The rename
/// lane's name gate; the parser's reserved table stays its own question.
pub fn is_ident(s: &str) -> bool {
    let mut chars = s.chars();
    match chars.next() {
        Some(first) => is_ident_start_char(first) && chars.all(is_ident_continue_char),
        None => false,
    }
}

/// Render a character for a single-line diagnostic: control characters
/// (and a U+FEFF BOM) become escaped spellings; printable text stays
/// itself.
pub(super) fn render_char(c: char) -> String {
    match c {
        '\n' => "\\n".to_string(),
        '\r' => "\\r".to_string(),
        '\t' => "\\t".to_string(),
        '\0' => "\\0".to_string(),
        '\\' => "\\\\".to_string(),
        c if c.is_control() || c == '\u{feff}' => format!("\\u{{{:x}}}", c as u32),
        c => c.to_string(),
    }
}
