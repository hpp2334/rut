//! Diagnostics — `Diag { span, message, file }`, one renderer for
//! lexer/parser/resolve/typecheck, raw byte offsets. Rendering works
//! against the raw source text: `\n`, `\r\n`, and lone `\r` are each
//! one line break for line numbers/snippets, spans locate at raw
//! offsets/columns, and U+FEFF stays in place rendered escaped.

use super::source::{line_break_len, raw_line_starts};
use super::span::Span;

/// Most diagnostic rows a renderer prints before the summary row.
pub const DIAG_MAX: usize = 32;
/// Hard cap on the rendered diagnostic text, in bytes.
pub const DIAG_RENDER_MAX_BYTES: usize = 64 * 1024;
/// Maximum display columns of a rendered source snippet.
pub const DIAG_SNIPPET_COLUMNS: usize = 160;
/// Maximum rendered characters of a diagnostic message.
pub const DIAG_MSG_MAX_CHARS: usize = 200;
/// A tab advances to the next multiple of this many display columns.
pub const DIAG_TAB_WIDTH: usize = 4;
/// The one summary row printed when diagnostics are dropped by the cap.
pub const DIAG_SUMMARY: &str = "too many errors — stopped after 32; further errors suppressed";
/// The one root-cause depth refusal — the parser's once-only verdict,
/// exempt from the budget cap (kept past [`DIAG_MAX`]).
pub(crate) const DEEP_MSG: &str = "nesting too deep";

const TRUNCATION_MARKER: &str = "\n… output truncated\n";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Diag {
    pub span: Span,
    pub message: String,
    /// The file the span indexes, as the producer's module name — a pkg
    /// spec, `spec/mod-path`, or a formatter's real path; never a
    /// filesystem path (loaded pkgs deliberately carry none). Between
    /// birth and the compiler's unit-append boundary a compile diag's
    /// `file` carries the raw module file key. `None` = no position to
    /// show (a graph-level structural refusal) or the producer did not
    /// label: the renderer falls back to `line/column`.
    pub file: Option<String>,
}

impl Diag {
    pub fn new(span: Span, message: impl Into<String>) -> Diag {
        Diag {
            span,
            message: message.into(),
            file: None,
        }
    }
    /// Attribute the diag to a file — the label the renderer spells
    /// after the arrow (`--> hello:2:13`).
    pub fn in_file(mut self, f: impl Into<String>) -> Diag {
        self.file = Some(f.into());
        self
    }
}

/// THE ONE BUDGET: a document's panel in progress. Dedup by
/// `(file, span, message)` over the retained rows, cap [`DIAG_MAX`],
/// one overflow bit, the summary row, and the one exemption — the first
/// `nesting too deep` row is kept past the cap (it evicts the last
/// retained row and sets overflow). [`DiagBudget::finish`] appends
/// exactly one [`DIAG_SUMMARY`] row when anything was dropped. The two
/// producers (the lexer and the parser) push through the crate doors —
/// a suppressed row allocates nothing.
#[derive(Debug, Default)]
pub struct DiagBudget {
    rows: Vec<Diag>,
    overflow: bool,
}

impl DiagBudget {
    /// the bound every producer door keeps — stated at each door's
    /// exit: the retained rows never pass [`DIAG_MAX`]
    fn assert_bounded(&self) {
        debug_assert!(
            self.rows.len() <= DIAG_MAX,
            "the budget never retains more than DIAG_MAX rows ({})",
            self.rows.len()
        );
    }

    /// the empty budget
    pub fn new() -> Self {
        DiagBudget {
            rows: Vec::new(),
            overflow: false,
        }
    }

