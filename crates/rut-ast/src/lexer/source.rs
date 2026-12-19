//! The text layer — [`Edit`], the first-struct change, [`FileSrc`], and
//! [`Source`], THE editable source: the normalized text every span
//! indexes plus its line geometry, maintained together through edits.
//! One splice per edit; readers borrow through named doors. The
//! `rut-ast` `Doc` pipeline owns a `Source` and rides
//! [`Source::edit`] + [`super::splice::splice_tokens`] on the way to a
//! new tree — nothing above this crate touches the storage by hand.
//!
//! A source is one or more FILES on one address space: each file keeps
//! its own buffer and line table (never joined onto its neighbor's
//! bytes) and starts one byte past the previous file's end — THE SEAM.
//! No byte is stored there; the gap keeps a file's end-of-file position
//! (its `Eof` token sits at `[len, len)`) clear of the next file's
//! first token, so `Source::file_of` can always say which file a byte
//! belongs to. A single-file source (the editor's) has no seam: its
//! file sits at 0. Multi-file sources are cold artifacts — the one-file
//! doors refuse them.

use super::span::Span;

/// One change to a [`Source`]: replace the byte range
/// `[start, old_end)` with `text` (an insertion has `start ==
/// old_end`, a deletion has `text == ""`). Positions are byte offsets
/// into the PRE-edit (normalized) text and must sit on char
/// boundaries — [`Edit::between`] guarantees that; a wire adapter
/// constructing edits by hand owes the same.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Edit {
    /// the replaced range's first byte (old-text coordinates)
    pub start: u32,
    /// the replaced range's one-past-last byte (old-text coordinates)
    pub old_end: u32,
    /// the replacement text (spliced in at `start`)
    pub text: String,
}

impl Edit {
    /// The diff helper: the minimal edit turning `old` into `new` —
    /// the common prefix and suffix (snapped to char boundaries;
    /// byte-equal prefixes may stop mid-character) leave one replaced
    /// middle. This is the wire adapter's lane: host text arrives, the
    /// shell diffs, ONE edit carries the change.
    pub fn between(old: &str, new: &str) -> Edit {
        let (ob, nb) = (old.as_bytes(), new.as_bytes());
        let min = ob.len().min(nb.len());
        // the common prefix, snapped down to a char boundary on both
        // sides (the bytes agree up to `start`, so a boundary in one is
        // a boundary in the other)
        let mut start = 0usize;
        while start < min && ob[start] == nb[start] {
            start += 1;
        }
        while start > 0 && (!old.is_char_boundary(start) || !new.is_char_boundary(start)) {
            start -= 1;
        }
        // the common suffix, capped so it never eats the prefix
        // region, then snapped down the same way
        let mut suffix = 0usize;
        while suffix < min - start && ob[ob.len() - 1 - suffix] == nb[nb.len() - 1 - suffix] {
            suffix += 1;
        }
        while suffix > 0
            && (!old.is_char_boundary(ob.len() - suffix)
                || !new.is_char_boundary(nb.len() - suffix))
        {
            suffix -= 1;
        }
        Edit {
            start: start as u32,
            old_end: (ob.len() - suffix) as u32,
            text: new[start..nb.len() - suffix].to_string(),
        }
    }
}

/// One source file handed to [`crate::Doc::parse_files`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FileSrc {
    /// the file's key in the doc — what [`crate::Doc::file_of`] answers
    /// for its bytes and what [`crate::Doc::file_span`] looks a file up
    /// by
    pub key: String,
    /// the file's text (either line ending; the lex lane normalizes)
    pub src: String,
}

/// The source every span indexes — one or more files of LF-normalized
/// text on one address space, each with its line geometry: for a file,
/// `line_starts[i]` is the byte where line `i` begins (doc-absolute),
/// the first file's table opening at `0`, one entry per newline (a text
/// ending in `\n` opens an empty last line — matching the lexer's own
/// table). Constructed from the lex lane (`Source::push_file` and
/// [`Source::new`] consume the table the scan produced — no extra
/// pass), maintained by [`Source::edit`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Source {
    /// one row per file, ascending by `base`; row 0 sits at base 0
    files: Vec<FileText>,
    /// `line_bases[i]` — the doc line where `files[i]`'s line 0 sits
    line_bases: Vec<u32>,
}

