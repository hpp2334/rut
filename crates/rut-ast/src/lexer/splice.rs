//! The token splice — the token stream's edit lane, the `Doc`
//! pipeline's lane (rut-ast's `Doc` is the consumer; nothing above
//! rut-ast touches the token storage). One edit in, one WINDOWED
//! relex out: the window starts at a line boundary that is not inside
//! a construct — a multi-line or unterminated literal, or a comment
//! that spans the line start (the old stream knows the literal
//! extents; a byte scan over the token gaps finds the comments) — an
//! edit inside or at such a construct backs the window to its own
//! start, relexes the fresh text, and splices where the fresh tail
//! CONVERGES with the old suffix (same kinds, spans equal after the
//! length delta). The result is exactly the cold lex of the edited
//! text — the `splice ≡ cold lex` law, property-tested over the
//! corpus (`tests/splice_props.rs`).

use super::diag::Diag;
use super::lexer::{comment_at, lex_normalized, lex_window, CommentScan};
use super::source::{Edit, Source};
use super::token::{FPart, Tok, Token};

/// The dirty token range the splice reports: `[start, end)` indexes
/// into the POST-splice stream — the tokens whose content came from
/// the relexed window (everything outside the range is the untouched
/// prefix or the delta-shifted suffix). `window_lo` is the byte the
/// relex window opened at — a line start, or a construct's own start
/// when the line start sat inside it (a multi-line literal or a
/// comment; 0 for a full relex). Together they draw the reuse-unit
/// line for the `Doc` pipeline: tokens before the window are
/// byte-identical text (items built purely from them survive),
/// everything at/after was relexed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TokenChange {
    /// first dirty token index (into the spliced stream)
    pub start: usize,
    /// one past the last dirty token
    pub end: usize,
    /// the byte the relex window opened at (post-edit coordinates;
    /// always ≤ the edit's start, so old-text spans compare directly)
    pub window_lo: u32,
}

/// Splice ONE [`Edit`] into a token stream over the edited [`Source`].
/// `toks` is the pre-edit stream (its spans index the pre-edit text);
/// `src` is the POST-edit source (text + line geometry already
/// maintained); `e` is the change between them. On return `toks` is
/// the full lex of `src.text()` — same shape and order a cold
/// [`lex_normalized`] would have produced — and the dirty range is
/// reported.
pub fn splice_tokens(toks: &mut Vec<Token>, src: &Source, e: &Edit) -> TokenChange {
    let text = src.text();
    let start = e.start as usize;
    let old_end = e.old_end as usize;
    // a structurally impossible edit (or no stream at all): the safe
    // outcome is a full relex — window = the whole file. The check is
    // new-text-shaped: the edit's inserted region must fit (`start` is
    // an old coordinate and may legitimately sit past the new length —
    // a tail deletion does exactly that)
    if toks.is_empty() || start > old_end || start + e.text.len() > text.len() {
        let (fresh, _, _, _) = lex_normalized(text, false);
        let end = fresh.len();
        *toks = fresh;
        return TokenChange {
            start: 0,
            end,
            window_lo: 0,
        };
    }

    // ── the window start ──
    // the last token starting at or before the edit (the edit may cut
    // INTO it), then that line's start — pulled back to the earliest
    // construct holding that position. A token holds it when it spans
    // the position (a multi-line literal) or ENDS at it while open —
    // an unterminated literal runs to EOF, so an edit at or after the
    // last token's end is an edit inside that token. A token start and
    // a comment opener are where a cold lex enters the construct; a
    // position strictly inside one never is.
    let anchor = toks.partition_point(|t| t.span.lo <= e.start);
    let anchor_lo = if anchor > 0 {
        toks[anchor - 1].span.lo as usize
    } else {
        0
    };
    let mut ws = src.line_start_of(anchor_lo as u32) as usize;
    if let Some(t) = toks
        .iter()
        .find(|t| t.span.lo < ws as u32 && (ws as u32) <= t.span.hi)
    {
        ws = t.span.lo as usize;
    }
    // comments are not tokens: the gaps between tokens hold nothing
    // but whitespace and comments (every other byte lexed into the
    // tokens around them), so a byte scan sees every opener — the
    // earliest one holding the line start pulls the window onto itself
    let mut gap_lo = 0usize;
    for t in toks.iter() {
        if gap_lo > ws {
            break;
        }
        if let Some(lo) = comment_holding(text, gap_lo, (t.span.lo as usize).min(text.len()), ws) {
            ws = lo;
            break;
        }
        gap_lo = (t.span.hi as usize).min(text.len());
    }
    if gap_lo <= ws {
        if let Some(lo) = comment_holding(text, gap_lo, text.len(), ws) {
            ws = lo;
        }
    }

    // ── the pieces ──
    // the kept prefix: tokens fully before the window (their text is
    // untouched, their spans still index it)
    let prefix = toks.partition_point(|t| t.span.hi <= ws as u32);
    // the old suffix: tokens starting at or past the edit's end — the
    // bytes they cover are byte-identical in the new text, shifted by
    // the length delta (hole tokens inside an FStr shift with it)
    let suffix_from = toks.partition_point(|t| t.span.lo < e.old_end);
    let delta = e.text.len() as i64 - (old_end - start) as i64;

    // ── the relex ──
    // `doc_start` rides the window's position: a BOM sequence mid-file
    // is content (the cold lex sees it as a word token), only byte 0
    // may skip
    let (mut fresh, _, _) = lex_window(&text[ws..], ws == 0);
    for t in &mut fresh {
        shift_token(t, ws as i64);
    }
    // convergence: the fresh tail must equal the shifted suffix. The
    // window opens at a lex point and the text past the edit is
    // unchanged, so this always holds; verifying (not trusting) keeps
    // the law unconditional — a miss degrades to a full relex, which
    // is still ≡ cold.
    let suffix_len = toks.len() - suffix_from;
    let converged = match fresh.len().checked_sub(suffix_len) {
        Some(k) => {
            let mut expect = toks[suffix_from..].to_vec();
            for t in &mut expect {
                shift_token(t, delta);
            }
            fresh[k..] == expect[..]
        }
        None => false,
    };
    if !converged {
        let (whole, _, _, _) = lex_normalized(text, false);
        let end = whole.len();
        *toks = whole;
        return TokenChange {
            start: 0,
            end,
            window_lo: 0,
        };
    }
    let k = fresh.len() - suffix_len;

    // ── the splice ──
    let mut tail: Vec<Token> = toks.drain(suffix_from..).collect();
    for t in &mut tail {
        shift_token(t, delta);
    }
    toks.truncate(prefix);
    toks.extend_from_slice(&fresh[..k]);
    toks.extend(tail);
    // the fresh tokens land at the truncate point — `prefix`, unless
    // the drained suffix reached UNDER it (the append-at-EOF corner:
    // the old Eof counts as kept prefix and rides the shifted tail at
    // once, so the drain already shortened the stream past `prefix`)
    let landed = prefix.min(suffix_from);
    TokenChange {
        start: landed,
        end: landed + k,
        window_lo: ws as u32,
    }
}

