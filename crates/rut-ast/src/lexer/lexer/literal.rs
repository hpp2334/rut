//! Literal vocabulary, the one header rule, plain literal state, escapes,
//! and literal token finalization. `LiteralState` is plain data — scanning
//! lives on `Lexer`, and the body rules are shared across the three kinds:
//! delimiter/hash/level handling is common, Raw skips escapes entirely,
//! Formatted adds `{{`/`}}` and `{` interpolation openers, and Plain and
//! Formatted share the one escape scanner with the fixed six-digit `\u`
//! escape.

use super::super::token::{FPart, FormattedStringTok, Tok};
use super::frames::LexFrame;
use super::Lexer;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum LiteralKind {
    Plain,
    Raw,
    Formatted,
}

pub(super) struct LiteralState {
    pub(super) kind: LiteralKind,
    pub(super) lo: usize,
    pub(super) own_hash: usize,
    pub(super) level_hash: usize,
    pub(super) out: LiteralOut,
    pub(super) parts: Vec<FPart>,
}

pub(super) struct LiteralHeader {
    pub(super) kind: LiteralKind,
    pub(super) hash: usize,
    pub(super) quote: usize,
}

pub(super) enum HeaderOutcome {
    NotPrefix,
    Invalid,
    Open(LiteralHeader),
}

/// Construct a literal state. `own_hash` is the delimiter hash level and
/// `level_hash` is the newline/escape level (the literal's own hash).
pub(super) fn new_literal(
    kind: LiteralKind,
    lo: usize,
    own_hash: usize,
    level_hash: usize,
) -> LiteralState {
    LiteralState {
        kind,
        lo,
        own_hash,
        level_hash,
        out: LiteralOut::new(),
        parts: Vec::new(),
    }
}

/// The ONE literal header rule:
/// - `"` opens a Plain literal at hash 0;
/// - `r` + `#*` + `"` opens a Raw literal at hash n;
/// - `f` + `#*` + `"` opens a Formatted literal at hash n.
///
/// A malformed prefix consumes its hash run and emits one diagnostic; the
/// caller emits no word token for it.
pub(super) fn scan_literal_header(lx: &mut Lexer, lo: usize, word: Option<&str>) -> HeaderOutcome {
    let Some(word) = word else {
        debug_assert_eq!(
            lx.peek(),
            Some(b'"'),
            "a plain literal header starts at its opening quote"
        );
        lx.skip_inline(1);
        return HeaderOutcome::Open(LiteralHeader {
            kind: LiteralKind::Plain,
            hash: 0,
            quote: lo,
        });
    };
    let kind = match word {
        "r" => LiteralKind::Raw,
        "f" => LiteralKind::Formatted,
        _ => return HeaderOutcome::NotPrefix,
    };
    if !matches!(lx.peek(), Some(b'"' | b'#')) {
        return HeaderOutcome::NotPrefix;
    }
    let mut n = 0usize;
    while lx.peek() == Some(b'#') {
        lx.skip_inline(1);
        n += 1;
    }
    if lx.peek() != Some(b'"') {
        let hi = lx.pos();
        let span = lx.span(lo, hi);
        lx.err_with(span, || {
            if n <= 8 {
                format!(
                    "expected `\"` after `{word}{}` to open the string literal",
                    &"########"[..n]
                )
            } else {
                format!(
                    "expected `\"` after `{word}` with {n} `#` hashes to open the string literal"
                )
            }
        });
        return HeaderOutcome::Invalid;
    }
    let quote = lx.pos();
    lx.skip_inline(1);
    HeaderOutcome::Open(LiteralHeader {
        kind,
        hash: n,
        quote,
    })
}

/// Push one format part, allocating only a single slot on the first push.
pub(super) fn push_part(state: &mut LiteralState, part: FPart) {
    if state.parts.is_empty() {
        state.parts.reserve_exact(1);
    }
    state.parts.push(part);
}

/// Flush a format string's pending literal chunk into its parts list.
pub(super) fn flush_lit(state: &mut LiteralState) {
    debug_assert_eq!(
        state.kind,
        LiteralKind::Formatted,
        "only a format literal carries parts"
    );
    if !state.out.is_empty() {
        let lit = state.out.take();
        push_part(state, FPart::Lit(lit));
    }
}

/// The opener byte offset of a literal state.
pub(super) fn literal_lo(state: &LiteralState) -> usize {
    state.lo
}

/// The unterminated-literal message owned by the literal kind.
pub(super) fn literal_unterminated(state: &LiteralState) -> &'static str {
    match state.kind {
        LiteralKind::Plain => "unterminated string literal",
        LiteralKind::Raw => "unterminated raw string literal",
        LiteralKind::Formatted => "unterminated format string",
    }
}