    /// an owned row (the compiler's fold through `Doc::canonical_panel`):
    /// dedup by `(file, span, message)`; a [`DIAG_SUMMARY`] row in the
    /// input sets overflow and is not retained; past the cap a row is
    /// dropped unless it is the exempt depth refusal, which evicts the
    /// last retained row. Answers whether the row was retained.
    pub fn push(&mut self, diag: Diag) -> bool {
        if diag.message == DIAG_SUMMARY {
            self.overflow = true;
            self.assert_bounded();
            return false;
        }
        if self
            .retained_at(
                diag.file.as_deref(),
                diag.span.lo,
                diag.span.hi,
                &diag.message,
            )
            .is_some()
        {
            self.assert_bounded();
            return false;
        }
        if self.rows.len() >= DIAG_MAX {
            if diag.message == DEEP_MSG {
                self.rows.pop();
                self.overflow = true;
                self.rows.push(diag);
                self.assert_bounded();
                return true;
            }
            self.overflow = true;
            self.assert_bounded();
            return false;
        }
        self.rows.push(diag);
        self.assert_bounded();
        true
    }

    /// may a new row still be retained? false once overflowed
    pub fn overflow(&self) -> bool {
        self.overflow
    }

    pub fn rows(&self) -> &[Diag] {
        &self.rows
    }

    /// the finished panel: the retained rows plus exactly one
    /// [`DIAG_SUMMARY`] row when anything was dropped
    pub fn finish(mut self) -> Vec<Diag> {
        if self.overflow {
            self.rows.push(Diag::new(Span::new(0, 0), DIAG_SUMMARY));
        }
        debug_assert!(
            !self.overflow
                || (self.rows.last().is_some_and(|d| d.message == DIAG_SUMMARY)
                    && self.rows[..self.rows.len() - 1]
                        .iter()
                        .all(|d| d.message != DIAG_SUMMARY)),
            "a dropped row leaves exactly one summary row at the panel's end"
        );
        self.rows
    }

    // crate doors — the two producers:

    /// may a new row still be pushed? false once overflowed
    pub(crate) fn open(&self) -> bool {
        !self.overflow
    }

    /// the static-message producer row: exact dedup, the [`DIAG_MAX`]
    /// cap — the first unique row past the cap sets overflow (a
    /// duplicate of a retained row never does)
    pub(crate) fn push_static(&mut self, span: Span, msg: &'static str) -> bool {
        if self.overflow {
            self.assert_bounded();
            return false;
        }
        if self.rows.len() >= DIAG_MAX {
            if self.retained_at(None, span.lo, span.hi, msg).is_some() {
                self.assert_bounded();
                return false;
            }
            self.overflow = true;
            self.assert_bounded();
            return false;
        }
        if self.retained_at(None, span.lo, span.hi, msg).is_some() {
            self.assert_bounded();
            return false;
        }
        self.rows.push(Diag::new(span, msg));
        self.assert_bounded();
        true
    }

    /// the lazy formatted producer row: `make` never runs once the row
    /// cannot be retained — overflowed → no call; full budget + unseen
    /// span → set overflow, no call (no `format!` allocation for a
    /// suppressed row)
    pub(crate) fn push_with(&mut self, span: Span, make: impl FnOnce() -> String) -> bool {
        if self.overflow {
            self.assert_bounded();
            return false;
        }
        if self.rows.len() >= DIAG_MAX {
            let same_span = self
                .rows
                .iter()
                .any(|d| d.span.lo == span.lo && d.span.hi == span.hi);
            if same_span {
                let message = make();
                if self.retained_at(None, span.lo, span.hi, &message).is_some() {
                    self.assert_bounded();
                    return false;
                }
            }
            self.overflow = true;
            self.assert_bounded();
            return false;
        }
        let message = make();
        if self.retained_at(None, span.lo, span.hi, &message).is_some() {
            self.assert_bounded();
            return false;
        }
        self.rows.push(Diag::new(span, message));
        self.assert_bounded();
        true
    }

    /// the exemption: the depth refusal is kept past the cap, evicting
    /// the last retained row and setting overflow. Answers the exempt
    /// row's panel index — the retained row's when the panel already
    /// holds it, else the pushed row's index (its slot after the push,
    /// past an eviction).
    pub(crate) fn push_exempt(&mut self, span: Span, msg: &'static str) -> usize {
        if let Some(idx) = self.retained_at(None, span.lo, span.hi, msg) {
            self.assert_bounded();
            return idx;
        }
        if self.rows.len() >= DIAG_MAX {
            self.rows.pop();
            self.overflow = true;
        }
        self.rows.push(Diag::new(span, msg));
        let idx = self.rows.len() - 1;
        self.assert_bounded();
        idx
    }

