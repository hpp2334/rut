//! The lexer — the frontend's raw-text/token base and its scanner in
//! one module: this file owns the [`Lexer`] (one position cursor, one
//! token/unit-driven scan, the passive frame pushes, the diagnostics
//! doors and the one cold `run` over the raw source); `cursor.rs`
//! (raw byte position), `frames.rs` (the passive Root/Literal/
//! Interpolation stack), `root.rs` (root context), `interpolation.rs`
//! (the interpolation window context and its local quote rule),
//! `literal.rs` (literal vocabulary/header/state, escapes, delimiter
//! and finish helpers), `lexeme.rs` (comment/word/number/suffix/
//! operator lexemes) and `ops.rs` (operator/suffix DFAs) are the
//! scanner's impls by concern, and `span.rs`/`token.rs`/`diag.rs`/
//! `source.rs` are the shared vocabulary — `Span`/`MAX_DEPTH`,
//! the flat token enum, `Diag` + renderer, and the raw line-break/
//! line-table rules whose [`source::Source`] is the cold parse base
//! the [`Doc`](crate::Doc) consumes.
//!
//! The lexer scans the raw source in place: one leading U+FEFF BOM is
//! skipped as trivia at scan start, `\n`/`\r\n`/lone `\r` are each one
//! logical line break (owned by `source`), and every token/comment
//! span indexes the raw text (including `\r`). Decoded string/format
//! values still represent a line break as `\n`. Comments are always
//! recorded with their attachment metadata; the single [`LexOutput`]
//! carries tokens, comments, and the raw line starts — diagnostics ride
//! the caller's one [`DiagBudget`] (the document's panel in progress;
//! a suppressed row allocates nothing).
//!
//! Internal invariants use `debug_assert!`; external size boundaries use
//! a loud panic.

pub mod diag;
pub mod source;
pub mod span;
pub mod token;

pub use span::MAX_DEPTH;

mod cursor;
mod frames;
mod interpolation;
mod lexeme;
mod literal;
mod ops;
mod root;

use std::ops::Range;

use cursor::Cursor;
use diag::DiagBudget;
use frames::{is_literal, LexFrame};
use interpolation::InterpolationCtx;
use lexeme::{is_ident_start_char, word_token};
use literal::{
    finish_literal, literal_lo, literal_unterminated, new_literal, push_part, scan_literal_header,
    HeaderOutcome, LiteralKind,
};
use root::RootCtx;
use source::{is_line_break_byte, line_break_len, offset_u32};
use span::Span;
use token::{Comment, FPart, InterpolationTok, Tok, Token};

pub use lexeme::is_ident;

/// Everything one lex produces over raw source. Spans and line starts
/// index the caller's raw text (`Doc`/`Source` owns it); `comments` is
/// the sole comment table and carries each comment's attachment
/// metadata. Diagnostics are not part of the output: they ride the
/// caller's [`DiagBudget`] (the document's one panel).
#[derive(Clone, Debug, PartialEq)]
pub struct LexOutput {
    pub toks: Vec<Token>,
    pub comments: Vec<Comment>,
    pub line_starts: Vec<u32>,
}

pub struct Lexer<'a> {
    src: &'a str,
    cursor: Cursor,
    /// raw byte offset where each line starts — `0` first, then one
    /// entry just past each consumed raw line break
    line_starts: Vec<u32>,
    frames: Vec<LexFrame>,
    toks: Vec<Token>,
    comments: Vec<Comment>,
    /// the caller's ONE BUDGET — the document's panel in progress.
    /// Handed to [`Lexer::run`], borrowed for the scan (the Root frame
    /// is installed the same way); diagnostics push through
    /// `push_static`/`push_with`, so a suppressed row allocates nothing.
    diags: Option<&'a mut DiagBudget>,
}