/// Finalize a popped literal state into its token.
pub(super) fn finish_literal(state: &mut LiteralState) -> Tok {
    match state.kind {
        LiteralKind::Plain => Tok::Str(state.out.take()),
        LiteralKind::Raw => Tok::RawStr(state.out.take()),
        LiteralKind::Formatted => {
            flush_lit(state);
            Tok::FormattedString(FormattedStringTok {
                parts: std::mem::take(&mut state.parts),
            })
        }
    }
}

pub(super) struct LiteralOut {
    out: String,
}

impl LiteralOut {
    pub(super) fn new() -> LiteralOut {
        LiteralOut { out: String::new() }
    }

    pub(super) fn is_empty(&self) -> bool {
        self.out.is_empty()
    }

    pub(super) fn push_char(&mut self, c: char) {
        self.out.push(c);
    }

    pub(super) fn take(&mut self) -> String {
        std::mem::take(&mut self.out)
    }
}

/// Display one unknown escape target with a single leading backslash:
/// named single-char spellings (`\t`, `\n`, `\r`, `\0`), control code
/// points as `\u{...}`, and printable scalars verbatim (`\q`).
fn render_escape(c: char) -> String {
    match c {
        '\n' => "\\n".into(),
        '\r' => "\\r".into(),
        '\t' => "\\t".into(),
        '\0' => "\\0".into(),
        '\\' => "\\\\".into(),
        c if c.is_control() || c == '\u{feff}' => format!("\\u{{{:x}}}", c as u32),
        c => format!("\\{c}"),
    }
}

/// Decode one escape beginning at `esc_lo` (`src[esc_lo] == '\\'`) into
/// `out`. Returns `true` when the escape scan stops at a raw line break
/// under level-0 policy (the line break is not consumed; the caller
/// terminates the owning literal).
fn scan_escape(lx: &mut Lexer, out: &mut LiteralOut, esc_lo: usize, level0: bool) -> bool {
    debug_assert_eq!(lx.pos(), esc_lo, "escape scan starts at its backslash");
    debug_assert_eq!(lx.peek(), Some(b'\\'), "escape scan expects a backslash");
    lx.skip_inline(1);
    if lx.is_eof() {
        let span = lx.span(esc_lo, lx.pos());
        lx.err(span, "unterminated escape");
        return false;
    }
    if lx.at_line_break() {
        if level0 {
            return true;
        }
        let c = lx.skip();
        debug_assert_eq!(c, '\n', "skip returns the logical line break");
        let span = lx.span(esc_lo, lx.pos());
        lx.err_with(span, || format!("unknown escape `{}`", render_escape('\n')));
        out.push_char('\n');
        return false;
    }
    let b = lx.peek().expect("not at end");
    match b {
        b't' => {
            lx.skip_inline(1);
            out.push_char('\t');
        }
        b'n' => {
            lx.skip_inline(1);
            out.push_char('\n');
        }
        b'r' => {
            lx.skip_inline(1);
            out.push_char('\r');
        }
        b'b' => {
            lx.skip_inline(1);
            out.push_char('\u{8}');
        }
        b'f' => {
            lx.skip_inline(1);
            out.push_char('\u{c}');
        }
        b'\\' => {
            lx.skip_inline(1);
            out.push_char('\\');
        }
        b'"' => {
            lx.skip_inline(1);
            out.push_char('"');
        }
        b'u' => {
            lx.skip_inline(1);
            let hex_lo = lx.pos();
            let mut count = 0usize;
            while count < 6 {
                match lx.peek() {
                    Some(c) if c.is_ascii_hexdigit() => {
                        lx.skip_inline(1);
                        count += 1;
                    }
                    _ => break,
                }
            }
            if count < 6 {
                let span = lx.span(esc_lo, lx.pos());
                lx.err(span, "invalid \\u escape — expected six hex digits");
                return false;
            }
            let hex_hi = lx.pos();
            let hex = lx.slice(hex_lo..hex_hi);
            debug_assert_eq!(hex.len(), 6, "a six-digit \\u escape spans six bytes");
            let span = lx.span(esc_lo, hex_hi);
            let val = match u32::from_str_radix(hex, 16) {
                Ok(v) => v,
                Err(_) => unreachable!("validated six hex digits parse as u32: {hex:?}"),
            };
            if (0xD800..=0xDFFF).contains(&val) {
                lx.err_with(span, || {
                    format!("invalid \\u escape — surrogate '{hex}' is not a Unicode scalar value")
                });
            } else if let Some(c) = char::from_u32(val) {
                out.push_char(c);
            } else {
                lx.err(span, "invalid \\u escape — out of range");
            }
        }
        _ if b < 0x80 => {
            lx.skip_inline(1);
            let span = lx.span(esc_lo, lx.pos());
            lx.err_with(span, || {
                format!("unknown escape `{}`", render_escape(b as char))
            });
        }
        _ => {
            let c = lx.skip();
            let span = lx.span(esc_lo, lx.pos());
            lx.err_with(span, || format!("unknown escape `{}`", render_escape(c)));
        }
    }
    false
}