/// Move a token — and the hole tokens riding an `FStr` interior — by
/// `by` bytes (a suffix shift by the edit's length delta, or a window
/// lift onto absolute positions; both recurse the same way).
pub(in crate::lexer) fn shift_token(t: &mut Token, by: i64) {
    t.span.lo = (t.span.lo as i64 + by) as u32;
    t.span.hi = (t.span.hi as i64 + by) as u32;
    if let Tok::FStr(f) = &mut t.tok {
        for part in &mut f.parts {
            if let FPart::Hole(hole) = part {
                for h in hole {
                    shift_token(h, by);
                }
            }
        }
    }
}

/// Lift one file's COLD lex onto the doc's address space: every token
/// (f-string hole tokens included) and every diag span moves by `base`,
/// the byte where the file's text starts. The multi-file cold parse's
/// per-file step — the lexer always lexes a file on its own buffer
/// (slice-relative), and the doc lays the files out afterward.
pub(crate) fn lift_lex(toks: &mut [Token], diags: &mut [Diag], base: u32) {
    for t in toks {
        shift_token(t, base as i64);
    }
    for d in diags {
        d.span.lo += base;
        d.span.hi += base;
    }
}

/// The comment holding `ws` inside one gap of the old stream — its
/// opener's offset. A gap holds nothing but whitespace and comments
/// (every other byte lexed into the tokens around it), so the walk
/// asks the LEXER's one comment routine at each byte — the same
/// grammar a cold lex runs, one home, never a second spelling. A line
/// comment never holds a line start (it dies at its newline); a
/// closed block comment holds the positions inside it; an OPEN one
/// holds every position past its opener to the text's end — the
/// edit-at-EOF inside it included.
fn comment_holding(text: &str, lo: usize, hi: usize, ws: usize) -> Option<usize> {
    let b = text.as_bytes();
    let mut i = lo;
    while i < hi {
        match comment_at(b, i) {
            Some(CommentScan::Line { end, .. }) => {
                // a line comment ends at its newline (or the text's
                // end, open) — no line start is ever inside it
                i = end;
            }
            Some(CommentScan::Block { end, closed }) => {
                let holds = if closed {
                    i < ws && ws < end + 2
                } else {
                    i < ws
                };
                if holds {
                    return Some(i);
                }
                i = if closed { end + 2 } else { b.len() };
            }
            None => i += 1,
        }
    }
    None
}
