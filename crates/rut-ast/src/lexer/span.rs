//! Spans — byte ranges into the normalized source; the shared nesting
//! budget.

/// Byte range into the (normalized) source.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Span {
    pub lo: u32,
    pub hi: u32,
}

impl Span {
    pub fn new(lo: u32, hi: u32) -> Span {
        Span { lo, hi }
    }
    /// THE JOIN (the artifact law): the text a span indexes, sliced
    /// out of the CALLER's src — the exact normalized text the
    /// document owns (`Doc::text` is the join door), never a raw
    /// input.
    pub fn text(self, src: &str) -> &str {
        &src[self.lo as usize..self.hi as usize]
    }
    pub fn to(self, other: Span) -> Span {
        Span {
            lo: self.lo.min(other.lo),
            hi: self.hi.max(other.hi),
        }
    }
}

/// One MODULE FILE of a package — the row of its `ModuleFiles` map.
/// `ModuleFileId::ROOT` (`ModuleFileId(0)`) is the root module file,
/// `mod.rut` (key `""`); a single-file doc's positions are all the
/// root's. An opaque id — the module key's `Copy` form: it compares, it
/// addresses a row of the map that minted it, and the map spells its key
/// (`ModuleFiles::key`); nothing else.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct ModuleFileId(pub u32);

impl ModuleFileId {
    /// the root module file — `mod.rut`, row 0 of every map; a
    /// single-file doc's only module file
    pub const ROOT: ModuleFileId = ModuleFileId(0);
}

/// A position in a package: a span WITH its module file. `lo`/`hi` are
/// bytes INSIDE that module file, counted from its own byte 0; no module
/// file's offsets say anything about another's. `module_file` is the
/// module file they sit in.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct ModuleFileSpan {
    pub module_file: ModuleFileId,
    pub lo: u32,
    pub hi: u32,
}

impl ModuleFileSpan {
    /// the one "no position" — the old `Span::new(0, 0)`
    pub const NONE: ModuleFileSpan = ModuleFileSpan {
        module_file: ModuleFileId::ROOT,
        lo: 0,
        hi: 0,
    };

    pub fn new(module_file: ModuleFileId, lo: u32, hi: u32) -> ModuleFileSpan {
        ModuleFileSpan {
            module_file,
            lo,
            hi,
        }
    }
    /// the range without its module file
    pub fn span(self) -> Span {
        Span::new(self.lo, self.hi)
    }
    /// another range of the SAME module file — `[lo, hi)` in the
    /// coordinates `self` uses
    pub fn range(self, lo: u32, hi: u32) -> ModuleFileSpan {
        ModuleFileSpan::new(self.module_file, lo, hi)
    }
    /// the "no position" sentinel
    pub fn is_none(self) -> bool {
        self == ModuleFileSpan::NONE
    }
}

/// Nesting budget shared by the lexer's bracket depth and the parser's
/// frame depth (single NEST_MAX = 1024). Exceeding it is a
/// normal Diag, never a host stack overflow (contract C3).
pub const NEST_MAX: u32 = 1024;
