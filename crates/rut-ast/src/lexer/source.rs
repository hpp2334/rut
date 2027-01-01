//! The text layer — [`Source`], THE immutable raw source: the original
//! text every span indexes plus its raw line geometry, produced once by
//! the lexer's scan over the raw input. Readers borrow through named
//! doors. The `rut-ast` `Doc` pipeline owns a `Source`; nothing above
//! this crate touches the storage by hand.
//!
//! The raw line-break rule lives here, one home for every consumer:
//! `\n`, `\r\n`, and lone `\r` are each one logical line break, and
//! `line_starts` stores the raw offset just past each full break. A
//! pipeline that lays several files side by side owns that layout;
//! nothing here knows a file has neighbors.

/// Is this byte a raw line-break byte (`\n` or `\r`)? The one byte-level
/// predicate; the full rule below owns CRLF pairing.
pub fn is_line_break_byte(b: u8) -> bool {
    b == b'\n' || b == b'\r'
}

/// The raw line-break rule: when a logical line break starts at byte
/// `at`, its raw byte length is `1` for `\n` or lone `\r`, `2` for
/// `\r\n`; `None` otherwise.
pub fn line_break_len(src: &str, at: usize) -> Option<usize> {
    let bytes = src.as_bytes();
    let b = *bytes.get(at)?;
    if !is_line_break_byte(b) {
        return None;
    }
    if b == b'\r' && bytes.get(at + 1) == Some(&b'\n') {
        Some(2)
    } else {
        Some(1)
    }
}

/// Convert a raw byte offset to a `u32` span coordinate; a source
/// larger than 4 GiB is the external size boundary and refuses loudly.
pub(crate) fn offset_u32(v: usize) -> u32 {
    match u32::try_from(v) {
        Ok(u) => u,
        Err(_) => panic!("source offset {v} exceeds a u32 span"),
    }
}

/// The raw line-start table: `[0]`, then one entry just past every raw
/// logical line break (`\n`, `\r\n`, or lone `\r`).
pub fn raw_line_starts(src: &str) -> Vec<u32> {
    let mut starts = vec![0u32];
    let mut i = 0usize;
    while i < src.len() {
        if let Some(len) = line_break_len(src, i) {
            i += len;
            starts.push(offset_u32(i));
        } else {
            i += 1;
        }
    }
    starts
}

/// Count logical raw line breaks in `src` (`\n`, `\r\n`, and lone `\r`
/// each count once).
pub(crate) fn count_line_breaks(src: &str) -> u32 {
    let mut count: u32 = 0;
    let mut i = 0usize;
    while i < src.len() {
        if let Some(len) = line_break_len(src, i) {
            i += len;
            count = count.checked_add(1).expect("line-break count exceeds u32");
        } else {
            i += 1;
        }
    }
    count
}

/// The source every span indexes — ONE file of raw text and its line
/// geometry: `line_starts[i]` is the raw byte where line `i` begins,
/// the table opening at `0`, one entry per raw logical line break
/// (`\n`, `\r\n`, or lone `\r`; a text ending in a line break opens
/// an empty last line — matching the lexer's own table). Constructed
/// from the lex lane ([`Source::new`] consumes the table the scan
/// produced — no extra pass).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Source {
    /// the untouched raw source text
    text: String,
    /// raw byte offset where each line starts (file-local)
    line_starts: Vec<u32>,
}

impl Source {
    /// Assemble from the lex lane's parts — ONE file: the raw text and
    /// the raw line table that scan produced. Invariants (debug lane):
    /// anchored at 0, strictly increasing, in-file, on char boundaries,
    /// each later start just past a raw line break, and the table equal
    /// to a cold raw recount.
    pub fn new(text: String, line_starts: Vec<u32>) -> Source {
        debug_assert!(
            !line_starts.is_empty() && line_starts[0] == 0,
            "the line table anchors at 0"
        );
        debug_assert!(
            line_starts.windows(2).all(|w| w[0] < w[1]),
            "the line table is strictly increasing"
        );
        let len = offset_u32(text.len());
        for &start in &line_starts {
            debug_assert!(
                start <= len,
                "line start {start} escapes source of {len} bytes"
            );
            if start > 0 {
                let at = start as usize;
                debug_assert!(
                    text.is_char_boundary(at),
                    "line start {start} is not a char boundary"
                );
                let prev = text.as_bytes()[at - 1];
                debug_assert!(
                    is_line_break_byte(prev),
                    "line start {start} must follow a raw line-break byte"
                );
                if prev == b'\r' {
                    debug_assert!(
                        at == text.len() || text.as_bytes()[at] != b'\n',
                        "a CRLF line break starts its line after the LF"
                    );
                }
            }
        }
        debug_assert_eq!(
            line_starts,
            raw_line_starts(&text),
            "the line table matches the raw text's logical line breaks exactly"
        );
        Source { text, line_starts }
    }

    /// The file's raw text.
    pub fn text(&self) -> &str {
        &self.text
    }

    /// The file's raw line geometry — byte offset where each line starts.
    pub fn line_starts(&self) -> &[u32] {
        &self.line_starts
    }

    /// The start of the line CONTAINING byte `pos` in the one file.
    /// Binary search over the table (`line_starts[0] == 0` anchors it).
    pub fn line_start_of(&self, pos: u32) -> u32 {
        let ls = &self.line_starts;
        let idx = ls.partition_point(|&p| p <= pos);
        debug_assert!(idx > 0, "line table anchors at 0 so every byte has a line");
        ls[idx - 1]
    }
}
