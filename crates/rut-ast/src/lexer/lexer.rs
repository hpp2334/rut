//! Lexer — one explicit frame machine over the source bytes. The frame
//! stack carries the literal/interpolation contexts (`Normal`,
//! `PlainString`, `RawString`, `FStrBody`, `Interpolation`); the one
//! `run` loop consumes one unit from the top frame and pushes/pops
//! frames explicitly — no recursive string helper chain. Handles
//! `f"..."` interpolation token windows, `r"..."` raw strings,
//! hash-leveled multi-line raw and format strings (`r#"..."#`,
//! `f#"..."#` — the hash count is the multi-line opt-in AND the
//! quote-embedding level; level 0 stays newline-terminated), maximal
//! munch with a longest-match table, and the bracket depth budget (C3 —
//! exceeding it is a Diag, never a host crash).

use std::borrow::Cow;

use super::diag::{Diag, DIAG_MAX};
use super::span::{Span, MAX_DEPTH};
use super::token::{Comment, FPart, FStrTok, FloatSuffix, IntSuffix, InterpolationTok, Tok, Token};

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

/// One literal frame's kind — only for the unterminated diagnostic and
/// the depth-base restore on unwind.
#[derive(Clone, Copy)]
enum LitKind {
    Plain,
    Raw,
    FStr,
}

impl LitKind {
    fn unterminated(self) -> &'static str {
        match self {
            LitKind::Plain => "unterminated string literal",
            LitKind::Raw => "unterminated raw string literal",
            LitKind::FStr => "unterminated format string",
        }
    }
}

enum LexCtx {
    Normal,
    PlainString {
        lo: usize,
        out: String,
        depth_base: u32,
    },
    RawString {
        lo: usize,
        hash: usize,
        bytes: Vec<u8>,
        depth_base: u32,
    },
    FStrBody {
        lo: usize,
        hash: usize,
        parts: Vec<FPart>,
        lit: String,
        /// a depth-budget overflow inside this literal suppresses its
        /// unterminated row (one root cause, one row)
        overflowed: bool,
        depth_base: u32,
    },
    Interpolation {
        open: usize,
        /// brace nesting including the outer `{` (1 at top level)
        brace: u32,
        tokens: Vec<Token>,
        depth_base: u32,
    },
}

/// the frame action from one step of the machine.
enum Act {
    Keep,
    Push(LexCtx),
    Drop,
}

/// the owning literal of the current frame (the outermost literal
/// whose source extent encloses the current bytes).
#[derive(Clone, Copy)]
struct Owner {
    at: OwnerPos,
    kind: LitKind,
    hash: usize,
    lo: usize,
    depth_base: u32,
    suppress: bool,
}