    /// the panel index of an exact `(file, span, message)` row already
    /// retained, if any
    fn retained_at(&self, file: Option<&str>, lo: u32, hi: u32, message: &str) -> Option<usize> {
        self.rows.iter().position(|d| {
            d.file.as_deref() == file && d.span.lo == lo && d.span.hi == hi && d.message == message
        })
    }
}

/// Render a diag list against source text: the primary line with its
/// caret span. Used by the CLI, tests, and the demo (the wasm surface
/// returns structured diags; this is the pretty form).
pub fn render_diags(src: &str, diags: &[Diag]) -> String {
    let mut sources = std::collections::BTreeMap::new();
    sources.insert(String::new(), src);
    render_diags_grouped(diags, &sources, None)
}

/// Render a diag list across FILES: diags sort and group by (file,
/// span start) — deterministic multi-file output — and each group
/// renders against its own source text. A diag whose file has no text
/// here renders position-only (the arrow, no snippet/caret). Diags
/// with no file of their own take `default_label` when given (`rut
/// fmt`'s real path); without it they spell `line/column` against the
/// `""` source a single-file caller passed ([`render_diags`]).
pub fn render_diags_grouped(
    diags: &[Diag],
    sources: &std::collections::BTreeMap<String, &str>,
    default_label: Option<&str>,
) -> String {
    // the effective label: the diag's own file, else the default
    // label, else "" — the single-file lane's key
    fn label_of<'a>(d: &'a Diag, default_label: Option<&'a str>) -> &'a str {
        match (&d.file, default_label) {
            (Some(f), _) => f.as_str(),
            (None, Some(l)) => l,
            (None, None) => "",
        }
    }
    let sort_key = |a: &&Diag, b: &&Diag| {
        label_of(a, default_label)
            .cmp(label_of(b, default_label))
            .then(a.span.lo.cmp(&b.span.lo))
            .then(a.span.hi.cmp(&b.span.hi))
            .then(a.message.cmp(&b.message))
    };
    // A canonical panel carries its own overflow marker: skip it as an
    // ordinary row, remember that rows were dropped, and print exactly
    // one trailing summary row.
    let mut dropped = false;
    let mut sorted: Vec<&Diag> = Vec::with_capacity(diags.len());
    for d in diags {
        if d.message == DIAG_SUMMARY {
            dropped = true;
        } else {
            sorted.push(d);
        }
    }
    sorted.sort_by(sort_key);
    sorted.dedup_by(|a, b| {
        label_of(a, default_label) == label_of(b, default_label)
            && a.span.lo == b.span.lo
            && a.span.hi == b.span.hi
            && a.message == b.message
    });
    if sorted.len() > DIAG_MAX {
        dropped = true;
    }
    if dropped {
        // the first root-cause depth refusal always survives the cap
        if let Some(nest_idx) = sorted.iter().position(|d| d.message == "nesting too deep") {
            if nest_idx >= DIAG_MAX {
                let keeper = sorted[nest_idx];
                sorted.truncate(DIAG_MAX - 1);
                sorted.push(keeper);
                sorted.sort_by(sort_key);
            } else {
                sorted.truncate(DIAG_MAX);
            }
        } else {
            sorted.truncate(DIAG_MAX);
        }
    }

    let summary = if dropped {
        Some(format!("error: {DIAG_SUMMARY}\n"))
    } else {
        None
    };
    let reserve = summary.as_ref().map_or(0, String::len);
    let mut out = BoundedOut::new(DIAG_RENDER_MAX_BYTES.saturating_sub(reserve));
    let mut line_tables: std::collections::BTreeMap<String, Vec<usize>> =
        std::collections::BTreeMap::new();
    for d in sorted {
        let file = label_of(d, default_label);
        let mut row = String::new();
        let msg = render_message(&d.message);
        row.push_str("error: ");
        row.push_str(&msg);
        row.push('\n');
        match sources.get(file).copied() {
            None => {
                // no text for this file: position-only — the arrow
                // names the file, no snippet/caret. A file-less diag
                // has no position to show at all: the bare error line
                // is the whole rendering (the graph-level refusals'
                // shape).
                if !file.is_empty() {
                    row.push_str(&format!("  --> {file}\n"));
                }
            }
            Some(src) => {
                let starts = line_tables.entry(file.to_string()).or_insert_with(|| {
                    raw_line_starts(src)
                        .into_iter()
                        .map(|start| start as usize)
                        .collect()
                });
                let loc = locate(src, starts, d.span);
                if file.is_empty() {
                    row.push_str(&format!(
                        "  --> line {}, column {}\n",
                        loc.line_no,
                        loc.col + 1
                    ));
                } else {
                    row.push_str(&format!("  --> {file}:{}:{}\n", loc.line_no, loc.col + 1));
                }
                row.push_str(&format!("{:4} | {}\n", loc.line_no, loc.snippet));
                row.push_str(&format!("{:4} | {}\n", "", loc.caret));
            }
        }
        if !out.push(&row) {
            break;
        }
    }
    if let Some(summary) = summary {
        // room for the summary was reserved before any row was appended
        if out.out.len() + summary.len() <= DIAG_RENDER_MAX_BYTES {
            out.out.push_str(&summary);
        }
    }
    out.out
}

