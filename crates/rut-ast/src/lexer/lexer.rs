//! Lexer — mode-stack tokenizer. Two door shapes: [`lex_canonical`]
//! takes the source BY VALUE and returns it (or its normalized twin)
//! alongside the tokens — the caller cannot obtain spans indexing a
//! text it does not hold — and the `&str` doors (`lex`/`lex_collect`)
//! for tests and ad-hoc token streams. Handles `f"..."`
//! interpolation holes (fully lexed token streams, brace-balanced),
//! `r"..."` raw strings, hash-leveled multi-line raw and format strings
//! (`r#"..."#`, `f#"..."#` — the hash count is the multi-line opt-in
//! AND the quote-embedding level; level 0 stays newline-terminated),
//! maximal munch with a longest-match table, and the bracket depth
//! budget (C3 — exceeding it is a Diag, never a host crash).

use std::borrow::Cow;

use super::diag::{Diag, DIAG_MAX};
use super::span::{Span, MAX_DEPTH};
use super::token::{Comment, FPart, FStrTok, FloatSuffix, IntSuffix, Tok, Token};

/// Canonical-source normalization: one leading U+FEFF is stripped and
/// every `\r\n` pair and every lone `\r` becomes `\n`. The DIRTY-PATH
/// logic — `pub(in crate::lexer)` now: nobody outside the lexer subtree
/// can normalize-then-lex by hand, so spans always index text their
/// holder owns (the doors enforce it by signature: [`lex_canonical`]
/// returns the text, [`canonical`] never hands out tokens). Spans index
/// the canonical text, so every consumer that maps spans back to
/// positions (the LSP's line index, diag renderers) rides text that
/// went through THIS mapping. A second/mid-file U+FEFF is content and
/// lexes as an unexpected character.
pub(in crate::lexer) fn normalize(src: &str) -> String {
    canonical(src).into_owned()
}

/// The canonical text for `src` WITHOUT owning it: borrowed when the
/// source is already canonical (no `\r` and no leading U+FEFF — zero
/// copies), one `normalize`-shaped pass when dirty. The read-only door —
/// the LSP check lane builds its text rows from this; no tokens ever
/// come out, so nothing can pair spans with a foreign text.
pub fn canonical(src: &str) -> Cow<'_, str> {
    let has_bom = src.starts_with('\u{feff}');
    if !has_bom && !src.contains('\r') {
        Cow::Borrowed(src)
    } else {
        let stripped = src.strip_prefix('\u{feff}').unwrap_or(src);
        Cow::Owned(stripped.replace("\r\n", "\n").replace('\r', "\n"))
    }
}

/// The canonical ENTRY: takes OWNERSHIP of the source. A clean
/// (canonical, LF-only, BOM-free) input MOVES through unchanged — zero
/// copies — a dirty one rides the normalize pass (one leading U+FEFF
/// stripped, `\r\n` and lone `\r` to `\n`). Either way the tokens are
/// lexed over the text this returns, so the caller CANNOT obtain tokens
/// whose spans index a text it does not hold (the pair law at the leaf
/// layer).
pub fn lex_canonical(
    src: String,
    collect: bool,
) -> (
    String,
    Vec<Token>,
    Vec<Diag>,
    Vec<Comment>,
    Vec<u32>, /* line_starts */
) {
    let (text, toks, diags, comments, lines, _) = lex_canonical_overflow(src, collect);
    (text, toks, diags, comments, lines)
}

/// The parse lane's door: the same canonical lex beside the producer's
/// budget-overflow verdict (the public door stays the raw recorded rows).
pub(crate) fn lex_canonical_overflow(
    src: String,
    collect: bool,
) -> (
    String,
    Vec<Token>,
    Vec<Diag>,
    Vec<Comment>,
    Vec<u32>, /* line_starts */
    bool,     /* diag budget overflowed */
) {
    match canonical(&src) {
        Cow::Borrowed(_) => {
            // already canonical: the input IS the normalized text —
            // lex over it and move it out untouched
            let (toks, diags, comments, lines, overflow) = lex_normalized_overflow(&src, collect);
            (src, toks, diags, comments, lines, overflow)
        }
        Cow::Owned(normalized) => {
            let (toks, diags, comments, lines, overflow) =
                lex_normalized_overflow(&normalized, collect);
            (normalized, toks, diags, comments, lines, overflow)
        }
    }
}

/// The test door: lex `src` into ad-hoc tokens (normalized
/// internally). One door, one token vocabulary for every file —
/// every word an identifier token; the keyword tables are the
/// parser's.
pub fn lex(src: &str) -> (Vec<Token>, Vec<Diag>) {
    let (toks, diags, _) = lex_collect(src, false);
    (toks, diags)
}

/// The collecting twin of `lex`: when `collect` is set, every
/// main-scan comment lands in the side table (see [`super::token::Comment`])
/// — the skip the lexer performs anyway, promoted to data. The token
/// stream and diags are IDENTICAL to `lex`'s either way.
pub fn lex_collect(src: &str, collect: bool) -> (Vec<Token>, Vec<Diag>, Vec<Comment>) {
    let normalized = normalize(src);
    let (toks, diags, comments, _) = lex_normalized(&normalized, collect);
    (toks, diags, comments)
}

/// Lex ALREADY-normalized text — the path that normalizes once and
/// shares: [`lex_canonical`] (and through it rut-ast's parse lane —
/// `Doc::parse` owns the normalized text every span indexes) and any
/// consumer re-deriving the leaf layer over a text it already holds.
/// `lex`/`lex_collect` normalize internally; passing their output here
/// would only re-copy it.
///
/// The line starts ride the SAME byte scan (a `\n` consumed anywhere
/// records the line it opens) — the [`super::source::Source`]
/// constructor's fuel, never an extra pass.
pub fn lex_normalized(
    normalized: &str,
    collect: bool,
) -> (
    Vec<Token>,
    Vec<Diag>,
    Vec<Comment>,
    Vec<u32>, /* line_starts */
) {
    let (toks, diags, comments, lines, _) = lex_normalized_overflow(normalized, collect);
    (toks, diags, comments, lines)
}