impl<'a> Lexer<'a> {
    /// Raw-source entry: the lexer only parses; it never owns or copies
    /// the source text. Spans index the borrowed raw text.
    pub fn new(src: &'a str) -> Lexer<'a> {
        Lexer {
            src,
            cursor: Cursor::new(src.len()),
            line_starts: vec![0],
            frames: Vec::new(),
            toks: Vec::new(),
            comments: Vec::new(),
            diags: None,
        }
    }

    /// the scan's budget — `run` installs it before the first unit and
    /// the whole scan runs under `run`, so it is always present there
    fn budget(&mut self) -> &mut DiagBudget {
        self.diags
            .as_mut()
            .expect("the diagnostic budget is installed by run before the scan")
    }

    // ---- read/motion gates over src + cursor ----

    fn pos(&self) -> usize {
        self.cursor.pos()
    }

    fn len(&self) -> usize {
        self.cursor.len()
    }

    fn is_eof(&self) -> bool {
        self.cursor.is_eof()
    }

    fn at_line_break(&self) -> bool {
        line_break_len(self.src, self.pos()).is_some()
    }

    fn peek(&self) -> Option<u8> {
        let pos = self.pos();
        debug_assert!(pos <= self.src.len(), "peek escapes source");
        self.src.as_bytes().get(pos).copied()
    }

    /// Fill `buf` with the bytes available at the cursor, returning how
    /// many were filled; bytes past EOF are never written.
    fn peek_n<const N: usize>(&self, buf: &mut [u8; N]) -> usize {
        let pos = self.pos();
        debug_assert!(pos <= self.src.len(), "peek_n escapes source");
        let bytes = self.src.as_bytes();
        let available = (bytes.len() - pos).min(N);
        buf[..available].copy_from_slice(&bytes[pos..pos + available]);
        available
    }

    /// The char at raw byte `byte`, or `None` at EOF.
    fn char_at(&self, byte: usize) -> Option<char> {
        debug_assert!(byte <= self.len(), "char probe {byte} escapes source");
        if byte == self.len() {
            return None;
        }
        debug_assert!(
            self.src.is_char_boundary(byte),
            "char probe {byte} is not a char boundary"
        );
        self.src[byte..].chars().next()
    }

    fn peek_char(&self) -> Option<char> {
        self.char_at(self.pos())
    }

    /// One span constructor over raw offsets.
    fn span(&self, lo: usize, hi: usize) -> Span {
        debug_assert!(
            lo <= hi && hi <= self.len(),
            "span range {lo}..{hi} escapes source of {} bytes",
            self.len()
        );
        debug_assert!(
            self.src.is_char_boundary(lo) && self.src.is_char_boundary(hi),
            "span range {lo}..{hi} is not on char boundaries"
        );
        Span::new(offset_u32(lo), offset_u32(hi))
    }

    fn slice(&self, range: Range<usize>) -> &'a str {
        debug_assert!(
            range.start <= range.end && range.end <= self.len(),
            "slice range {}..{} escapes source of {} bytes",
            range.start,
            range.end,
            self.len()
        );
        debug_assert!(
            self.src.is_char_boundary(range.start) && self.src.is_char_boundary(range.end),
            "slice range {}..{} is not on char boundaries",
            range.start,
            range.end
        );
        &self.src[range]
    }

    /// Whether `n` bytes at `pos` are all `#` — needs at most `n` bytes
    /// and never scans a hash run past the requested delimiter width.
    fn has_hashes_at(&self, pos: usize, n: usize) -> bool {
        debug_assert!(n > 0, "a hash delimiter has a positive width");
        debug_assert!(pos <= self.len(), "hash probe escapes source");
        let rest = &self.src.as_bytes()[pos..];
        rest.len() >= n && rest[..n].iter().all(|&b| b == b'#')
    }

    /// Consume ONE logical unit: a raw line break (`\n`, `\r\n`, lone
    /// `\r`) consumes the full break, updates the raw line table, and
    /// returns `'\n'`; otherwise consume one full UTF-8 scalar and
    /// return it. Never called at EOF.
    fn skip(&mut self) -> char {
        if let Some(n) = line_break_len(self.src, self.pos()) {
            let start = self.pos();
            let end = start + n;
            debug_assert!(
                end <= self.cursor.len,
                "skip({n}) from {start} escapes source of {} bytes",
                self.cursor.len
            );
            self.cursor.pos = end;
            let at = offset_u32(self.pos());
            let last = *self
                .line_starts
                .last()
                .expect("the line table always anchors at 0");
            debug_assert!(at > last, "line starts are strictly increasing");
            self.line_starts.push(at);
            return '\n';
        }
        debug_assert!(!self.is_eof(), "skip at end of source");
        let pos = self.pos();
        debug_assert!(
            self.src.is_char_boundary(pos),
            "skip at non-boundary byte {pos}"
        );
        let c = self.src[pos..]
            .chars()
            .next()
            .expect("skip at end of source");
        let end = pos + c.len_utf8();
        debug_assert!(
            end <= self.cursor.len,
            "skip char from {pos} escapes source of {} bytes",
            self.cursor.len
        );
        self.cursor.pos = end;
        c
    }