impl Lexer<'_> {
    /// Append one decoded character to the current top literal's output.
    pub(super) fn literal_push_char(&mut self, c: char) {
        match self.frames.last_mut() {
            Some(LexFrame::Literal(state)) => state.out.push_char(c),
            _ => unreachable!("a literal char belongs to a literal frame"),
        }
    }

    /// Flush the pending literal chunk of the current Formatted literal.
    pub(super) fn flush_format_literal(&mut self) {
        match self.frames.last_mut() {
            Some(LexFrame::Literal(state)) => flush_lit(state),
            _ => unreachable!("a format literal chunk belongs to a literal frame"),
        }
    }

    /// Shared `"`+hash rule over the current literal body: closing skip
    /// length when the delimiter closes, otherwise consumes the quote
    /// plus shorter hash run into the literal output and returns None.
    /// The delimiter check reads at most `own_hash` bytes past the quote
    /// (level 0 never scans `#` bytes at all).
    pub(super) fn literal_quote_or_content(&mut self, own_hash: usize) -> Option<usize> {
        if own_hash == 0 {
            return Some(1);
        }
        let quote = self.pos();
        if self.has_hashes_at(quote + 1, own_hash) {
            return Some(1 + own_hash);
        }
        let bytes = self.src.as_bytes();
        let mut run = 0usize;
        while run < own_hash && bytes.get(quote + 1 + run) == Some(&b'#') {
            run += 1;
        }
        self.skip_inline(1 + run);
        self.literal_push_char('"');
        for _ in 0..run {
            self.literal_push_char('#');
        }
        None
    }

    /// Shared literal line-break rule: level 0 signals termination
    /// (true, no consumption), level >= 1 consumes the raw line break as
    /// `\n` in the current literal's output.
    pub(super) fn literal_line_break_terminates(&mut self, level_hash: usize) -> bool {
        if level_hash == 0 {
            return true;
        }
        let c = self.skip();
        debug_assert_eq!(c, '\n', "skip returns the logical line break");
        self.literal_push_char('\n');
        false
    }

    /// Copy one non-line-break scalar into the current literal's output.
    pub(super) fn literal_copy_char(&mut self) {
        let c = self.skip();
        debug_assert!(
            c != '\n' && c != '\r',
            "the line-break branch owns raw line breaks"
        );
        self.literal_push_char(c);
    }

    /// Scan one escape in the current Plain/Formatted literal. The output
    /// buffer is temporarily moved out of the literal while the escape
    /// scanner calls back into `&mut Lexer`.
    pub(super) fn scan_literal_escape(&mut self, esc_lo: usize, level0: bool) -> bool {
        let mut out = match self.frames.last_mut() {
            Some(LexFrame::Literal(state)) => {
                debug_assert!(
                    matches!(state.kind, LiteralKind::Plain | LiteralKind::Formatted),
                    "escapes occur only in Plain and Formatted literals"
                );
                std::mem::replace(&mut state.out, LiteralOut::new())
            }
            _ => unreachable!("escapes occur only in a literal frame"),
        };
        let terminate = scan_escape(self, &mut out, esc_lo, level0);
        match self.frames.last_mut() {
            Some(LexFrame::Literal(state)) => state.out = out,
            _ => unreachable!("the escaped literal frame is still current"),
        }
        terminate
    }

    /// Pop the current literal frame and finalize its token, opener, and
    /// unterminated message. Called only at a literal boundary.
    pub(super) fn pop_literal(&mut self) -> (usize, &'static str, Tok) {
        let frame = match self.frames.pop() {
            Some(frame) => frame,
            None => unreachable!("the current literal is on the stack"),
        };
        let LexFrame::Literal(mut state) = frame else {
            unreachable!("pop_literal pops a literal frame")
        };
        let lo = literal_lo(&state);
        let msg = literal_unterminated(&state);
        let tok = finish_literal(&mut state);
        (lo, msg, tok)
    }
}