#[derive(Clone, Copy)]
enum OwnerPos {
    Current,
    Stack(usize),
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
    frames: Vec<LexCtx>,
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
            frames: Vec::new(),
            diag_overflow: false,
        }
    }

    /// Record the line just opened: called AFTER advancing past a `\n`
    /// (`self.pos` is the byte the new line begins at). Every newline
    /// the scan consumes goes through this — strings, comments,
    /// interpolations included — so the table matches a cold recount
    /// exactly.
    fn note_line(&mut self) {
        self.line_starts.push(self.pos as u32);
    }

    /// Consume one byte, noting the line it opens when it is `\n`.
    fn advance(&mut self) -> u8 {
        let b = self.src[self.pos];
        self.pos += 1;
        if b == b'\n' {
            self.note_line();
        }
        b
    }

    fn span(&self, lo: usize) -> Span {
        Span::new(lo as u32, self.pos as u32)
    }

    fn peek(&self) -> u8 {
        *self.src.get(self.pos).unwrap_or(&0)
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

    fn err(&mut self, span: Span, msg: impl Into<String>) {
        let diag = Diag::new(span, msg);
        if self.diags.iter().any(|d| d == &diag) {
            return;
        }
        let is_nest = diag.message == "nesting too deep";
        if self.diag_overflow {
            if is_nest && !self.diags.iter().any(|d| d.message == "nesting too deep") {
                self.diags.push(diag);
            }
            return;
        }
        if self.diags.len() < DIAG_MAX {
            self.diags.push(diag);
            return;
        }
        if is_nest && !self.diags.iter().any(|d| d.message == "nesting too deep") {
            self.diags.push(diag);
        }
        self.diag_overflow = true;
    }

    /// Record the comment the scanner just skipped, `lo` at its marker
    /// and `self.pos` at its end (`\n`-exclusive for lines, past `*/`
    /// for closed blocks, EOF for unterminated ones). Called from both
    /// skip sites ONLY when collecting — the token stream never moves.
    fn note_comment(&mut self, lo: usize) {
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
        self.comments.push(Comment {
            span: Span::new(lo as u32, hi as u32),
            doc,
        });
    }

    /// Emit a completed literal token into the current frame's parent
    /// (an interpolation's token list) or the top-level stream.
    fn emit_child(&mut self, tok: Tok, span: Span) {
        if let Some(LexCtx::Interpolation { tokens, .. }) = self.frames.last_mut() {
            tokens.push(Token { tok, span });
        } else {
            self.toks.push(Token { tok, span });
        }
    }

    fn run(&mut self) {
        self.frames.push(LexCtx::Normal);
        while let Some(mut ctx) = self.frames.pop() {
            let act = match &mut ctx {
                LexCtx::Normal => self.step_normal(),
                LexCtx::PlainString { .. } => self.step_plain(&mut ctx),
                LexCtx::RawString { .. } => self.step_raw(&mut ctx),
                LexCtx::FStrBody { .. } => self.step_fstr(&mut ctx),
                LexCtx::Interpolation { .. } => self.step_interp(&mut ctx),
            };
            match act {
                Act::Keep => self.frames.push(ctx),
                Act::Push(child) => {
                    if self.frames.len() as u32 + 1 >= MAX_DEPTH {
                        self.report_depth_at(self.span(self.pos));
                        self.frames.push(ctx);
                    } else {
                        self.frames.push(ctx);
                        self.frames.push(child);
                    }
                }
                Act::Drop => {}
            }
        }
        let lo = self.pos;
        self.toks.push(Token {
            tok: Tok::Eof,
            span: Span::new(lo as u32, lo as u32),
        });
    }

    // ---- per-frame steps ----

    fn step_normal(&mut self) -> Act {
        if self.at_end() {
            return Act::Drop;
        }
        let lo = self.pos;
        match self.peek() {
            b' ' | b'\t' => {
                self.pos += 1;
                Act::Keep
            }
            b'\n' => {
                self.advance();
                Act::Keep
            }
            b'/' if self.peek2() == b'/' || self.peek2() == b'*' => {
                self.scan_comment(false);
                Act::Keep
            }
            b'"' => {
                self.pos += 1;
                Act::Push(LexCtx::PlainString {
                    lo,
                    out: String::new(),
                    depth_base: self.depth,
                })
            }
            b'\'' => {
                if let Some(tok) = self.scan_char_literal() {
                    let span = self.span(lo);
                    self.toks.push(Token { tok, span });
                }
                Act::Keep
            }
            b'0'..=b'9' => {
                let tok = self.scan_number(lo);
                let span = self.span(lo);
                self.toks.push(Token { tok, span });
                Act::Keep
            }
            _ if self.at_ident_start() => self.step_normal_word(lo),
            _ => {
                if let Some(tok) = self.scan_punct(lo) {
                    let span = self.span(lo);
                    self.toks.push(Token { tok, span });
                }
                Act::Keep
            }
        }
    }

    fn step_normal_word(&mut self, lo: usize) -> Act {
        let word = self.scan_ident();
        match word.as_str() {
            "r" if self.peek() == b'"' || self.peek() == b'#' => {
                if let Some(hash) = self.lex_str_prefix(lo, "r") {
                    return Act::Push(LexCtx::RawString {
                        lo,
                        hash,
                        bytes: Vec::new(),
                        depth_base: self.depth,
                    });
                }
                Act::Keep
            }
            "f" if self.peek() == b'"' || self.peek() == b'#' => {
                if let Some(hash) = self.lex_str_prefix(lo, "f") {
                    return Act::Push(LexCtx::FStrBody {
                        lo,
                        hash,
                        parts: Vec::new(),
                        lit: String::new(),
                        overflowed: false,
                        depth_base: self.depth,
                    });
                }
                Act::Keep
            }
            "true" => {
                let span = self.span(lo);
                self.toks.push(Token {
                    tok: Tok::Bool(true),
                    span,
                });
                Act::Keep
            }
            "false" => {
                let span = self.span(lo);
                self.toks.push(Token {
                    tok: Tok::Bool(false),
                    span,
                });
                Act::Keep
            }
            w => {
                let span = self.span(lo);
                self.toks.push(Token {
                    tok: Tok::Ident(w.to_string()),
                    span,
                });
                Act::Keep
            }
        }
    }

    fn step_plain(&mut self, ctx: &mut LexCtx) -> Act {
        let lo = match ctx {
            LexCtx::PlainString { lo, .. } => *lo,
            _ => unreachable!(),
        };
        let owner = self.owner_of(ctx);
        let owner_hash = owner.map(|o| o.hash).unwrap_or(0);
        if self.at_end() {
            let o = owner.expect("a plain string has an owning literal");
            self.terminate_owner(ctx, o);
            return Act::Drop;
        }
        let b = self.peek();
        if b == b'\n' {
            if owner_hash == 0 {
                let o = owner.expect("a plain string has an owning literal");
                self.terminate_owner(ctx, o);
                return Act::Drop;
            }
            self.advance();
            if let LexCtx::PlainString { out, .. } = ctx {
                out.push('\n');
            }
            return Act::Keep;
        }
        match b {
            b'"' => {
                self.pos += 1;
                let span = self.span(lo);
                let tok = finish_literal(ctx).expect("plain string token");
                self.emit_child(tok, span);
                Act::Drop
            }
            b'\\' => {
                let esc_lo = self.pos;
                let level0 = owner_hash == 0;
                let terminate = {
                    let LexCtx::PlainString { out, .. } = ctx else {
                        unreachable!()
                    };
                    self.lex_escape_into(out, esc_lo, level0)
                };
                if terminate {
                    let o = owner.expect("a plain string has an owning literal");
                    self.terminate_owner(ctx, o);
                    return Act::Drop;
                }
                Act::Keep
            }
            _ => {
                let LexCtx::PlainString { out, .. } = ctx else {
                    unreachable!()
                };
                self.copy_literal_char(out, lo);
                Act::Keep
            }
        }
    }

    fn step_raw(&mut self, ctx: &mut LexCtx) -> Act {
        let (lo, hash) = match ctx {
            LexCtx::RawString { lo, hash, .. } => (*lo, *hash),
            _ => unreachable!(),
        };
        let owner = self.owner_of(ctx).expect("raw string owns itself");
        if self.at_end() {
            self.terminate_owner(ctx, owner);
            return Act::Drop;
        }
        let b = self.peek();
        if b == b'\n' {
            if hash == 0 {
                self.terminate_owner(ctx, owner);
                return Act::Drop;
            }
            self.advance();
            if let LexCtx::RawString { bytes, .. } = ctx {
                bytes.push(b'\n');
            }
            return Act::Keep;
        }
        if b == b'"' {
            if hash == 0 {
                self.pos += 1;
                let span = self.span(lo);
                let tok = finish_literal(ctx).expect("raw token");
                self.emit_child(tok, span);
                return Act::Drop;
            }
            let run = self.hash_run_at(self.pos + 1);
            if run >= hash {
                self.pos += 1 + hash;
                let span = self.span(lo);
                let tok = finish_literal(ctx).expect("raw token");
                self.emit_child(tok, span);
                return Act::Drop;
            }
            self.pos += 1;
            if let LexCtx::RawString { bytes, .. } = ctx {
                bytes.push(b'"');
                bytes.extend(std::iter::repeat_n(b'#', run));
            }
            self.pos += run;
            return Act::Keep;
        }
        self.advance();
        if let LexCtx::RawString { bytes, .. } = ctx {
            bytes.push(b);
        }
        Act::Keep
    }

    fn step_fstr(&mut self, ctx: &mut LexCtx) -> Act {
        let (lo, hash) = match ctx {
            LexCtx::FStrBody { lo, hash, .. } => (*lo, *hash),
            _ => unreachable!(),
        };
        let owner = self.owner_of(ctx).expect("format string owns itself");
        if self.at_end() {
            self.terminate_owner(ctx, owner);
            return Act::Drop;
        }
        let b = self.peek();
        if b == b'\n' {
            if hash == 0 {
                self.terminate_owner(ctx, owner);
                return Act::Drop;
            }
            self.advance();
            if let LexCtx::FStrBody { lit, .. } = ctx {
                lit.push('\n');
            }
            return Act::Keep;
        }
        match b {
            b'"' => {
                if hash == 0 {
                    self.pos += 1;
                    let span = self.span(lo);
                    let tok = finish_literal(ctx).expect("format token");
                    self.emit_child(tok, span);
                    return Act::Drop;
                }
                let run = self.hash_run_at(self.pos + 1);
                if run >= hash {
                    self.pos += 1 + hash;
                    let span = self.span(lo);
                    let tok = finish_literal(ctx).expect("format token");
                    self.emit_child(tok, span);
                    return Act::Drop;
                }
                self.pos += 1;
                if let LexCtx::FStrBody { lit, .. } = ctx {
                    lit.push('"');
                    lit.extend(std::iter::repeat_n('#', run));
                }
                self.pos += run;
                Act::Keep
            }
            b'{' if self.peek2() == b'{' => {
                self.pos += 2;
                if let LexCtx::FStrBody { lit, .. } = ctx {
                    lit.push('{');
                }
                Act::Keep
            }
            b'}' if self.peek2() == b'}' => {
                self.pos += 2;
                if let LexCtx::FStrBody { lit, .. } = ctx {
                    lit.push('}');
                }
                Act::Keep
            }
            b'}' => {
                let at = self.pos;
                self.pos += 1;
                self.err(
                    Span::new(at as u32, self.pos as u32),
                    "unmatched `}` in format string — write `}}` for a literal brace",
                );
                Act::Keep
            }
            b'{' => {
                let open = self.pos;
                self.pos += 1;
                let depth_base = if let LexCtx::FStrBody {
                    parts,
                    lit,
                    depth_base,
                    ..
                } = ctx
                {
                    if !lit.is_empty() {
                        parts.push(FPart::Lit(std::mem::take(lit)));
                    }
                    *depth_base
                } else {
                    unreachable!()
                };
                Act::Push(LexCtx::Interpolation {
                    open,
                    brace: 1,
                    tokens: Vec::new(),
                    depth_base,
                })
            }
            b'\\' => {
                let esc_lo = self.pos;
                let level0 = hash == 0;
                let terminate = {
                    let LexCtx::FStrBody { lit, .. } = ctx else {
                        unreachable!()
                    };
                    self.lex_escape_into(lit, esc_lo, level0)
                };
                if terminate {
                    self.terminate_owner(ctx, owner);
                    return Act::Drop;
                }
                Act::Keep
            }
            _ => {
                let LexCtx::FStrBody { lit, .. } = ctx else {
                    unreachable!()
                };
                self.copy_literal_char(lit, lo);
                Act::Keep
            }
        }
    }

    fn step_interp(&mut self, ctx: &mut LexCtx) -> Act {
        let owner = self
            .owner_of(ctx)
            .expect("an interpolation sits inside a format string");
        let brace = match ctx {
            LexCtx::Interpolation { brace, .. } => *brace,
            _ => unreachable!(),
        };
        if self.at_end() {
            self.close_interp(ctx, false);
            return Act::Drop;
        }
        let c = self.peek();
        if c == b'\n' {
            if owner.hash == 0 {
                self.terminate_owner(ctx, owner);
                return Act::Drop;
            }
            self.advance();
            return Act::Keep;
        }
        if c == b' ' || c == b'\t' {
            self.pos += 1;
            return Act::Keep;
        }
        if c == b'/' && (self.peek2() == b'/' || self.peek2() == b'*') {
            self.scan_comment(owner.hash == 0);
            return Act::Keep;
        }
        if c == b'"' {
            let has_tokens =
                matches!(ctx, LexCtx::Interpolation { tokens, .. } if !tokens.is_empty());
            if brace == 1
                && has_tokens
                && self.hash_run_at(self.pos + 1) >= owner.hash
                && !self.plain_string_closes_at(self.pos)
            {
                self.close_interp(ctx, false);
                return Act::Drop;
            }
            let lo = self.pos;
            self.pos += 1;
            return Act::Push(LexCtx::PlainString {
                lo,
                out: String::new(),
                depth_base: self.depth,
            });
        }
        if c == b'{' {
            let at = self.pos;
            self.pos += 1;
            if let LexCtx::Interpolation { brace, tokens, .. } = ctx {
                *brace += 1;
                self.bracket_enter(at);
                tokens.push(Token {
                    tok: Tok::LBrace,
                    span: Span::new(at as u32, self.pos as u32),
                });
            }
            return Act::Keep;
        }
        if c == b'}' {
            let at = self.pos;
            self.pos += 1;
            let span = Span::new(at as u32, self.pos as u32);
            if brace == 1 {
                self.close_interp(ctx, true);
                return Act::Drop;
            }
            self.depth = self.depth.saturating_sub(1);
            if let LexCtx::Interpolation { brace, tokens, .. } = ctx {
                *brace -= 1;
                tokens.push(Token {
                    tok: Tok::RBrace,
                    span,
                });
            }
            return Act::Keep;
        }
        let mut pushed: Option<Token> = None;
        if c == b'\'' {
            let lo = self.pos;
            if let Some(tok) = self.scan_char_literal() {
                let span = self.span(lo);
                pushed = Some(Token { tok, span });
            }
        } else if c.is_ascii_digit() {
            let lo = self.pos;
            let tok = self.scan_number(lo);
            let span = self.span(lo);
            pushed = Some(Token { tok, span });
        } else if self.at_ident_start() {
            let lo = self.pos;
            let word = self.scan_ident();
            let tok = match word.as_str() {
                "true" => Tok::Bool(true),
                "false" => Tok::Bool(false),
                w => Tok::Ident(w.to_string()),
            };
            let span = self.span(lo);
            pushed = Some(Token { tok, span });
        } else {
            let lo = self.pos;
            if let Some(tok) = self.scan_punct(lo) {
                let span = self.span(lo);
                pushed = Some(Token { tok, span });
            }
        }
        if let (Some(tok), LexCtx::Interpolation { tokens, .. }) = (pushed, ctx) {
            tokens.push(tok);
        }
        Act::Keep
    }

    /// Close the current interpolation: append its token window to the
    /// parent format body. A `}` closer gives a brace-inclusive span;
    /// otherwise the span stops at the last token (or the `{` itself)
    /// and the parser diagnoses the missing `}`.
    fn close_interp(&mut self, ctx: &mut LexCtx, closed: bool) {
        let LexCtx::Interpolation {
            open,
            tokens,
            depth_base,
            ..
        } = ctx
        else {
            unreachable!()
        };
        let hi = if closed {
            self.pos as u32
        } else {
            tokens.last().map(|t| t.span.hi).unwrap_or(*open as u32 + 1)
        };
        let span = Span::new(*open as u32, hi);
        let tokens = std::mem::take(tokens);
        self.depth = *depth_base;
        let interp = InterpolationTok { span, tokens };
        if let Some(LexCtx::FStrBody { parts, .. }) = self.frames.last_mut() {
            parts.push(FPart::Interpolation(interp));
        }
    }

    // ---- shared literal helpers ----

    fn owner_of(&self, ctx: &LexCtx) -> Option<Owner> {
        for (i, f) in self.frames.iter().enumerate().rev() {
            match f {
                LexCtx::FStrBody {
                    hash,
                    lo,
                    overflowed,
                    depth_base,
                    ..
                } => {
                    return Some(Owner {
                        at: OwnerPos::Stack(i),
                        kind: LitKind::FStr,
                        hash: *hash,
                        lo: *lo,
                        depth_base: *depth_base,
                        suppress: *overflowed,
                    })
                }
                LexCtx::RawString {
                    hash,
                    lo,
                    depth_base,
                    ..
                } => {
                    return Some(Owner {
                        at: OwnerPos::Stack(i),
                        kind: LitKind::Raw,
                        hash: *hash,
                        lo: *lo,
                        depth_base: *depth_base,
                        suppress: false,
                    })
                }
                LexCtx::PlainString { lo, depth_base, .. } => {
                    return Some(Owner {
                        at: OwnerPos::Stack(i),
                        kind: LitKind::Plain,
                        hash: 0,
                        lo: *lo,
                        depth_base: *depth_base,
                        suppress: false,
                    })
                }
                LexCtx::Normal | LexCtx::Interpolation { .. } => {}
            }
        }
        match ctx {
            LexCtx::FStrBody {
                hash,
                lo,
                overflowed,
                depth_base,
                ..
            } => Some(Owner {
                at: OwnerPos::Current,
                kind: LitKind::FStr,
                hash: *hash,
                lo: *lo,
                depth_base: *depth_base,
                suppress: *overflowed,
            }),
            LexCtx::RawString {
                hash,
                lo,
                depth_base,
                ..
            } => Some(Owner {
                at: OwnerPos::Current,
                kind: LitKind::Raw,
                hash: *hash,
                lo: *lo,
                depth_base: *depth_base,
                suppress: false,
            }),
            LexCtx::PlainString { lo, depth_base, .. } => Some(Owner {
                at: OwnerPos::Current,
                kind: LitKind::Plain,
                hash: 0,
                lo: *lo,
                depth_base: *depth_base,
                suppress: false,
            }),
            LexCtx::Normal | LexCtx::Interpolation { .. } => None,
        }
    }

    fn terminate_owner(&mut self, ctx: &mut LexCtx, owner: Owner) {
        let tok = match owner.at {
            OwnerPos::Current => finish_literal(ctx).expect("current literal token"),
            OwnerPos::Stack(i) => {
                while self.frames.len() > i + 1 {
                    self.frames.pop();
                }
                let mut owner_ctx = self.frames.pop().expect("owner frame is live");
                finish_literal(&mut owner_ctx).expect("owner literal token")
            }
        };
        self.depth = owner.depth_base;
        let span = Span::new(owner.lo as u32, self.pos as u32);
        if !owner.suppress {
            self.err(span, owner.kind.unterminated());
        }
        self.emit_child(tok, span);
    }

    /// Copy one non-newline, non-escape character from the literal body
    /// into `out` (full UTF-8 sequence on success).
    fn copy_literal_char(&mut self, out: &mut String, lit_lo: usize) {
        let start = self.pos;
        let b = self.src[start];
        if b < 0x80 {
            self.pos += 1;
            out.push(b as char);
            return;
        }
        let len = utf8_len(b);
        let end = start + len;
        if end > self.src.len() {
            self.pos = self.src.len();
            let span = self.span(lit_lo);
            self.err(span, "invalid UTF-8 in string literal");
            return;
        }
        self.pos = end;
        out.push_str(&String::from_utf8_lossy(&self.src[start..end]));
    }

    /// Decode one escape beginning at `esc_lo` (`self.src[esc_lo] == b'\\'`),
    /// appending the decoded character to `out`. Returns `true` when a
    /// level-0 backslash-newline terminated the literal (the newline is
    /// not consumed; the caller pops the owning literal).
    fn lex_escape_into(&mut self, out: &mut String, esc_lo: usize, level0: bool) -> bool {
        self.pos = esc_lo + 1;
        if self.at_end() {
            self.err(self.span(esc_lo), "unterminated escape");
            return false;
        }
        let b = self.peek();
        if b == b'\n' {
            if level0 {
                return true;
            }
            self.advance();
            self.err(
                self.span(esc_lo),
                format!("unknown escape `\\{}`", render_char('\n')),
            );
            out.push('\n');
            return false;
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
                if self.peek() != b'{' {
                    self.err(self.span(esc_lo), "expected `{` after \\u");
                    return false;
                }
                self.pos += 1;
                let start = self.pos;
                loop {
                    if self.at_end() {
                        self.err(self.span(esc_lo), "unterminated \\u{...} escape");
                        return false;
                    }
                    let c = self.peek();
                    if c == b'}' {
                        break;
                    }
                    if c == b'\n' {
                        if level0 {
                            return true;
                        }
                        self.advance();
                        continue;
                    }
                    self.pos += 1;
                }
                let hex = &self.src[start..self.pos];
                self.pos += 1; // the closing `}`
                let span = Span::new(esc_lo as u32, self.pos as u32);
                if hex.is_empty() {
                    self.err(span, "invalid \\u{...} escape — no hex digits");
                } else if !hex.iter().all(u8::is_ascii_hexdigit) {
                    self.err(span, "invalid \\u{...} escape — not hexadecimal");
                } else if hex.len() > 6 {
                    self.err(span, "invalid \\u{...} escape — more than six hex digits");
                } else {
                    let text = std::str::from_utf8(hex).unwrap_or("");
                    let val = u32::from_str_radix(text, 16).unwrap_or(u32::MAX);
                    if (0xD800..=0xDFFF).contains(&val) {
                        self.err(
                            span,
                            format!(
                                "invalid \\u{{...}} escape — surrogate '{text}' is not a Unicode scalar value"
                            ),
                        );
                    } else if let Some(c) = char::from_u32(val) {
                        out.push(c);
                    } else {
                        self.err(span, "invalid \\u{...} escape — out of range");
                    }
                }
            }
            _ if b < 0x80 => {
                self.pos += 1;
                self.err(
                    self.span(esc_lo),
                    format!("unknown escape `\\{}`", render_char(b as char)),
                );
            }
            _ => match self.current_char() {
                Some((c, len)) => {
                    self.pos += len;
                    self.err(
                        self.span(esc_lo),
                        format!("unknown escape `\\{}`", render_char(c)),
                    );
                }
                None => {
                    self.pos += 1;
                    self.err(
                        self.span(esc_lo),
                        format!("unknown escape `\\{}`", render_invalid_byte(b)),
                    );
                }
            },
        }
        false
    }

    /// Skip one comment at `self.pos` through the one comment scanner.
    /// At level 0 a block comment stops BEFORE its first raw newline
    /// (the owning literal's newline transition does the rest); all
    /// other comments consume their full extent, noting every line.
    fn scan_comment(&mut self, level0: bool) {
        let lo = self.pos;
        match comment_at(self.src, lo) {
            Some(CommentScan::Line { end }) => {
                self.pos = end;
                self.note_comment(lo);
            }
            Some(CommentScan::Block { end, closed }) => {
                if level0 {
                    if let Some(rel) = self.src[lo..end].iter().position(|&b| b == b'\n') {
                        self.pos = lo + rel;
                        return;
                    }
                }
                self.pos += 2;
                while self.pos < end {
                    self.advance();
                }
                if closed {
                    self.pos += 2;
                } else {
                    self.err(self.span(lo), "unterminated block comment");
                }
                self.note_comment(lo);
            }
            None => {}
        }
    }

    /// `'` in normal/interpolation token position: character literals do
    /// not exist. Consume through the closing `'` on the same line (or
    /// just the opener), emit one diagnostic, and return a `Str` token
    /// carrying the quoted text so the parser does not pile on a second
    /// missing-expression row.
    fn scan_char_literal(&mut self) -> Option<Tok> {
        const MSG: &str = "character literals do not exist — write a double-quoted string \"x\" or string::from_code(n)";
        let lo = self.pos;
        let mut j = lo + 1;
        while j < self.src.len() && self.src[j] != b'\n' {
            if self.src[j] == b'\'' {
                let inner = String::from_utf8_lossy(&self.src[lo + 1..j]).into_owned();
                self.pos = j + 1;
                let span = Span::new(lo as u32, self.pos as u32);
                self.err(span, MSG);
                return Some(Tok::Str(inner));
            }
            if self.src[j] == b'\\' && j + 1 < self.src.len() && self.src[j + 1] != b'\n' {
                j += 2;
                continue;
            }
            j += 1;
        }
        self.pos = lo + 1;
        self.err(Span::new(lo as u32, self.pos as u32), MSG);
        None
    }

    /// At `self.pos`, can a plain-string literal opened here close on
    /// this line (honoring backslash escapes)? Decides whether a `"`
    /// inside an interpolation is a nested string token or the enclosing
    /// format literal's closer.
    fn plain_string_closes_at(&self, start: usize) -> bool {
        let mut j = start + 1;
        while j < self.src.len() {
            match self.src[j] {
                b'\n' => return false,
                b'\\' => {
                    if j + 1 < self.src.len() && self.src[j + 1] != b'\n' {
                        j += 2;
                    } else {
                        return false;
                    }
                }
                b'"' => return true,
                _ => j += 1,
            }
        }
        false
    }

    fn scan_ident(&mut self) -> String {
        let start = self.pos;
        while let Some((c, len)) = self.current_char() {
            if !is_ident_continue_char(c) {
                break;
            }
            self.pos += len;
        }
        String::from_utf8_lossy(&self.src[start..self.pos]).to_string()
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

    fn hash_run_at(&self, start: usize) -> usize {
        let mut n = 0usize;
        while self.src.get(start + n) == Some(&b'#') {
            n += 1;
        }
        n
    }

    fn report_depth_at(&mut self, span: Span) {
        if !self.depth_reported {
            self.depth_reported = true;
            self.err(span, "nesting too deep");
        }
    }

    fn bracket_enter(&mut self, lo: usize) {
        self.depth += 1;
        if self.depth > MAX_DEPTH && !self.depth_reported {
            self.report_depth_at(self.span(lo));
            self.mark_literal_overflow();
        }
    }

    /// A depth overflow inside a format literal makes that literal
    /// suppress its "unterminated" row — the depth row is the root.
    fn mark_literal_overflow(&mut self) {
        for f in &mut self.frames {
            if let LexCtx::FStrBody { overflowed, .. } = f {
                *overflowed = true;
            }
        }
    }

    fn scan_number(&mut self, lo: usize) -> Tok {
        let mut is_float = false;
        if self.peek() == b'0' && matches!(self.peek2(), b'x' | b'X' | b'b' | b'B' | b'o' | b'O') {
            let radix = match self.peek2() {
                b'x' | b'X' => 16,
                b'o' | b'O' => 8,
                _ => 2,
            };
            self.pos += 2;
            let start = self.pos;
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
                return Tok::Int(0, None);
            }
            let value = match u64::from_str_radix(&digits, radix) {
                Ok(v) => v,
                Err(_) => {
                    self.err(self.span(lo), "integer literal out of range");
                    0
                }
            };
            let sfx = self.try_int_suffix();
            if self.next_is_ident_continue() {
                self.err(self.span(lo), "invalid numeric suffix");
            }
            return Tok::Int(value, sfx);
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
            Tok::Float(f.to_bits(), sfx)
        } else {
            let v = match raw.parse::<u64>() {
                Ok(v) => v,
                Err(_) => {
                    self.err(self.span(lo), "integer literal out of range");
                    0
                }
            };
            let sfx = self.try_int_suffix();
            if self.next_is_ident_continue() {
                self.err(self.span(lo), "invalid numeric suffix");
            }
            Tok::Int(v, sfx)
        }
    }

    fn next_is_ident_continue(&self) -> bool {
        matches!(self.current_char(), Some((c, _)) if is_ident_continue_char(c))
    }

    /// Does `text` match at `self.pos` and finish on an identifier boundary?
    /// A suffix only matches its full name: `10uint8x` is an invalid suffix,
    /// never `10uint8` plus a stray `x` token.
    fn suffix_matches(&self, text: &str) -> bool {
        if !self.src[self.pos..].starts_with(text.as_bytes()) {
            return false;
        }
        let end = self.pos + text.len();
        !matches!(
            decode_char_at(self.src, end),
            Some((c, _)) if is_ident_continue_char(c)
        )
    }

    fn try_int_suffix(&mut self) -> Option<IntSuffix> {
        for (text, sfx) in [
            ("uint8", IntSuffix::U8),
            ("uint16", IntSuffix::U16),
            ("uint32", IntSuffix::U32),
            ("uint64", IntSuffix::U64),
            ("int8", IntSuffix::I8),
            ("int16", IntSuffix::I16),
            ("int32", IntSuffix::I32),
            ("int64", IntSuffix::I64),
        ] {
            if self.suffix_matches(text) {
                self.pos += text.len();
                return Some(sfx);
            }
        }
        None
    }

    fn try_float_suffix(&mut self) -> Option<FloatSuffix> {
        for (text, sfx) in [("float32", FloatSuffix::F32), ("float64", FloatSuffix::F64)] {
            if self.suffix_matches(text) {
                self.pos += text.len();
                return Some(sfx);
            }
        }
        None
    }

    fn scan_punct(&mut self, lo: usize) -> Option<Tok> {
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
            return None;
        };
        self.pos += text.len();
        match tok {
            Tok::LParen | Tok::LBrace | Tok::LBracket => self.bracket_enter(lo),
            Tok::RParen | Tok::RBrace | Tok::RBracket => {
                self.depth = self.depth.saturating_sub(1);
            }
            _ => {}
        }
        Some(tok)
    }
}