    /// Skip `n` bytes known to stay on one line (debug-asserted: n > 0,
    /// in bounds, char boundaries, no raw line break).
    fn skip_inline(&mut self, n: usize) {
        debug_assert!(n > 0, "skip_inline must advance at least one byte");
        let start = self.pos();
        let end = start + n;
        debug_assert!(
            end <= self.len(),
            "skip_inline({n}) from {start} escapes source of {} bytes",
            self.len()
        );
        debug_assert!(
            self.src.is_char_boundary(start) && self.src.is_char_boundary(end),
            "skip_inline range {start}..{end} is not on char boundaries"
        );
        debug_assert!(
            !self.src.as_bytes()[start..end]
                .iter()
                .any(|&b| is_line_break_byte(b)),
            "skip_inline range {start}..{end} crosses a raw line break"
        );
        debug_assert!(
            end <= self.cursor.len,
            "skip_inline end {end} escapes source of {} bytes",
            self.cursor.len
        );
        self.cursor.pos = end;
    }

    /// Record one diagnostic row in the caller's budget (`push_static`):
    /// exact `(span, message)` dedup and the one budget cap — the first
    /// unique row past the cap sets overflow, a duplicate of a retained
    /// row never does, and a suppressed row allocates nothing.
    fn err(&mut self, span: Span, msg: &'static str) {
        self.budget().push_static(span, msg);
    }

    /// Lazy diagnostic path for formatted messages (`push_with`): once
    /// overflow is set, or once the budget is full and the span is new,
    /// `make` is never called (no `render_char`/`format!` allocation for
    /// suppressed rows).
    fn err_with(&mut self, span: Span, make: impl FnOnce() -> String) {
        self.budget().push_with(span, make);
    }

    fn push_token(&mut self, token: Token) {
        match self.frames.last_mut() {
            Some(LexFrame::Root(_)) => {
                debug_assert!(
                    self.toks.last().is_none_or(|t| t.span.hi <= token.span.lo),
                    "tokens are ordered and non-overlapping"
                );
                self.toks.push(token);
            }
            Some(LexFrame::Interpolation(ctx)) => {
                if ctx.tokens.is_empty() {
                    ctx.tokens.reserve_exact(1);
                }
                debug_assert!(
                    ctx.tokens.last().is_none_or(|t| t.span.hi <= token.span.lo),
                    "tokens are ordered and non-overlapping"
                );
                ctx.tokens.push(token);
            }
            Some(LexFrame::Literal(_)) | None => {
                unreachable!("a token belongs to Root or an interpolation")
            }
        }
    }

    fn push_interpolation_part(&mut self, interpolation: InterpolationTok) {
        match self.frames.last_mut() {
            Some(LexFrame::Literal(state)) => {
                debug_assert_eq!(
                    state.kind,
                    LiteralKind::Formatted,
                    "an interpolation frame sits inside a format literal"
                );
                push_part(state, FPart::Interpolation(interpolation));
            }
            _ => unreachable!("an interpolation frame must sit inside a format string"),
        }
    }

    /// The one frame-push entry: validate the positional parent/child
    /// relation from the stack, then land the frame. An empty stack has
    /// no parent and accepts only Root at the bottom.
    fn push_frame(&mut self, frame: LexFrame) {
        if matches!(frame, LexFrame::Root(_)) {
            debug_assert!(
                self.frames.is_empty(),
                "Root is pushed only onto an empty stack"
            );
        }
        match self.frames.last() {
            None => {
                debug_assert!(
                    matches!(frame, LexFrame::Root(_)),
                    "only Root is pushed onto an empty stack"
                );
            }
            Some(LexFrame::Root(_)) => {
                debug_assert!(
                    matches!(frame, LexFrame::Literal(_)),
                    "Root pushes only a top-level literal"
                );
            }
            Some(LexFrame::Literal(state)) => {
                debug_assert!(
                    state.kind == LiteralKind::Formatted
                        && matches!(frame, LexFrame::Interpolation(_)),
                    "a literal pushes only its format literal's interpolation"
                );
            }
            Some(LexFrame::Interpolation(_)) => {
                unreachable!("an interpolation emits ordinary tokens only and pushes no child")
            }
        }
        self.frames.push(frame);
    }