/// One file's normalized text at its place in the doc's address space.
#[derive(Clone, Debug, PartialEq, Eq)]
struct FileText {
    /// the file's key — what [`Source::file_of`] answers for its bytes
    key: String,
    /// the byte where this file's text begins
    base: u32,
    /// the normalized text (LF only — the lex lane's normalization)
    text: String,
    /// byte offset where each line of THIS file starts — doc-absolute
    line_starts: Vec<u32>,
}

/// The one-file doors' refusal: a multi-file doc is a cold artifact.
const SOLO_MSG: &str = "a multi-file doc is a cold artifact — the editor edits a file";

impl Source {
    /// Assemble from the lex lane's parts: the normalized text and the
    /// line table that scan produced — ONE file, keyed `""`, sitting at
    /// byte 0.
    pub fn new(text: String, line_starts: Vec<u32>) -> Source {
        let mut src = Source::empty();
        src.push_file(String::new(), text, line_starts);
        src
    }

    /// A source with no files yet — [`Source::push_file`] fills it. The
    /// multi-file cold parse's starting point.
    pub(crate) fn empty() -> Source {
        Source {
            files: Vec::new(),
            line_bases: Vec::new(),
        }
    }

    /// Append the NEXT file and answer the byte where its text begins:
    /// the first file sits at 0, every later one at the previous file's
    /// end + 1 — THE SEAM (an address, never a stored byte). Takes the
    /// lexer's FILE-RELATIVE line table and stores it lifted onto the
    /// doc's address space, so the grammar's line predicate reads one
    /// absolute table whichever file the tokens came from.
    pub(crate) fn push_file(
        &mut self,
        key: String,
        text: String,
        mut line_starts: Vec<u32>,
    ) -> u32 {
        debug_assert!(
            !line_starts.is_empty() && line_starts[0] == 0,
            "the line table anchors at 0"
        );
        debug_assert!(
            line_starts.windows(2).all(|w| w[0] < w[1]),
            "the line table is strictly increasing"
        );
        let base = if self.files.is_empty() {
            0
        } else {
            self.len() + 1
        };
        for p in &mut line_starts {
            *p += base;
        }
        let lines_before: u32 = self.files.iter().map(|f| f.line_starts.len() as u32).sum();
        self.line_bases.push(lines_before);
        self.files.push(FileText {
            key,
            base,
            text,
            line_starts,
        });
        base
    }

    /// The most recently pushed file's text — the cold parse's read of
    /// the buffer it just handed over (the doc-graft table reads it).
    pub(crate) fn last_text(&self) -> &str {
        &self
            .files
            .last()
            .expect("a source holds at least one file")
            .text
    }

    /// The most recently pushed file's line table — doc-absolute, the
    /// grammar's line predicate reads it.
    pub(crate) fn last_line_starts(&self) -> &[u32] {
        &self
            .files
            .last()
            .expect("a source holds at least one file")
            .line_starts
    }

    /// The one file's text — the edit/splice lane's read.
    pub fn text(&self) -> &str {
        &self.solo().text
    }

    /// The one file's line geometry — byte offset where each line starts.
    pub fn line_starts(&self) -> &[u32] {
        &self.solo().line_starts
    }

    /// The start of the line CONTAINING byte `pos` in the one file.
    /// Binary search over the table (`line_starts[0] == 0` anchors it).
    pub fn line_start_of(&self, pos: u32) -> u32 {
        let f = self.solo();
        let ls = &f.line_starts;
        ls[ls.partition_point(|&p| p <= pos) - 1]
    }