/// The raw content end of the line whose next start is `next_start`: the
/// line-break bytes (`\n`, `\r\n`, or lone `\r`) stay out of snippets.
fn line_content_end(src: &str, next_start: usize) -> usize {
    debug_assert!(
        next_start <= src.len(),
        "next line start {next_start} escapes source of {} bytes",
        src.len()
    );
    if next_start >= 2 && line_break_len(src, next_start - 2) == Some(2) {
        next_start - 2
    } else if next_start >= 1 && line_break_len(src, next_start - 1) == Some(1) {
        next_start - 1
    } else {
        unreachable!("line start {next_start} does not follow a raw line break")
    }
}

struct Located {
    line_no: usize,
    col: usize,
    snippet: String,
    caret: String,
}

fn locate(src: &str, starts: &[usize], span: Span) -> Located {
    let len = src.len();
    let lo = span.lo as usize;
    let hi = span.hi as usize;
    debug_assert!(
        lo <= hi && hi <= len,
        "diag span {}..{} escapes raw source of {len} bytes",
        span.lo,
        span.hi
    );
    debug_assert!(
        src.is_char_boundary(lo) && src.is_char_boundary(hi),
        "diag span {}..{} is not on raw char boundaries",
        span.lo,
        span.hi
    );
    debug_assert!(
        !starts.is_empty() && starts[0] == 0,
        "the raw line table anchors at 0"
    );
    debug_assert!(
        starts.windows(2).all(|w| w[0] < w[1]),
        "raw line starts are strictly increasing"
    );
    let line_idx = starts.partition_point(|&s| s <= lo);
    debug_assert!(line_idx > 0, "line table anchors at 0");
    let line_idx = line_idx - 1;
    let line_start = starts[line_idx];
    debug_assert!(
        src.is_char_boundary(line_start),
        "line start {line_start} is on a raw char boundary"
    );
    let line_end = match starts.get(line_idx + 1) {
        Some(&next_start) => line_content_end(src, next_start),
        None => len,
    };
    debug_assert!(
        line_start <= line_end,
        "line {line_idx} range {line_start}..{line_end} inverts"
    );
    let line = &src[line_start..line_end];
    let line_chars = line.chars().count();
    let col = src[line_start..lo].chars().count();
    let hi_line = hi.min(line_end);
    debug_assert!(
        lo <= hi_line,
        "diag start {lo} sits past the line end {line_end} of line {line_idx}"
    );
    let caret_chars = src[lo..hi_line].chars().count();

    // display columns: tabs advance to the next 4-column stop, controls
    // and BOM escape to printable text; `disps[i]` is the display column
    // at the start of source scalar `i`
    let mut display: Vec<char> = Vec::new();
    let mut disps = Vec::with_capacity(line_chars + 1);
    disps.push(0);
    for c in line.chars() {
        if c == '\t' {
            let adv = DIAG_TAB_WIDTH - (display.len() % DIAG_TAB_WIDTH);
            display.extend(std::iter::repeat_n(' ', adv));
        } else if c == '\u{FEFF}' {
            display.extend("\\u{feff}".chars());
        } else if c.is_control() {
            display.extend(c.escape_default());
        } else {
            display.push(c);
        }
        disps.push(display.len());
    }
    let total_cols = display.len();
    let start_idx = col;
    debug_assert!(start_idx <= line_chars, "column sits past its raw line");
    let end_idx = col + caret_chars;
    debug_assert!(end_idx <= line_chars, "caret range sits past its raw line");
    let caret_start = disps[start_idx];
    let caret_end = disps[end_idx];

    let (win_start, win_end, left_marker, right_marker) = if total_cols <= DIAG_SNIPPET_COLUMNS {
        (0, total_cols, false, false)
    } else {
        let content = DIAG_SNIPPET_COLUMNS - 2;
        let mut ws = caret_start.saturating_sub(content / 2);
        if ws + content > total_cols {
            ws = total_cols - content;
        }
        let we = ws + content;
        (ws, we, ws > 0, we < total_cols)
    };
    let mut snippet = String::new();
    if left_marker {
        snippet.push('…');
    }
    snippet.extend(&display[win_start..win_end]);
    if right_marker {
        snippet.push('…');
    }

    let visible_start = caret_start.clamp(win_start, win_end);
    let visible_end = caret_end.clamp(visible_start, win_end);
    let mut caret_col = visible_start;
    let mut caret_len = visible_end.saturating_sub(visible_start);
    if caret_len == 0 {
        if win_end > win_start && caret_col >= win_end {
            caret_col = win_end - 1;
        }
        caret_len = 1;
    }
    let prefix = usize::from(left_marker) + (caret_col - win_start);
    let caret = format!("{}{}", " ".repeat(prefix), "^".repeat(caret_len));

    Located {
        line_no: line_idx + 1,
        col,
        snippet,
        caret,
    }
}