    /// Walk the current stack to its nearest literal frame, skipping Interp.
    fn enclosing_literal_index(&self) -> Option<usize> {
        self.frames.iter().rposition(is_literal)
    }

    fn emit_literal_token(&mut self, lo: usize, tok: Tok) {
        let hi = self.pos();
        let span = self.span(lo, hi);
        self.push_token(Token { tok, span });
    }

    /// Terminate the current top literal frame with its own unterminated
    /// row and token (literals never nest under plan B).
    fn terminate_top_literal(&mut self) {
        let top = match self.frames.len().checked_sub(1) {
            Some(top) => top,
            None => unreachable!("the current literal is on the frame stack"),
        };
        debug_assert!(
            is_literal(&self.frames[top]),
            "terminate_top_literal runs on a literal top frame"
        );
        let (lo, msg, tok) = self.pop_literal();
        self.terminate_current_literal(lo, msg, tok);
    }

    fn terminate_current_literal(&mut self, lo: usize, msg: &'static str, tok: Tok) {
        debug_assert!(
            matches!(self.frames.as_slice(), [LexFrame::Root(_)]),
            "a self-terminating literal sits directly above Root"
        );
        let hi = self.pos();
        let span = self.span(lo, hi);
        self.err(span, msg);
        self.push_token(Token { tok, span });
    }

    /// Finish and emit the enclosing literal at stack slot `i`, dropping
    /// every frame above it silently first. Called once at termination
    /// only (a level-0 newline in an interpolation unwinds its format).
    fn unwind_enclosing_literal(&mut self, i: usize) {
        debug_assert!(
            i < self.frames.len(),
            "enclosing literal slot {i} is on the stack"
        );
        debug_assert!(i > 0, "Root is not a literal owner");
        debug_assert!(
            matches!(self.frames[i], LexFrame::Literal(_)),
            "enclosing slot {i} is a literal frame"
        );
        while self.frames.len() > i + 1 {
            let dropped = self
                .frames
                .pop()
                .expect("the dropped frame lies above the enclosing literal");
            debug_assert!(
                is_literal(&dropped) || matches!(dropped, LexFrame::Interpolation(_)),
                "only literal/interpolation frames are dropped silently"
            );
        }
        let frame = match self.frames.pop() {
            Some(frame) => frame,
            None => unreachable!("enclosing literal frame {i} is live"),
        };
        let LexFrame::Literal(mut state) = frame else {
            unreachable!("an enclosing frame is a literal")
        };
        let lo = literal_lo(&state);
        let msg = literal_unterminated(&state);
        let tok = finish_literal(&mut state);
        let span = self.span(lo, self.pos());
        self.err(span, msg);
        self.push_token(Token { tok, span });
    }

    fn finish_at_eof(&mut self) {
        debug_assert!(
            matches!(self.frames.first(), Some(LexFrame::Root(_))),
            "Root anchors the frame stack at EOF"
        );
        loop {
            if matches!(self.frames.last(), Some(LexFrame::Root(_))) {
                self.frames.pop();
                return;
            }
            if matches!(self.frames.last(), Some(LexFrame::Interpolation(_))) {
                self.close_interpolation(false);
                continue;
            }
            if self.frames.last().is_some_and(is_literal) {
                self.terminate_top_literal();
                continue;
            }
            unreachable!("EOF unwind terminates on Root; no other top frame remains");
        }
    }