    /// Apply ONE edit to the one file: the text splices, the line
    /// geometry moves with it — line starts at or before `start` hold
    /// (the text before the edit is untouched), starts inside the
    /// replaced range die (their newlines did), starts past it shift by
    /// the length delta, and the edit's own newlines open new lines.
    /// Incremental, never a recount.
    pub fn edit(&mut self, e: &Edit) {
        assert!(self.files.len() == 1, "{SOLO_MSG}");
        let f = &mut self.files[0];
        let start = e.start as usize;
        let old_end = e.old_end as usize;
        debug_assert!(start <= old_end, "an edit replaces a forward range");
        debug_assert!(old_end <= f.text.len(), "the range is in-file");
        debug_assert!(
            f.text.is_char_boundary(start) && f.text.is_char_boundary(old_end),
            "an edit lands on char boundaries"
        );
        f.text.replace_range(start..old_end, &e.text);
        // geometry: keep the prefix (last entry = the line containing
        // `start`), drop the entries the replaced range killed, shift
        // the survivors, splice in the edit text's own line starts
        let anchor = f.line_starts.partition_point(|&p| p <= e.start);
        let killed = f.line_starts.partition_point(|&p| p <= e.old_end);
        let delta = e.text.len() as i64 - (old_end - start) as i64;
        let mut fresh: Vec<u32> = e
            .text
            .bytes()
            .enumerate()
            .filter_map(|(i, b)| (b == b'\n').then_some((start + i + 1) as u32))
            .collect();
        fresh.extend(
            f.line_starts[killed..]
                .iter()
                .map(|&p| (p as i64 + delta) as u32),
        );
        f.line_starts.splice(anchor.., fresh);
    }

    // ---- the multi-file doors (crate-internal: the `Doc` pipeline's) ----

    /// The file holding `byte` — the last file whose text starts at or
    /// before it (a byte in a seam belongs to the file it follows).
    fn file_index(&self, byte: u32) -> usize {
        match self.files.binary_search_by_key(&byte, |f| f.base) {
            Ok(i) => i,
            Err(0) => 0,
            Err(i) => i - 1,
        }
    }

    /// The one file — every one-file door reads through here.
    fn solo(&self) -> &FileText {
        assert!(self.files.len() == 1, "{SOLO_MSG}");
        &self.files[0]
    }

    /// The text `span` indexes — sliced out of the file holding
    /// `span.lo` (a span never crosses a seam).
    pub(crate) fn slice(&self, span: Span) -> &str {
        let f = &self.files[self.file_index(span.lo)];
        &f.text[span.lo as usize - f.base as usize..span.hi as usize - f.base as usize]
    }

    /// The address space's end: the last file's own end (no trailing seam).
    pub(crate) fn len(&self) -> u32 {
        self.files
            .last()
            .map_or(0, |f| f.base + f.text.len() as u32)
    }

    /// Every file empty?
    pub(crate) fn is_empty(&self) -> bool {
        self.files.iter().all(|f| f.text.is_empty())
    }

    /// Every file's key, address order.
    pub(crate) fn keys(&self) -> impl Iterator<Item = &str> + '_ {
        self.files.iter().map(|f| f.key.as_str())
    }

    /// The key of the file `byte` belongs to.
    pub(crate) fn file_of(&self, byte: u32) -> &str {
        &self.files[self.file_index(byte)].key
    }

    /// The byte where the file containing `byte` starts (0 for the
    /// first file).
    pub(crate) fn file_start(&self, byte: u32) -> u32 {
        self.files[self.file_index(byte)].base
    }

    /// The file keyed `key`: its whole text's span.
    pub(crate) fn file_span(&self, key: &str) -> Option<Span> {
        self.files
            .iter()
            .find(|f| f.key == key)
            .map(|f| Span::new(f.base, f.base + f.text.len() as u32))
    }

    /// The line `byte` sits on — 0-based over the whole address space
    /// (each file's lines follow the previous file's), the newline
    /// closing a line counting as its own end (the table's convention).
    pub(crate) fn line_of(&self, byte: u32) -> u32 {
        let i = self.file_index(byte);
        let f = &self.files[i];
        self.line_bases[i] + (f.line_starts.partition_point(|&p| p <= byte) - 1) as u32
    }

    /// The span of line `line` — from its first byte to the next line's
    /// first byte (the trailing newline included); a file's last line
    /// ends at that file's own end, the last line of all at the text's
    /// length.
    pub(crate) fn line_span(&self, line: u32) -> Span {
        let i = self.line_bases.partition_point(|&b| b <= line) - 1;
        let f = &self.files[i];
        let j = (line - self.line_bases[i]) as usize;
        let lo = f.line_starts[j];
        let hi = f
            .line_starts
            .get(j + 1)
            .copied()
            .unwrap_or(f.base + f.text.len() as u32);
        Span::new(lo, hi)
    }
}