/// The internal twin carrying the producer's budget-overflow flag.
pub(crate) fn lex_normalized_overflow(
    normalized: &str,
    collect: bool,
) -> (
    Vec<Token>,
    Vec<Diag>,
    Vec<Comment>,
    Vec<u32>, /* line_starts */
    bool,     /* diag budget overflowed */
) {
    let mut lx = Lexer::new(normalized, collect);
    lx.run();
    (
        lx.toks,
        lx.diags,
        lx.comments,
        lx.line_starts,
        lx.diag_overflow,
    )
}

/// The splice lane's window door ([`super::splice::splice_tokens`]):
/// lex a SLICE of a canonical-text document. Spans stay slice-relative —
/// the caller lifts them onto absolute positions. Canonical text has
/// its one leading BOM stripped at normalization, so a U+FEFF anywhere
/// in the text (window start included) is CONTENT and lexes as an
/// unexpected character, matching the cold lex of the whole document.
/// No line table — the splice's [`super::source::Source`] keeps its own.
pub(in crate::lexer) fn lex_window(
    window: &str,
    _doc_start: bool,
) -> (Vec<Token>, Vec<Diag>, Vec<Comment>) {
    let mut lx = Lexer::new(window, false);
    lx.run();
    (lx.toks, lx.diags, lx.comments)
}

struct Lexer<'a> {
    src: &'a [u8],
    pos: usize,
    pub toks: Vec<Token>,
    pub diags: Vec<Diag>,
    comments: Vec<Comment>,
    /// byte offset where each line starts — `0` first, then one entry
    /// per consumed `\n` (the text's own geometry, collected in this
    /// scan; [`super::source::Source`] consumes it)
    line_starts: Vec<u32>,
    collect: bool,
    depth: u32,
    depth_reported: bool,
    fstr_depth: u32,
    fstr_outer_lo: Option<usize>,
    fstr_stopped: bool,
    /// the per-file budget was hit and further unique rows were suppressed
    diag_overflow: bool,
}