    fn scan_unit(&mut self) {
        let lo = self.pos();
        let b = self.peek().expect("scan_unit runs before EOF");
        if let Some(LexFrame::Literal(state)) = self.frames.last() {
            let kind = state.kind;
            let own_hash = state.own_hash;
            let level_hash = state.level_hash;
            if b == b'\n' || b == b'\r' {
                if self.literal_line_break_terminates(level_hash) {
                    self.terminate_top_literal();
                }
                return;
            }
            if b == b'"' {
                if let Some(skip) = self.literal_quote_or_content(own_hash) {
                    self.skip_inline(skip);
                    let (lo, _, tok) = self.pop_literal();
                    self.emit_literal_token(lo, tok);
                }
                return;
            }
            if kind == LiteralKind::Formatted {
                match b {
                    b'{' => {
                        let mut buf = [0u8; 2];
                        let n = self.peek_n(&mut buf);
                        if n == 2 && buf[1] == b'{' {
                            self.skip_inline(2);
                            self.literal_push_char('{');
                        } else {
                            let open = self.pos();
                            self.skip_inline(1);
                            self.flush_format_literal();
                            self.push_frame(LexFrame::Interpolation(InterpolationCtx::new(
                                level_hash, open,
                            )));
                        }
                        return;
                    }
                    b'}' => {
                        let mut buf = [0u8; 2];
                        let n = self.peek_n(&mut buf);
                        if n == 2 && buf[1] == b'}' {
                            self.skip_inline(2);
                            self.literal_push_char('}');
                        } else {
                            let at = self.pos();
                            self.skip_inline(1);
                            let hi = self.pos();
                            let span = self.span(at, hi);
                            self.err(
                                span,
                                "unmatched `}` in format string — write `}}` for a literal brace",
                            );
                        }
                        return;
                    }
                    b'\\' => {
                        let esc_lo = self.pos();
                        if self.scan_literal_escape(esc_lo, level_hash == 0) {
                            self.terminate_top_literal();
                        }
                        return;
                    }
                    _ => {
                        self.literal_copy_char();
                        return;
                    }
                }
            }
            if kind == LiteralKind::Plain && b == b'\\' {
                let esc_lo = self.pos();
                if self.scan_literal_escape(esc_lo, level_hash == 0) {
                    self.terminate_top_literal();
                }
                return;
            }
            self.literal_copy_char();
            return;
        }
        let top_is_root = matches!(self.frames.last(), Some(LexFrame::Root(_)));
        let top_is_interpolation = matches!(self.frames.last(), Some(LexFrame::Interpolation(_)));
        debug_assert!(
            top_is_root || top_is_interpolation,
            "a non-literal frame is Root or an interpolation"
        );

        if b == b'\n' || b == b'\r' {
            if top_is_root {
                let c = self.skip();
                debug_assert_eq!(c, '\n', "skip returns the logical line break");
            } else {
                let level0 = match self.frames.last() {
                    Some(LexFrame::Interpolation(ctx)) => ctx.level_hash == 0,
                    _ => unreachable!("interpolation is current"),
                };
                if level0 {
                    self.terminate_interpolation();
                } else {
                    self.skip();
                }
            }
            return;
        }
        if b == b' ' || b == b'\t' {
            self.skip_inline(1);
            return;
        }
        if b == b'/' {
            let level0 = if top_is_root {
                false
            } else {
                match self.frames.last() {
                    Some(LexFrame::Interpolation(ctx)) => ctx.level_hash == 0,
                    _ => unreachable!("interpolation is current"),
                }
            };
            if self.scan_comment_at(level0) {
                return;
            }
            if let Some(token) = self.punct_token(lo) {
                self.push_token(token);
            }
            return;
        }
        if b == b'"' {
            if top_is_interpolation {
                // Plan B: a quote ends the interpolation window without
                // consuming the quote; the enclosing format body resumes
                // on the same quote under its own delimiter rule.
                self.close_interpolation(false);
                return;
            }
            let HeaderOutcome::Open(header) = scan_literal_header(self, lo, None) else {
                unreachable!("a plain literal header opens from a quote")
            };
            self.push_frame(LexFrame::Literal(new_literal(
                header.kind,
                header.quote,
                header.hash,
                header.hash,
            )));
            return;
        }
        if top_is_interpolation && b == b'{' {
            let at = self.pos();
            self.skip_inline(1);
            let hi = self.pos();
            let span = self.span(at, hi);
            match self.frames.last_mut() {
                Some(LexFrame::Interpolation(ctx)) => {
                    debug_assert!(ctx.brace < u32::MAX, "brace depth fits u32");
                    ctx.brace += 1;
                }
                _ => unreachable!("interpolation is current"),
            }
            self.push_token(Token {
                tok: Tok::LBrace,
                span,
            });
            return;
        }
        if top_is_interpolation && b == b'}' {
            let at = self.pos();
            self.skip_inline(1);
            let brace = match self.frames.last() {
                Some(LexFrame::Interpolation(ctx)) => ctx.brace,
                _ => unreachable!("interpolation is current"),
            };
            if brace == 1 {
                self.close_interpolation(true);
                return;
            }
            let hi = self.pos();
            let span = self.span(at, hi);
            match self.frames.last_mut() {
                Some(LexFrame::Interpolation(ctx)) => {
                    debug_assert!(ctx.brace > 1, "an open interpolation holds a brace");
                    ctx.brace -= 1;
                }
                _ => unreachable!("interpolation is current"),
            }
            self.push_token(Token {
                tok: Tok::RBrace,
                span,
            });
            return;
        }
        if b.is_ascii_digit() {
            let token = self.number_token(lo);
            self.push_token(token);
            return;
        }
        if matches!(self.peek_char(), Some(c) if is_ident_start_char(c)) {
            let word = self.scan_ident();
            debug_assert!(!word.is_empty(), "an identifier scan consumes its head");
            if top_is_interpolation {
                let tok = word_token(word);
                let hi = self.pos();
                let span = self.span(lo, hi);
                self.push_token(Token { tok, span });
                return;
            }
            match scan_literal_header(self, lo, Some(word)) {
                HeaderOutcome::Open(header) => {
                    self.push_frame(LexFrame::Literal(new_literal(
                        header.kind,
                        lo,
                        header.hash,
                        header.hash,
                    )));
                    return;
                }
                HeaderOutcome::Invalid => return,
                HeaderOutcome::NotPrefix => {
                    let tok = word_token(word);
                    let hi = self.pos();
                    let span = self.span(lo, hi);
                    self.push_token(Token { tok, span });
                    return;
                }
            }
        }
        if let Some(token) = self.punct_token(lo) {
            self.push_token(token);
        }
    }

