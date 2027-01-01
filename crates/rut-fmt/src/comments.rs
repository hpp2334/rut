//! Comment reattachment — the policy over the lexer's comment table.
//! Comments are always recorded by the LEXER's one `Comment` table,
//! including comments consumed inside format-string interpolation
//! interiors (the `FormattedString` token holds the interpolation's token
//! window, while every consumed comment lands in the one table); this
//! module reuses the lexer's raw line table and scans no bytes. (The
//! printer consumes interpolation-interior runs with its verbatim
//! format-string slice instead of emitting them separately.) It classifies
//! each recorded comment for the printer:
//!
//! - a run starting on the same source line as the PRECEDING token's
//!   end is **trailing** — printed after that element's final token on
//!   the same output line;
//! - otherwise it is **own-line** — printed on its own line at the
//!   current indent, before the element it precedes.
//!
//! Runs arrive in source order; the printer consumes them strictly
//! positionally (`passed` cursor), so comment ORDER is never reordered.
//! Ownership follows the smallest syntactic container: trailing runs
//! stay on their preceding token, own-line runs in a gap stay at the
//! enclosing list/block/arm level before the next sibling, and a
//! container drains everything inside its span before its closer — no
//! following sibling's `begin_el` can steal a previous container's
//! comments.

use rut_ast::lexer::token::{Comment, Token};

/// One comment (or a consecutive block-comment) as reattached.
#[derive(Clone, Debug)]
pub struct CommentRun {
    /// raw byte start of the comment MARKER (`//` or `/*`)
    pub lo: u32,
    /// byte end — past the comment's last char, BEFORE a line `//`'s
    /// newline; block comments end after the closing `*/`
    pub hi: u32,
    /// true when the comment starts on the same source line the
    /// PRECEDING lexed token ended on (a trailing comment);
    /// the file's first gap has no preceding token — always false there
    pub trailing: bool,
}

fn line_of(line_starts: &[u32], off: u32) -> usize {
    debug_assert!(
        !line_starts.is_empty() && line_starts[0] == 0,
        "the lexer line table anchors at 0"
    );
    let idx = line_starts.partition_point(|&s| s <= off);
    debug_assert!(idx > 0, "line table anchors at 0 so every byte has a line");
    idx - 1
}

/// Reattach the artifact's recorded comments as printer runs. `toks`
/// and `line_starts` must be the lexer's own output over the same raw
/// text — spans and fixed line starts index the raw source.
pub fn runs_from_comments(
    comments: &[Comment],
    toks: &[Token],
    line_starts: &[u32],
) -> Vec<CommentRun> {
    let mut runs = Vec::new();
    // gap identity: the number of tokens fully before the comment — two
    // comments between the same token pair share a gap. Only the FIRST
    // run in a gap can be trailing (deterministic; later comments on
    // that line fall own-line and reattach cleanly on their own lines).
    let mut last_gap = usize::MAX;
    for c in comments {
        let gap = toks.partition_point(|t| t.span.hi <= c.span.lo);
        let first = gap != last_gap;
        last_gap = gap;
        let trailing = first
            && gap > 0
            && line_of(line_starts, toks[gap - 1].span.hi) == line_of(line_starts, c.span.lo);
        runs.push(CommentRun {
            lo: c.span.lo,
            hi: c.span.hi,
            trailing,
        });
    }
    runs
}