impl<'a> Lexer<'a> {
    fn new(src: &'a str, collect: bool) -> Lexer<'a> {
        Lexer {
            src: src.as_bytes(),
            pos: 0,
            toks: Vec::new(),
            diags: Vec::new(),
            comments: Vec::new(),
            line_starts: vec![0],
            collect,
            depth: 0,
            depth_reported: false,
            fstr_depth: 0,
            fstr_outer_lo: None,
            fstr_stopped: false,
            diag_overflow: false,
        }
    }

    /// Record the line just opened: called AFTER advancing past a `\n`
    /// (`self.pos` is the byte the new line begins at). Every newline
    /// the scan consumes goes through this — strings, comments, holes
    /// included — so the table matches a cold recount exactly.
    fn note_line(&mut self) {
        self.line_starts.push(self.pos as u32);
    }

    fn span(&self, lo: usize) -> Span {
        Span::new(lo as u32, self.pos as u32)
    }

    fn peek(&self) -> u8 {
        *self.src.get(self.pos).unwrap_or(&0)
    }
    /// Look `off` bytes ahead of `pos` without consuming.
    fn peek_at(&self, off: usize) -> u8 {
        *self.src.get(self.pos + off).unwrap_or(&0)
    }
    fn peek2(&self) -> u8 {
        *self.src.get(self.pos + 1).unwrap_or(&0)
    }
    fn peek3(&self) -> u8 {
        *self.src.get(self.pos + 2).unwrap_or(&0)
    }
    fn at_end(&self) -> bool {
        self.pos >= self.src.len()
    }

    /// The UTF-8 character at `self.pos` with its byte length, or `None`
    /// on a malformed/truncated byte sequence (the caller diagnoses one
    /// byte at a time as an unexpected character).
    fn current_char(&self) -> Option<(char, usize)> {
        decode_char_at(self.src, self.pos)
    }

    fn at_ident_start(&self) -> bool {
        matches!(self.current_char(), Some((c, _)) if is_ident_start_char(c))
    }

    fn push(&mut self, tok: Tok, lo: usize) {
        self.toks.push(Token {
            tok,
            span: self.span(lo),
        });
    }

    fn err(&mut self, span: Span, msg: impl Into<String>) {
        let diag = Diag::new(span, msg);
        if self.diags.iter().any(|d| d == &diag) {
            return;
        }
        let is_nest = diag.msg == "nesting too deep";
        if self.diag_overflow {
            if is_nest && !self.diags.iter().any(|d| d.msg == "nesting too deep") {
                self.diags.push(diag);
            }
            return;
        }
        if self.diags.len() < DIAG_MAX {
            self.diags.push(diag);
            return;
        }
        if is_nest && !self.diags.iter().any(|d| d.msg == "nesting too deep") {
            self.diags.push(diag);
        }
        self.diag_overflow = true;
    }

    /// Record the comment the scanner just skipped, `lo` at its marker
    /// and `self.pos` at its end (`\n`-exclusive for lines, past `*/`
    /// for closed blocks, EOF for unterminated ones). Called from both
    /// skip sites ONLY when collecting — the token stream never moves.
    fn note_comment(&mut self, lo: usize, closed: bool) {
        if !self.collect {
            return;
        }
        let line = self.src.get(lo + 1) == Some(&b'/');
        // the rustc doc convention: `///` `//!` `/**` `/*!` are doc
        // comments; `////` and the empty `/**/` are plain — read at the
        // comment START (`self.pos` is already at its end)
        let at = |off: usize| self.src.get(lo + off).copied().unwrap_or(0);
        let doc = if line {
            (at(2) == b'/' && at(3) != b'/') || at(2) == b'!'
        } else {
            (at(2) == b'*' && at(3) != b'/') || at(2) == b'!'
        };
        let mut hi = self.pos;
        if line {
            // trim the comment's own trailing spaces (the fmt crate's
            // printable-span law — the pad re-adds one deterministic one)
            while hi > lo && self.src[hi - 1] == b' ' {
                hi -= 1;
            }
        }
        let text_lo = lo + if doc { 3 } else { 2 };
        let text_hi = if !line && closed { hi - 2 } else { hi };
        let text = String::from_utf8_lossy(&self.src[text_lo..text_hi]).into_owned();
        self.comments.push(Comment {
            span: Span::new(lo as u32, hi as u32),
            doc,
            text,
        });
    }

    fn run(&mut self) {
        while !self.at_end() {
            let lo = self.pos;
            let c = self.peek();
            match c {
                b' ' | b'\t' => {
                    self.pos += 1;
                }
                b'\n' => {
                    self.pos += 1;
                    self.note_line();
                }
                b'/' if self.peek2() == b'/' => {
                    let Some(CommentScan::Line { end, closed }) = comment_at(self.src, self.pos)
                    else {
                        unreachable!("the arm's guard saw `//`");
                    };
                    self.pos = end;
                    self.note_comment(lo, closed);
                }
                b'/' if self.peek2() == b'*' => {
                    let Some(CommentScan::Block { end, closed }) = comment_at(self.src, self.pos)
                    else {
                        unreachable!("the arm's guard saw `/*`");
                    };
                    self.pos += 2;
                    while self.pos < end {
                        let b = self.src[self.pos];
                        self.pos += 1;
                        if b == b'\n' {
                            self.note_line();
                        }
                    }
                    if closed {
                        self.pos += 2; // the closer
                    } else {
                        self.err(self.span(lo), "unterminated block comment");
                    }
                    self.note_comment(lo, closed);
                }
                b'"' => {
                    self.pos += 1;
                    let s = self.lex_plain_string_body(lo);
                    self.push(Tok::Str(s), lo);
                }
                b'0'..=b'9' => self.lex_number(lo),
                _ if self.at_ident_start() => self.lex_word(lo),
                _ => self.lex_punct(lo),
            }
        }
        let lo = self.pos;
        self.push(Tok::Eof, lo);
    }

    /// Body after the opening `"`; consumes through the closing `"`.
    fn lex_plain_string_body(&mut self, lo: usize) -> String {
        let mut out = String::new();
        loop {
            if self.at_end() || self.peek() == b'\n' {
                self.err(self.span(lo), "unterminated string literal");
                return out;
            }
            let b = self.peek();
            self.pos += 1;
            match b {
                b'"' => return out,
                b'\\' => self.lex_escape(lo, &mut out),
                _ => {
                    // copy the full UTF-8 sequence
                    let start = self.pos - 1;
                    let len = utf8_len(b);
                    self.pos = start + len;
                    if self.pos > self.src.len() {
                        self.pos = self.src.len();
                        self.err(self.span(lo), "invalid UTF-8 in string literal");
                        return out;
                    }
                    out.push_str(&String::from_utf8_lossy(&self.src[start..self.pos]));
                }
            }
        }
    }

    fn lex_escape(&mut self, lo: usize, out: &mut String) {
        if self.at_end() {
            self.err(self.span(lo), "unterminated escape");
            return;
        }
        let b = self.peek();
        if b == b'\n' {
            self.pos += 1;
            self.note_line();
            self.unknown_escape(lo, '\n');
            return;
        }
        match b {
            b't' => {
                self.pos += 1;
                out.push('\t');
            }
            b'n' => {
                self.pos += 1;
                out.push('\n');
            }
            b'r' => {
                self.pos += 1;
                out.push('\r');
            }
            b'b' => {
                self.pos += 1;
                out.push('\u{8}');
            }
            b'f' => {
                self.pos += 1;
                out.push('\u{c}');
            }
            b'\\' => {
                self.pos += 1;
                out.push('\\');
            }
            b'"' => {
                self.pos += 1;
                out.push('"');
            }
            b'u' => {
                self.pos += 1;
                // \u{...}: 1-6 hex digits naming a valid Unicode scalar
                if self.peek() != b'{' {
                    self.err(self.span(lo), "expected `{` after \\u");
                    return;
                }
                self.pos += 1;
                let start = self.pos;
                while !self.at_end() && self.peek() != b'}' {
                    if self.peek() == b'\n' {
                        self.pos += 1;
                        self.note_line();
                    } else {
                        self.pos += 1;
                    }
                }
                if self.at_end() {
                    self.err(self.span(lo), "unterminated \\u{...} escape");
                    return;
                }
                let hex = &self.src[start..self.pos];
                self.pos += 1; // }
                let valid =
                    !hex.is_empty() && hex.len() <= 6 && hex.iter().all(u8::is_ascii_hexdigit);
                let decoded = valid
                    .then(|| std::str::from_utf8(hex).ok())
                    .flatten()
                    .and_then(|s| u32::from_str_radix(s, 16).ok())
                    .and_then(char::from_u32);
                match decoded {
                    Some(c) => out.push(c),
                    None => self.err(self.span(lo), "invalid \\u{...} escape"),
                }
            }
            _ if b < 0x80 => {
                self.pos += 1;
                self.unknown_escape(lo, b as char);
            }
            _ => match self.current_char() {
                Some((c, len)) => {
                    self.pos += len;
                    self.unknown_escape(lo, c);
                }
                None => {
                    self.pos += 1;
                    self.err(
                        self.span(lo),
                        format!("unknown escape `\\{}`", render_invalid_byte(b)),
                    );
                }
            },
        }
    }

    fn unknown_escape(&mut self, lo: usize, c: char) {
        self.err(
            self.span(lo),
            format!("unknown escape `\\{}`", render_char(c)),
        );
    }

    fn lex_number(&mut self, lo: usize) {
        let mut is_float = false;
        if self.peek() == b'0' && matches!(self.peek2(), b'x' | b'X' | b'b' | b'B' | b'o' | b'O') {
            let radix = match self.peek2() {
                b'x' | b'X' => 16,
                b'o' | b'O' => 8,
                _ => 2,
            };
            self.pos += 2;
            let start = self.pos;
            // scan only digits the radix accepts — a trailing `u32`/`i64`
            // suffix is alphanumeric too, and eating it here made every
            // suffixed `0x..` literal fail with "out of range"
            let valid = |b: u8| match radix {
                16 => b.is_ascii_hexdigit(),
                8 => (b'0'..=b'7').contains(&b),
                _ => b == b'0' || b == b'1',
            };
            while !self.at_end() && (valid(self.peek()) || self.peek() == b'_') {
                self.pos += 1;
            }
            let digits: String = self.src[start..self.pos]
                .iter()
                .filter(|&&b| b != b'_')
                .map(|&b| b as char)
                .collect();
            if digits.is_empty() {
                self.err(self.span(lo), "missing digits after base prefix");
                self.push(Tok::Int(0, None), lo);
                return;
            }
            let value = match u64::from_str_radix(&digits, radix) {
                Ok(v) => v,
                Err(_) => {
                    self.err(self.span(lo), "integer literal out of range");
                    0
                }
            };
            let sfx = self.try_int_suffix();
            // garbage glued to the literal is an error with or without a
            // real suffix: `123abc`, `0xFFu32x`
            if self.next_is_ident_continue() {
                self.err(self.span(lo), "invalid numeric suffix");
            }
            self.push(Tok::Int(value, sfx), lo);
            return;
        }
        // decimal
        while !self.at_end() && (self.peek().is_ascii_digit() || self.peek() == b'_') {
            self.pos += 1;
        }
        if self.peek() == b'.' && self.peek2().is_ascii_digit() {
            is_float = true;
            self.pos += 1;
            while !self.at_end() && (self.peek().is_ascii_digit() || self.peek() == b'_') {
                self.pos += 1;
            }
        }
        if matches!(self.peek(), b'e' | b'E')
            && (self.peek2().is_ascii_digit()
                || (matches!(self.peek2(), b'+' | b'-') && self.peek3().is_ascii_digit()))
        {
            is_float = true;
            self.pos += 1;
            if matches!(self.peek(), b'+' | b'-') {
                self.pos += 1;
            }
            while !self.at_end() && (self.peek().is_ascii_digit() || self.peek() == b'_') {
                self.pos += 1;
            }
        }
        let raw: String = self.src[lo..self.pos]
            .iter()
            .filter(|&&b| b != b'_')
            .map(|&b| b as char)
            .collect();
        if is_float {
            let f: f64 = raw.parse().unwrap_or(f64::NAN);
            let sfx = self.try_float_suffix();
            if sfx.is_none() && self.next_is_ident_continue() {
                self.err(self.span(lo), "invalid numeric suffix");
            }
            self.push(Tok::Float(f.to_bits(), sfx), lo);
        } else {
            let v = match raw.parse::<u64>() {
                Ok(v) => v,
                Err(_) => {
                    self.err(self.span(lo), "integer literal out of range");
                    0
                }
            };
            let sfx = self.try_int_suffix();
            // garbage glued to the literal is an error with or without a
            // real suffix: `123abc`, `0xFFu32x`
            if self.next_is_ident_continue() {
                self.err(self.span(lo), "invalid numeric suffix");
            }
            self.push(Tok::Int(v, sfx), lo);
        }
    }

    fn next_is_ident_continue(&self) -> bool {
        matches!(self.current_char(), Some((c, _)) if is_ident_continue_char(c))
    }

    fn try_int_suffix(&mut self) -> Option<IntSuffix> {
        for (text, sfx) in [
            ("u8", IntSuffix::U8),
            ("u16", IntSuffix::U16),
            ("u32", IntSuffix::U32),
            ("u64", IntSuffix::U64),
            ("i8", IntSuffix::I8),
            ("i16", IntSuffix::I16),
            ("i32", IntSuffix::I32),
            ("i64", IntSuffix::I64),
        ] {
            if self.src[self.pos..].starts_with(text.as_bytes()) {
                self.pos += text.len();
                return Some(sfx);
            }
        }
        None
    }

    fn try_float_suffix(&mut self) -> Option<FloatSuffix> {
        for (text, sfx) in [("f32", FloatSuffix::F32), ("f64", FloatSuffix::F64)] {
            if self.src[self.pos..].starts_with(text.as_bytes()) {
                self.pos += text.len();
                return Some(sfx);
            }
        }
        None
    }

    fn lex_word(&mut self, lo: usize) {
        // identifiers (incl. keywords), raw strings `r"..."`, f-strings `f"..."`
        let start = self.pos;
        while let Some((c, len)) = self.current_char() {
            if !is_ident_continue_char(c) {
                break;
            }
            self.pos += len;
        }
        let word = String::from_utf8_lossy(&self.src[start..self.pos]).to_string();
        match word.as_str() {
            "r" if self.peek() == b'"' || self.peek() == b'#' => {
                if let Some(n) = self.lex_str_prefix(lo, "r") {
                    let s = self.lex_raw_string_body(lo, n);
                    self.push(Tok::RawStr(s), lo);
                }
            }
            "f" if self.peek() == b'"' || self.peek() == b'#' => {
                if self.fstr_depth >= MAX_DEPTH {
                    if let Some(n) = self.lex_str_prefix(lo, "f") {
                        self.report_fstr_depth(lo);
                        self.fstr_stopped = true;
                        self.skip_fstring_opaque(n);
                        self.push(Tok::FStr(FStrTok::default()), lo);
                    }
                } else if let Some(n) = self.lex_str_prefix(lo, "f") {
                    let f = self.lex_fstring(lo, n);
                    self.push(Tok::FStr(f), lo);
                }
            }
            "true" => self.push(Tok::Bool(true), lo),
            "false" => self.push(Tok::Bool(false), lo),
            w => self.push(Tok::Ident(w.to_string()), lo),
        }
    }

    /// Consume the `#` run after an `r`/`f` prefix plus the opening `"`.
    /// Returns the delimiter level (0 with no `#`s), or `None` when the
    /// prefix is malformed — the diagnostic is emitted and no literal
    /// token is pushed (the trailing text lexes on its own).
    fn lex_str_prefix(&mut self, lo: usize, word: &str) -> Option<usize> {
        let mut n = 0usize;
        while self.peek() == b'#' {
            self.pos += 1;
            n += 1;
        }
        if self.peek() != b'"' {
            let hashes = "#".repeat(n);
            self.err(
                self.span(lo),
                format!("expected `\"` after `{word}{hashes}` to open the string literal"),
            );
            return None;
        }
        self.pos += 1; // opening quote
        Some(n)
    }

    /// Body after the opening `"`. Every byte is literal; `\"` does NOT
    /// close the string. Level 0 keeps the single-line law — a newline
    /// terminates with a diagnostic. Level `n >= 1` is the multi-line
    /// form: newlines are content, and the body closes at the first `"`
    /// followed by at least `n` `#`s (exactly `n` consumed; the surplus
    /// `#`s lex as stray characters).
    fn lex_raw_string_body(&mut self, lo: usize, n: usize) -> String {
        let mut out = Vec::new();
        loop {
            if self.at_end() || (n == 0 && self.peek() == b'\n') {
                self.err(self.span(lo), "unterminated raw string literal");
                return String::from_utf8_lossy(&out).to_string();
            }
            let b = self.peek();
            self.pos += 1;
            if b == b'"' {
                if n == 0 {
                    return String::from_utf8_lossy(&out).to_string();
                }
                let mut run = 0usize;
                while self.peek_at(run) == b'#' {
                    run += 1;
                }
                if run >= n {
                    self.pos += n; // consume exactly n of the run
                    return String::from_utf8_lossy(&out).to_string();
                }
                // a `"` whose `#` run is short is content, run included
                out.push(b'"');
                out.extend(std::iter::repeat_n(b'#', run));
                self.pos += run;
                continue;
            }
            if b == b'\n' {
                self.note_line();
            }
            out.push(b);
        }
    }

    /// `f"..."` — literal chunks with `{{`/`}}` escapes, holes fully lexed.
    /// The lexer mode-stacks into hole lexing. Level 0 is single-line;
    /// level `n >= 1` lets newlines through and closes at the first `"`
    /// followed by at least `n` `#`s — any other `"` is a chunk byte.
    fn lex_fstring(&mut self, lo: usize, n: usize) -> FStrTok {
        if self.fstr_depth == 0 {
            self.fstr_outer_lo = Some(lo);
        }
        self.fstr_depth += 1;
        let out = self.lex_fstring_body(lo, n);
        self.fstr_depth -= 1;
        if self.fstr_depth == 0 {
            self.fstr_outer_lo = None;
            self.fstr_stopped = false;
        }
        out
    }

    fn lex_fstring_body(&mut self, lo: usize, n: usize) -> FStrTok {
        let mut parts: Vec<FPart> = Vec::new();
        let mut lit = String::new();
        loop {
            if self.at_end() || (n == 0 && self.peek() == b'\n') {
                if !self.fstr_stopped {
                    self.err(self.span(lo), "unterminated format string");
                }
                break;
            }
            let b = self.peek();
            match b {
                b'"' => {
                    self.pos += 1;
                    if n == 0 {
                        break;
                    }
                    let mut run = 0usize;
                    while self.peek_at(run) == b'#' {
                        run += 1;
                    }
                    if run >= n {
                        self.pos += n; // consume exactly n of the run
                        break;
                    }
                    lit.push('"');
                    lit.extend(std::iter::repeat_n('#', run));
                    self.pos += run;
                }
                b'{' if self.peek2() == b'{' => {
                    self.pos += 2;
                    lit.push('{');
                }
                b'}' if self.peek2() == b'}' => {
                    self.pos += 2;
                    lit.push('}');
                }
                b'}' => {
                    let at = self.pos;
                    self.pos += 1;
                    self.err(
                        Span::new(at as u32, (at + 1) as u32),
                        "unmatched `}` in format string — write `}}` for a literal brace",
                    );
                }
                b'{' => {
                    self.pos += 1;
                    if !lit.is_empty() {
                        parts.push(FPart::Lit(std::mem::take(&mut lit)));
                    }
                    let hole = self.lex_hole(lo);
                    parts.push(FPart::Hole(hole));
                }
                b'\\' => {
                    self.pos += 1;
                    self.lex_escape(lo, &mut lit);
                }
                _ => {
                    let start = self.pos;
                    let len = utf8_len(b);
                    self.pos += len;
                    if b == b'\n' {
                        self.note_line();
                    }
                    lit.push_str(&String::from_utf8_lossy(
                        &self.src[start..self.pos.min(self.src.len())],
                    ));
                }
            }
        }
        if !lit.is_empty() {
            parts.push(FPart::Lit(lit));
        }
        FStrTok { parts }
    }

    /// Hole body: lex a balanced-brace token stream through the closing `}`.
    /// A nested plain/raw string literal is REFUSED (the hole is exactly one
    /// expression; a nested string binds to a name first) — the full literal
    /// is still consumed so brace balance and diagnostics stay bounded. A
    /// nested format literal stays legal and recurses under the depth guard.
    fn lex_hole(&mut self, lo: usize) -> Vec<Token> {
        let mut toks = Vec::new();
        let mut depth = 1u32;
        loop {
            if self.at_end() || self.peek() == b'\n' {
                if !self.fstr_stopped {
                    self.err(self.span(lo), "unterminated format-string hole");
                }
                break;
            }
            let c = self.peek();
            match c {
                b' ' | b'\t' => {
                    self.pos += 1;
                    continue;
                }
                b'}' => {
                    self.pos += 1;
                    depth -= 1;
                    if depth == 0 {
                        break;
                    }
                    let hlo = self.pos - 1;
                    self.push_hole_tok(&mut toks, Tok::RBrace, hlo);
                    continue;
                }
                b'{' => {
                    self.pos += 1;
                    depth += 1;
                    let hlo = self.pos - 1;
                    self.push_hole_tok(&mut toks, Tok::LBrace, hlo);
                    continue;
                }
                b'"' => {
                    let q = self.pos;
                    self.pos += 1; // opening quote
                    self.skip_refused_plain_string();
                    self.err(
                        Span::new(q as u32, (q + 1) as u32),
                        "nested string literals are not allowed inside an f-string hole — bind it to a name first",
                    );
                    continue;
                }
                b'r' if self.raw_string_prefix_len().is_some() => {
                    let n = self.raw_string_prefix_len().expect("guarded above");
                    let q = self.pos + 1 + n;
                    self.pos = q + 1; // past the opening quote
                    self.skip_refused_raw_string(n);
                    self.err(
                        Span::new(q as u32, (q + 1) as u32),
                        "nested string literals are not allowed inside an f-string hole — bind it to a name first",
                    );
                    continue;
                }
                _ => {}
            }
            // lex one token into the hole
            let hlo = self.pos;
            let save_toks = std::mem::take(&mut self.toks);
            let before = self.pos;
            match c {
                b'/' if self.peek2() == b'/' => {
                    // hole-specific: the hole's own `}` terminates a
                    // line comment here, so this stays the hole scan —
                    // the comment grammar below (block) is the shared
                    // routine's
                    while !self.at_end() && self.peek() != b'\n' && self.peek() != b'}' {
                        self.pos += 1;
                    }
                }
                b'/' if self.peek2() == b'*' => {
                    let Some(CommentScan::Block { end, closed }) = comment_at(self.src, self.pos)
                    else {
                        unreachable!("the arm's guard saw `/*`");
                    };
                    self.pos += 2;
                    while self.pos < end {
                        let b = self.src[self.pos];
                        self.pos += 1;
                        if b == b'\n' {
                            self.note_line();
                        }
                    }
                    if closed {
                        self.pos += 2;
                    }
                }
                b'0'..=b'9' => self.lex_number(hlo),
                _ if self.at_ident_start() => self.lex_word(hlo),
                _ => self.lex_punct(hlo),
            }
            debug_assert_eq!(before, hlo);
            // restore the main token stream, keeping the freshly lexed token
            let mut fresh = std::mem::replace(&mut self.toks, save_toks);
            if let Some(t) = fresh.pop() {
                if !matches!(t.tok, Tok::Eof) {
                    toks.push(t);
                }
            }
        }
        toks.push(Token {
            tok: Tok::Eof,
            span: self.span(lo),
        });
        toks
    }

    /// At `r`, the hash count of a well-formed raw-string prefix (`r#*"`),
    /// or `None` when `r` starts an ordinary identifier/punctuation.
    fn raw_string_prefix_len(&self) -> Option<usize> {
        if self.peek() != b'r' {
            return None;
        }
        let n = self.hash_run_at(self.pos + 1);
        if self.src.get(self.pos + 1 + n) == Some(&b'"') {
            Some(n)
        } else {
            None
        }
    }

    /// Consume a refused plain string literal through its closing quote
    /// (or line end/EOF), honoring backslash escapes so `\"` never closes it.
    fn skip_refused_plain_string(&mut self) {
        loop {
            if self.at_end() || self.peek() == b'\n' {
                return;
            }
            let b = self.peek();
            self.pos += 1;
            match b {
                b'"' => return,
                b'\\' => {
                    if self.at_end() {
                        return;
                    }
                    let e = self.peek();
                    if e == b'\n' {
                        self.pos += 1;
                        self.note_line();
                    } else if e == b'u' && self.peek_at(1) == b'{' {
                        self.pos += 2;
                        while !self.at_end() && self.peek() != b'}' {
                            if self.peek() == b'\n' {
                                self.note_line();
                            }
                            self.pos += 1;
                        }
                        if !self.at_end() {
                            self.pos += 1;
                        }
                    } else {
                        let len = utf8_len(e).max(1);
                        self.pos = (self.pos + len).min(self.src.len());
                    }
                }
                _ => {}
            }
        }
    }

    /// Consume a refused raw string literal body (after its opening quote),
    /// following the hash-leveled close rules.
    fn skip_refused_raw_string(&mut self, n: usize) {
        loop {
            if self.at_end() || (n == 0 && self.peek() == b'\n') {
                return;
            }
            let b = self.peek();
            self.pos += 1;
            if b == b'\n' {
                self.note_line();
            }
            if b == b'"' {
                if n == 0 {
                    return;
                }
                let run = self.hash_run_at(self.pos);
                if run >= n {
                    self.pos += n;
                    return;
                }
                self.pos += run;
            }
        }
    }

    /// The lexer's once-only depth verdict, shared by bracket depth and
    /// f-string recursion. The f-string row anchors at the OUTERMOST
    /// f-string opener (the one whose token is being consumed as the
    /// opaque fence).
    fn report_fstr_depth(&mut self, lo: usize) {
        if !self.depth_reported {
            self.depth_reported = true;
            let at = self.fstr_outer_lo.unwrap_or(lo) as u32;
            self.err(Span::new(at, at + 1), "nesting too deep");
        }
    }

    fn advance_opaque(&mut self) {
        if self.at_end() {
            return;
        }
        let b = self.src[self.pos];
        self.pos += 1;
        if b == b'\n' {
            self.note_line();
        }
    }

    fn hash_run_at(&self, start: usize) -> usize {
        let mut n = 0usize;
        while self.src.get(start + n) == Some(&b'#') {
            n += 1;
        }
        n
    }

    /// At an `r`/`f` byte inside a skipped hole, is this a prefix (not
    /// the tail of a longer word) followed by `#*"`?
    fn string_prefix_at(&self) -> Option<(u8, usize)> {
        let kind = self.peek();
        if kind != b'r' && kind != b'f' {
            return None;
        }
        if self.pos > 0 {
            let prev = self.src[self.pos - 1];
            if prev.is_ascii_alphanumeric() || prev == b'_' || prev == b'$' || prev >= 0x80 {
                return None;
            }
        }
        let n = self.hash_run_at(self.pos + 1);
        if self.src.get(self.pos + 1 + n) == Some(&b'"') {
            Some((kind, n))
        } else {
            None
        }
    }

    fn skip_escape_opaque(&mut self) {
        if self.at_end() {
            return;
        }
        if self.peek() == b'u' && self.peek_at(1) == b'{' {
            self.advance_opaque();
            self.advance_opaque();
            while !self.at_end() && self.peek() != b'}' {
                self.advance_opaque();
            }
            if !self.at_end() {
                self.advance_opaque();
            }
        } else {
            self.advance_opaque();
        }
    }

    fn skip_plain_string_opaque(&mut self) {
        while !self.at_end() && self.peek() != b'\n' {
            match self.peek() {
                b'"' => {
                    self.advance_opaque();
                    return;
                }
                b'\\' => {
                    self.advance_opaque();
                    self.skip_escape_opaque();
                }
                _ => self.advance_opaque(),
            }
        }
    }

    fn skip_raw_string_opaque(&mut self, hash: usize) {
        loop {
            if self.at_end() || (hash == 0 && self.peek() == b'\n') {
                return;
            }
            if self.peek() == b'"' {
                self.advance_opaque();
                if hash == 0 {
                    return;
                }
                let run = self.hash_run_at(self.pos);
                if run >= hash {
                    for _ in 0..hash {
                        self.advance_opaque();
                    }
                    return;
                }
                for _ in 0..run {
                    self.advance_opaque();
                }
            } else {
                self.advance_opaque();
            }
        }
    }

    /// The budget stop's opaque fence: consume one over-deep f-string
    /// (including every deeper nested f-string/hole/string) iteratively
    /// with an explicit stack - no recursion, no diagnostics - leaving
    /// the cursor after its closing delimiter (or at EOF).
    fn skip_fstring_opaque(&mut self, hash: usize) {
        #[derive(Clone, Copy)]
        enum Ctx {
            FStr { hash: usize },
            Hole { brace: u32 },
        }
        let mut stack: Vec<Ctx> = vec![Ctx::FStr { hash }];
        while !stack.is_empty() && !self.at_end() {
            let ctx = *stack.last().expect("nonempty");
            match ctx {
                Ctx::FStr { hash } => match self.peek() {
                    b'\n' if hash == 0 => {
                        stack.pop();
                    }
                    b'"' => {
                        let run = self.hash_run_at(self.pos + 1);
                        self.advance_opaque();
                        if hash == 0 {
                            stack.pop();
                        } else if run >= hash {
                            for _ in 0..hash {
                                self.advance_opaque();
                            }
                            stack.pop();
                        } else {
                            for _ in 0..run {
                                self.advance_opaque();
                            }
                        }
                    }
                    b'{' if self.peek_at(1) == b'{' => {
                        self.advance_opaque();
                        self.advance_opaque();
                    }
                    b'}' if self.peek_at(1) == b'}' => {
                        self.advance_opaque();
                        self.advance_opaque();
                    }
                    b'{' => {
                        self.advance_opaque();
                        stack.push(Ctx::Hole { brace: 1 });
                    }
                    b'\\' => {
                        self.advance_opaque();
                        self.skip_escape_opaque();
                    }
                    _ => self.advance_opaque(),
                },
                Ctx::Hole { brace } => match self.peek() {
                    b'{' => {
                        if let Some(Ctx::Hole { brace }) = stack.last_mut() {
                            *brace += 1;
                        }
                        self.advance_opaque();
                    }
                    b'}' => {
                        let next = brace.saturating_sub(1);
                        self.advance_opaque();
                        if next == 0 {
                            stack.pop();
                        } else if let Some(Ctx::Hole { brace }) = stack.last_mut() {
                            *brace = next;
                        }
                    }
                    b'"' => {
                        self.advance_opaque();
                        self.skip_plain_string_opaque();
                    }
                    b'/' if self.peek2() == b'/' => {
                        while !self.at_end() && self.peek() != b'\n' && self.peek() != b'}' {
                            self.advance_opaque();
                        }
                    }
                    b'/' if self.peek2() == b'*' => {
                        self.advance_opaque();
                        self.advance_opaque();
                        while !self.at_end() {
                            if self.peek() == b'*' && self.peek_at(1) == b'/' {
                                self.advance_opaque();
                                self.advance_opaque();
                                break;
                            }
                            self.advance_opaque();
                        }
                    }
                    b'r' | b'f' => {
                        if let Some((kind, h)) = self.string_prefix_at() {
                            for _ in 0..(1 + h + 1) {
                                self.advance_opaque();
                            }
                            if kind == b'f' {
                                stack.push(Ctx::FStr { hash: h });
                            } else {
                                self.skip_raw_string_opaque(h);
                            }
                        } else {
                            self.advance_opaque();
                        }
                    }
                    _ => self.advance_opaque(),
                },
            }
        }
    }

    fn push_hole_tok(&mut self, toks: &mut Vec<Token>, tok: Tok, lo: usize) {
        toks.push(Token {
            tok,
            span: self.span(lo),
        });
    }

    fn lex_punct(&mut self, lo: usize) {
        let rest = &self.src[self.pos..];
        let mut m: Option<(&[u8], Tok)> = None;
        for (text, tok) in LONGEST_MATCH {
            if rest.starts_with(text) {
                m = Some((text, tok.clone()));
                break;
            }
        }
        let Some((text, tok)) = m else {
            let shown = match self.current_char() {
                Some((c, len)) => {
                    self.pos += len;
                    render_char(c)
                }
                None => {
                    let b = rest[0];
                    self.pos += 1;
                    render_invalid_byte(b)
                }
            };
            self.err(self.span(lo), format!("unexpected character `{shown}`"));
            return;
        };
        self.pos += text.len();
        // bracket depth budget (C3)
        match tok {
            Tok::LParen | Tok::LBrace | Tok::LBracket => {
                self.depth += 1;
                if self.depth > MAX_DEPTH && !self.depth_reported {
                    self.depth_reported = true;
                    self.err(self.span(lo), "nesting too deep");
                }
            }
            Tok::RParen | Tok::RBrace | Tok::RBracket => {
                self.depth = self.depth.saturating_sub(1);
            }
            _ => {}
        }
        self.push(tok, lo);
    }
}

/// Longest-match table: 4+ char ops first.
const LONGEST_MATCH: &[(&[u8], Tok)] = &[
    (b"<<=", Tok::ShlEq),
    (b">>=", Tok::ShrEq),
    (b"<<", Tok::Shl),
    (b">>", Tok::Shr),
    (b"->", Tok::Arrow),
    (b"=>", Tok::FatArrow),
    (b"::", Tok::Colon2),
    (b"==", Tok::EqEq),
    (b"!=", Tok::NotEq),
    (b"<=", Tok::LtEq),
    (b">=", Tok::GtEq),
    (b"&&", Tok::AmpAmp),
    (b"||", Tok::PipePipe),
    (b"+=", Tok::PlusEq),
    (b"-=", Tok::MinusEq),
    (b"*=", Tok::StarEq),
    (b"/=", Tok::SlashEq),
    (b"%=", Tok::PercentEq),
    (b"&=", Tok::AmpEq),
    (b"|=", Tok::PipeEq),
    (b"^=", Tok::CaretEq),
    (b"(", Tok::LParen),
    (b")", Tok::RParen),
    (b"{", Tok::LBrace),
    (b"}", Tok::RBrace),
    (b"[", Tok::LBracket),
    (b"]", Tok::RBracket),
    (b",", Tok::Comma),
    (b";", Tok::Semi),
    (b":", Tok::Colon),
    (b".", Tok::Dot),
    (b"+", Tok::Plus),
    (b"-", Tok::Minus),
    (b"*", Tok::Star),
    (b"/", Tok::Slash),
    (b"%", Tok::Percent),
    (b"&", Tok::Amp),
    (b"|", Tok::Pipe),
    (b"^", Tok::Caret),
    (b"!", Tok::Bang),
    (b"=", Tok::Eq),
    (b"<", Tok::Lt),
    (b">", Tok::Gt),
    (b"?", Tok::Question),
];

fn is_ident_start_char(c: char) -> bool {
    c == '_' || c == '$' || unicode_ident::is_xid_start(c)
}
fn is_ident_continue_char(c: char) -> bool {
    is_ident_start_char(c) || unicode_ident::is_xid_continue(c)
}

/// is `s` exactly ONE lexer identifier? The character predicate is the
/// lexer's own (`is_ident_start_char`/`is_ident_continue_char`: Unicode
/// XID_Start/XID_Continue plus `_` and `$`) — `$` is an ordinary
/// identifier character, and an empty string is no ident. The rename
/// lane's name gate; the parser's reserved table stays its own question.
pub fn is_ident(s: &str) -> bool {
    let mut chars = s.chars();
    let Some(first) = chars.next() else {
        return false;
    };
    is_ident_start_char(first) && chars.all(is_ident_continue_char)
}

/// Decode one UTF-8 character at `pos` from a byte slice, answering
/// `(char, byte_len)`. `None` on a malformed/truncated sequence.
fn decode_char_at(bytes: &[u8], pos: usize) -> Option<(char, usize)> {
    let b = *bytes.get(pos)?;
    if b < 0x80 {
        return Some((b as char, 1));
    }
    let len = match b {
        0xC2..=0xDF => 2,
        0xE0..=0xEF => 3,
        0xF0..=0xF4 => 4,
        _ => return None,
    };
    let slice = bytes.get(pos..pos.checked_add(len)?)?;
    let s = std::str::from_utf8(slice).ok()?;
    let c = s.chars().next()?;
    Some((c, len))
}

/// Render a character for a single-line diagnostic: control characters
/// (and a U+FEFF BOM) become escaped spellings; printable text stays
/// itself.
fn render_char(c: char) -> String {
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

fn render_invalid_byte(b: u8) -> String {
    format!("\\x{b:02x}")
}

fn utf8_len(b: u8) -> usize {
    match b {
        0x00..=0x7F => 1,
        0xC0..=0xDF => 2,
        0xE0..=0xEF => 3,
        0xF0..=0xF7 => 4,
        _ => 1,
    }
}

/// The comment grammar's ONE home — the main scan, the f-string
/// hole's block-comment skip and the splice's gap walk all ask it, so
/// the splice's window never disagrees with a cold lex about where a
/// comment opens or whether it closed. A comment opens at byte `i`
/// when the pair there is `//` or `/*`; the verdict carries the
/// CONTENT end (the newline for a line comment — the newline itself
/// not included; the `*` of `*/` for a block one) and whether the
/// comment CLOSED (a `//` at the text's end and a `/*` with no `*/`
/// stay open — an open comment holds every position past its opener).
pub(in crate::lexer) enum CommentScan {
    Line { end: usize, closed: bool },
    Block { end: usize, closed: bool },
}

pub(in crate::lexer) fn comment_at(src: &[u8], i: usize) -> Option<CommentScan> {
    match (src.get(i), src.get(i + 1)) {
        (Some(b'/'), Some(b'/')) => {
            let mut j = i + 2;
            while j < src.len() && src[j] != b'\n' {
                j += 1;
            }
            Some(CommentScan::Line {
                end: j,
                closed: j < src.len(),
            })
        }
        (Some(b'/'), Some(b'*')) => {
            let mut j = i + 2;
            while j + 1 < src.len() {
                if src[j] == b'*' && src[j + 1] == b'/' {
                    return Some(CommentScan::Block {
                        end: j,
                        closed: true,
                    });
                }
                j += 1;
            }
            Some(CommentScan::Block {
                end: src.len(),
                closed: false,
            })
        }
        _ => None,
    }
}
