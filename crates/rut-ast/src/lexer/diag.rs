//! Diagnostics — `Diag { span, message, file }`, one renderer for
//! lexer/parser/resolve/typecheck, byte offsets.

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
                let src = strip_bom(src);
                let starts = line_tables
                    .entry(file.to_string())
                    .or_insert_with(|| line_starts(src));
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

/// Strip the one leading U+FEFF canonicalization removes, so columns and
/// snippets are BOM-free even if a caller hands over raw input.
fn strip_bom(src: &str) -> &str {
    src.strip_prefix('\u{FEFF}').unwrap_or(src)
}

fn line_starts(src: &str) -> Vec<usize> {
    let mut starts = vec![0];
    for (i, b) in src.bytes().enumerate() {
        if b == b'\n' {
            starts.push(i + 1);
        }
    }
    starts
}

struct Located {
    line_no: usize,
    col: usize,
    snippet: String,
    caret: String,
}

fn locate(src: &str, starts: &[usize], span: Span) -> Located {
    let len = src.len();
    let mut lo = (span.lo as usize).min(len);
    while lo > 0 && !src.is_char_boundary(lo) {
        lo -= 1;
    }
    let mut hi = (span.hi as usize).min(len).max(lo);
    while hi > lo && !src.is_char_boundary(hi) {
        hi -= 1;
    }
    let line_idx = starts.partition_point(|&s| s <= lo).saturating_sub(1);
    let line_start = starts[line_idx];
    let line_end = starts
        .get(line_idx + 1)
        .map(|&s| s.saturating_sub(1))
        .unwrap_or(len)
        .clamp(line_start, len);
    let line = &src[line_start..line_end];
    let line_chars = line.chars().count();
    let col = src[line_start..lo].chars().count();
    let hi_line = hi.min(line_end).max(lo);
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
    let start_idx = col.min(line_chars);
    let end_idx = (col + caret_chars).min(line_chars);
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