    /// The one cold lex: install Root, scan to EOF, unwind, and emit the
    /// `[len, len]` `Eof`. Diagnostics ride the caller's budget — lex
    /// rows land in it, its overflow bit carries the suppression verdict
    /// (`finish` seals the panel with one summary row).
    pub fn run(mut self, diags: &'a mut DiagBudget) -> LexOutput {
        self.diags = Some(diags);
        debug_assert!(
            self.frames.is_empty(),
            "a fresh lexer has no frames before run installs Root"
        );
        self.frames = vec![LexFrame::Root(RootCtx::new())];
        // one leading U+FEFF BOM is trivia skipped once at scan start;
        // a second or mid-file BOM stays content and diagnoses raw
        let mut bom = [0u8; 3];
        if self.peek_n(&mut bom) == 3 && bom == [0xEF, 0xBB, 0xBF] {
            self.skip_inline(3);
        }
        while !self.is_eof() {
            let before_pos = self.pos();
            let before_frames = self.frames.len();
            self.scan_unit();
            debug_assert!(
                self.pos() > before_pos || self.frames.len() != before_frames,
                "scan unit made no progress at byte {before_pos}"
            );
        }
        self.finish_at_eof();
        debug_assert!(self.is_eof(), "the token loop ends at EOF");
        debug_assert!(
            self.frames.is_empty(),
            "EOF unwind drops every frame including Root"
        );
        let len = self.len();
        let eof_span = self.span(len, len);
        self.toks.push(Token {
            tok: Tok::Eof,
            span: eof_span,
        });
        self.audit_tokens();
        let Lexer {
            src: _,
            cursor,
            line_starts,
            frames,
            toks,
            comments,
            diags: _,
        } = self;
        debug_assert!(frames.is_empty(), "no frame survives the scan");
        debug_assert!(cursor.is_eof(), "the cursor ends at source end");
        LexOutput {
            toks,
            comments,
            line_starts,
        }
    }

    /// The one whole-stream audit: before `run` answers its list it
    /// states what every read of the stream relies on — each token's
    /// span inside the source on char boundaries, the tokens ordered
    /// and non-overlapping, the stream ending in `Eof` at `[len, len]`.
    /// The parser's audit of a received stream is the same wording at
    /// the other boundary.
    fn audit_tokens(&self) {
        let len = self.len();
        for t in &self.toks {
            let (lo, hi) = (t.span.lo as usize, t.span.hi as usize);
            debug_assert!(
                lo <= hi && hi <= len,
                "token span {lo}..{hi} escapes source of {len} bytes"
            );
            debug_assert!(
                self.src.is_char_boundary(lo) && self.src.is_char_boundary(hi),
                "token span {lo}..{hi} is not on char boundaries"
            );
        }
        for pair in self.toks.windows(2) {
            debug_assert!(
                pair[0].span.hi <= pair[1].span.lo,
                "tokens are ordered and non-overlapping: {}..{}",
                pair[0].span.hi,
                pair[1].span.lo
            );
        }
        debug_assert!(
            matches!(
                self.toks.last(),
                Some(Token { tok: Tok::Eof, span })
                    if (span.lo as usize, span.hi as usize) == (len, len)
            ),
            "the stream ends in Eof at [{len}, {len}]"
        );
    }
}