fn render_message(msg: &str) -> String {
    let mut chars: Vec<char> = Vec::new();
    for c in msg.chars() {
        if c == '\u{FEFF}' {
            chars.extend("\\u{feff}".chars());
        } else if c.is_control() {
            chars.extend(c.escape_default());
        } else {
            chars.push(c);
        }
    }
    if chars.len() > DIAG_MSG_MAX_CHARS {
        chars.truncate(DIAG_MSG_MAX_CHARS);
        chars.push('…');
    }
    chars.into_iter().collect()
}

/// Appends rows up to a byte limit; on overflow it trims to a char
/// boundary, appends the truncation marker, and stops accepting rows.
struct BoundedOut {
    out: String,
    limit: usize,
    stopped: bool,
}

impl BoundedOut {
    fn new(limit: usize) -> Self {
        BoundedOut {
            out: String::new(),
            limit,
            stopped: false,
        }
    }

    fn push(&mut self, s: &str) -> bool {
        if self.stopped {
            return false;
        }
        if self.out.len() + s.len() <= self.limit {
            self.out.push_str(s);
            return true;
        }
        let marker = TRUNCATION_MARKER;
        let target = self.limit.saturating_sub(marker.len());
        if self.out.len() > target {
            let mut cut = target;
            while cut > 0 && !self.out.is_char_boundary(cut) {
                cut -= 1;
            }
            self.out.truncate(cut);
        }
        let avail = target.saturating_sub(self.out.len());
        let mut take = avail.min(s.len());
        while take > 0 && !s.is_char_boundary(take) {
            take -= 1;
        }
        self.out.push_str(&s[..take]);
        if self.out.len() + marker.len() <= self.limit {
            self.out.push_str(marker);
        }
        self.stopped = true;
        false
    }
}
