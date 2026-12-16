//! `str` payloads: the owned octets (`StrVal`) and the string accessors on
//! a cell (`as_str`, `as_bytes`, `char_len`, `str_ascii`).
use super::*;

/// A `str` payload: the engine's own UTF-8 octets plus the ASCII-ness,
/// cached once at allocation. `str` is a `char` sequence, but the common
/// case is all-ASCII — and then the char index equals the byte index, so
/// `s[i]` / `for..of` is O(1) instead of re-decoding the UTF-8 prefix
/// every step.
///
/// The engine owns the UTF-8 invariant rather than a type: the octets are
/// valid UTF-8 by construction (every source is a `&str`, a literal, or a
/// `render`), and appending valid UTF-8 to valid UTF-8 stays valid. So
/// `as_str` asserts the invariant instead of re-checking it, and the
/// byte-level accessors (`as_bytes`, `char_len`) are the primary path.
///
/// The octets live in a VM-owned block (`heap::blocks`): the
/// cell's slot in the arena stays fixed-size; the variable part is a
/// block the release path frees with the cell. Blocks never move,
/// so `as_bytes` can hand out `&[u8]` into the store.
pub struct StrVal {
    /// the payload block — `len` octets valid, `cap` octets usable; freed
    /// by the release path (never by `Drop` glue: freeing needs the
    /// `&Arena` the release walk already holds)
    pub(crate) block: *mut u8,
    /// valid octets in the block
    pub(crate) len: u32,
    /// usable octets — cached from the block header so the append gate
    /// stays on the cell's cache line (the block may live pages away)
    pub(crate) cap: u32,
    pub ascii: bool,
}

impl StrVal {
    /// The valid octets. Blocks never move, so the slice is valid for the
    /// cell's lifetime (the same contract as the `&'static CellVal` it
    /// hangs off).
    pub fn bytes(&self) -> &[u8] {
        unsafe { std::slice::from_raw_parts(self.block, self.len as usize) }
    }
    /// In-place append — the caller (Heap::append_bytes) has already
    /// grown the block and owns the accounting.
    #[inline(always)]
    pub(crate) unsafe fn append(&mut self, extra: &[u8]) {
        unsafe {
            std::ptr::copy_nonoverlapping(
                extra.as_ptr(),
                self.block.add(self.len as usize),
                extra.len(),
            );
        }
        self.len += extra.len() as u32;
        self.ascii = self.ascii && extra.is_ascii();
    }
}

impl CellVal {
    /// The text as a `&str`. The engine maintains the UTF-8 invariant
    /// itself (see `StrVal`), so this asserts it instead of re-checking it;
    /// byte-level callers should prefer `as_bytes`.
    ///
    /// The door answers for a `str` cell (owned or windowed) and panics
    /// otherwise: every caller holds a `str` fact (the gate's `Str` row,
    /// a declared crossing type, or the key set's `str` flavor).
    pub fn as_str(&self) -> &str {
        match &self.data {
            CellData::Str(v) => unsafe { std::str::from_utf8_unchecked(v.bytes()) },
            CellData::StrView {
                parent, off, len, ..
            } => {
                // the view retains the parent, so the window is live
                unsafe {
                    std::str::from_utf8_unchecked(
                        &cell_of(*parent).as_bytes()[*off as usize..*off as usize + *len as usize],
                    )
                }
            }
            _ => unreachable!("not a str cell"),
        }
    }
    /// The raw UTF-8 octets of a `str` cell — `str` is a `char` sequence
    /// at the engine level. Panics on any other shape (see `as_str`).
    pub fn as_bytes(&self) -> &[u8] {
        match &self.data {
            CellData::Str(v) => v.bytes(),
            CellData::StrView {
                parent, off, len, ..
            } => {
                let p = cell_of(*parent).as_bytes();
                &p[*off as usize..*off as usize + *len as usize]
            }
            _ => unreachable!("not a str cell"),
        }
    }
    /// The number of `char`s: the byte length when all-ASCII (the flag is
    /// computed once at allocation), else a UTF-8 scan. Panics on any
    /// other shape (see `as_str`).
    pub fn char_len(&self) -> usize {
        match &self.data {
            CellData::Str(v) if v.ascii => v.len as usize,
            CellData::StrView { len, ascii, .. } if *ascii => *len as usize,
            CellData::Str(_) | CellData::StrView { .. } => self.as_str().chars().count(),
            _ => unreachable!("not a str cell"),
        }
    }
    /// True when this `str` is all-ASCII, so a char index is a byte
    /// index. Panics on any other shape (see `as_str`).
    pub fn str_ascii(&self) -> bool {
        match &self.data {
            CellData::Str(v) => v.ascii,
            CellData::StrView { ascii, .. } => *ascii,
            _ => unreachable!("not a str cell"),
        }
    }
}
