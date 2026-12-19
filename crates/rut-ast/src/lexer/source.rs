//! The text layer — [`Edit`], the first-struct change, and [`Source`],
//! THE editable source: the normalized text every span indexes plus its
//! line geometry, maintained together through edits. One splice per
//! edit; readers borrow through named doors. The `rut-ast` `Doc`
//! pipeline owns a `Source` and rides [`Source::edit`] +
//! [`super::splice::splice_tokens`] on the way to a new tree — nothing
//! above this crate touches the storage by hand.
//!
//! A source is ONE file — its normalized text and its own line geometry,
//! anchored at byte 0 (`line_starts[0] == 0`). A pipeline that lays
//! several files side by side owns that layout; nothing here knows a
//! file has neighbors.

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

/// The source every span indexes — ONE file of LF-normalized text and
/// its line geometry: `line_starts[i]` is the byte where line `i` begins,
/// the table opening at `0`, one entry per newline (a text ending in `\n`
/// opens an empty last line — matching the lexer's own table).
/// Constructed from the lex lane ([`Source::new`] consumes the table the
/// scan produced — no extra pass), maintained by [`Source::edit`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Source {
    /// the normalized text (LF only — the lex lane's normalization)
    text: String,
    /// byte offset where each line starts (file-local)
    line_starts: Vec<u32>,
}

impl Source {
    /// Assemble from the lex lane's parts — ONE file: the normalized text
    /// and the line table that scan produced. Debug-asserts the table
    /// anchors at 0 and is strictly increasing.
    pub fn new(text: String, line_starts: Vec<u32>) -> Source {
        debug_assert!(
            !line_starts.is_empty() && line_starts[0] == 0,
            "the line table anchors at 0"
        );
        debug_assert!(
            line_starts.windows(2).all(|w| w[0] < w[1]),
            "the line table is strictly increasing"
        );
        Source { text, line_starts }
    }

    /// The file's normalized text.
    pub fn text(&self) -> &str {
        &self.text
    }

    /// The file's line geometry — byte offset where each line starts.
    pub fn line_starts(&self) -> &[u32] {
        &self.line_starts
    }

    /// The start of the line CONTAINING byte `pos` in the one file.
    /// Binary search over the table (`line_starts[0] == 0` anchors it).
    pub fn line_start_of(&self, pos: u32) -> u32 {
        let ls = &self.line_starts;
        ls[ls.partition_point(|&p| p <= pos) - 1]
    }

    /// Apply ONE edit to the file: the text splices, the line
    /// geometry moves with it — line starts at or before `start` hold
    /// (the text before the edit is untouched), starts inside the
    /// replaced range die (their newlines did), starts past it shift by
    /// the length delta, and the edit's own newlines open new lines.
    /// Incremental, never a recount.
    pub fn edit(&mut self, e: &Edit) {
        let start = e.start as usize;
        let old_end = e.old_end as usize;
        debug_assert!(start <= old_end, "an edit replaces a forward range");
        debug_assert!(old_end <= self.text.len(), "the range is in-file");
        debug_assert!(
            self.text.is_char_boundary(start) && self.text.is_char_boundary(old_end),
            "an edit lands on char boundaries"
        );
        self.text.replace_range(start..old_end, &e.text);
        // geometry: keep the prefix (last entry = the line containing
        // `start`), drop the entries the replaced range killed, shift
        // the survivors, splice in the edit text's own line starts
        let anchor = self.line_starts.partition_point(|&p| p <= e.start);
        let killed = self.line_starts.partition_point(|&p| p <= e.old_end);
        let delta = e.text.len() as i64 - (old_end - start) as i64;
        let mut fresh: Vec<u32> = e
            .text
            .bytes()
            .enumerate()
            .filter_map(|(i, b)| (b == b'\n').then_some((start + i + 1) as u32))
            .collect();
        fresh.extend(
            self.line_starts[killed..]
                .iter()
                .map(|&p| (p as i64 + delta) as u32),
        );
        self.line_starts.splice(anchor.., fresh);
    }
}