/// Finish the top literal frame into its token (flush the decoded
/// literal chunks in order).
fn finish_literal(ctx: &mut LexCtx) -> Option<Tok> {
    match ctx {
        LexCtx::PlainString { out, .. } => Some(Tok::Str(std::mem::take(out))),
        LexCtx::RawString { bytes, .. } => Some(Tok::RawStr(
            String::from_utf8_lossy(&std::mem::take(bytes)).into_owned(),
        )),
        LexCtx::FStrBody { parts, lit, .. } => {
            if !lit.is_empty() {
                parts.push(FPart::Lit(std::mem::take(lit)));
            }
            Some(Tok::FStr(FStrTok {
                parts: std::mem::take(parts),
            }))
        }
        LexCtx::Normal | LexCtx::Interpolation { .. } => None,
    }
}

/// Longest-match table: 4+ char ops first.
const LONGEST_MATCH: &[(&[u8], Tok)] = &[
    (b"<<=", Tok::ShlEq),
    (b">>=", Tok::ShrEq),
    (b"<<", Tok::Shl),
    (b">>", Tok::Shr),
    (b"->", Tok::Arrow),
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

/// The comment grammar's ONE home — the main scan, the interpolation
/// trivia skip and the splice's gap walk all ask it, so the splice's
/// window never disagrees with a cold lex about where a comment opens
/// or whether it closed. A comment opens at byte `i` when the pair
/// there is `//` or `/*`; the verdict carries the CONTENT end (the
/// newline for a line comment — the newline itself not included; the
/// `*` of `*/` for a block one) and, for blocks, whether the comment
/// CLOSED (a `/*` with no `*/` stays open — an open comment holds every
/// position past its opener).
pub(in crate::lexer) enum CommentScan {
    Line { end: usize },
    Block { end: usize, closed: bool },
}

pub(in crate::lexer) fn comment_at(src: &[u8], i: usize) -> Option<CommentScan> {
    match (src.get(i), src.get(i + 1)) {
        (Some(b'/'), Some(b'/')) => {
            let mut j = i + 2;
            while j < src.len() && src[j] != b'\n' {
                j += 1;
            }
            Some(CommentScan::Line { end: j })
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
