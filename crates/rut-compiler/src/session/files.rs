//! THE PACKAGE, compiler-side: one [`Doc`] per module file. The
//! mounted-doc law's data home — a file is parsed ONCE, where it
//! mounts (one [`Doc::parse`] per row, into the session's one name
//! table), and every lane reads this map. rut-ast knows one file: a
//! [`Doc`] is one file's text, tokens and tree, and nothing in it
//! names another file — the package is THIS type's concern.
//!
//! Row `i` is addressed as [`ModuleFileId`]; row 0 is the root module
//! file, `mod.rut` (key `""`), the children follow in mount order,
//! keyed by their mod paths. Cold — read doors only: no edit lane.

use rut_ast::lexer::diag::Diag;
use rut_ast::lexer::span::Span;
use rut_ast::{Ast, Doc};
use rut_ir::Interner;

/// A module file of a package — the row of its `ModuleFiles` map.
/// `ModuleFileId(0)` is the root module file. An opaque id — the
/// module key's `Copy` form: it compares, it addresses the row that
/// minted it, and the map spells its key; nothing else.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct ModuleFileId(pub u32);

/// One module file of a package as the mount stages it: its key and
/// its text.
pub(crate) struct ModuleFileSrc {
    pub(crate) key: String,
    pub(crate) src: String,
}

/// One row: the module file's key (the mod path; `""` the root
/// `mod.rut`) and the file's OWN document — text, tokens, tree.
struct ModuleFile {
    key: String,
    doc: Doc,
}

/// THE PACKAGE: `<module file key → the module file's own Doc>`, row
/// 0 the root, children in mod-path order. The only constructor is
/// [`ModuleFiles::parse`] — ONE `Doc::parse` per row, at the mount.
/// A file's panel is its doc's own `[lex rows…, parse rows…]`; the
/// package's panel is its files' panels in file order.
pub(crate) struct ModuleFiles {
    rows: Vec<ModuleFile>,
}

impl ModuleFiles {
    /// The only constructor: ONE `Doc::parse` per row, into the
    /// session's one name table (the one-way interner law). An empty
    /// list is one empty root file.
    pub(crate) fn parse(files: Vec<ModuleFileSrc>, names: &mut Interner) -> ModuleFiles {
        let mut rows: Vec<ModuleFile> = Vec::with_capacity(files.len());
        for f in files {
            let doc = Doc::parse(f.src, names);
            rows.push(ModuleFile { key: f.key, doc });
        }
        if rows.is_empty() {
            rows.push(ModuleFile {
                key: String::new(),
                doc: Doc::parse(String::new(), names),
            });
        }
        ModuleFiles { rows }
    }

    /// THAT file's tree
    pub(crate) fn ast(&self, file: ModuleFileId) -> &Ast {
        self.rows[file.0 as usize].doc.ast()
    }

    /// THAT file's document — text, tokens, tree
    pub(crate) fn doc(&self, file: ModuleFileId) -> &Doc {
        &self.rows[file.0 as usize].doc
    }

    /// every module file's key (its mod path), mount order (row 0 first)
    pub(crate) fn keys(&self) -> impl Iterator<Item = &str> + '_ {
        self.rows.iter().map(|r| r.key.as_str())
    }

    /// the module file's key — its mod path (`""` at the root)
    pub(crate) fn key(&self, file: ModuleFileId) -> &str {
        &self.rows[file.0 as usize].key
    }

    /// a file's whole range — `[0, len)` in its own bytes
    pub(crate) fn module_file_span(&self, file: ModuleFileId) -> ModuleFileSpan {
        InFile::new(file, Span::new(0, self.rows[file.0 as usize].doc.len()))
    }

    /// a position's text — the row it names, sliced at its range
    pub(crate) fn text(&self, at: ModuleFileSpan) -> &str {
        self.rows[at.file.0 as usize].doc.text(at.value)
    }

    /// a diagnostic row at a position — born with its module file's key;
    /// the "no position" sentinel stays bare
    pub(crate) fn diag(&self, at: ModuleFileSpan, msg: impl Into<String>) -> Diag {
        if at.is_none() {
            Diag::new(at.value, msg)
        } else {
            Diag::new(at.value, msg).in_file(self.key(at.file).to_string())
        }
    }

    /// THE PACKAGE'S PARSE PANEL — its files' panels in file order
    /// (row 0 first), each file's own `[lex rows…, parse rows…]`, born
    /// keyed (the map spells each row's key). Within one file the
    /// order is the doc's own.
    pub(crate) fn errors(&self) -> impl Iterator<Item = Diag> + '_ {
        self.rows.iter().flat_map(|r| {
            r.doc
                .ast()
                .errors()
                .iter()
                .cloned()
                .map(|d| d.in_file(r.key.clone()))
        })
    }

    /// no file carries a diag
    pub(crate) fn is_clean(&self) -> bool {
        self.rows.iter().all(|r| r.doc.ast().is_clean())
    }

    /// the keys of the module files carrying at least one diag, each
    /// once, in file order. A module file named here did not parse:
    /// the lanes that read a package's rows skip it and let the
    /// compile report the syntax.
    pub(crate) fn broken_files(&self) -> impl Iterator<Item = &str> + '_ {
        self.rows
            .iter()
            .filter(|r| !r.doc.ast().is_clean())
            .map(|r| r.key.as_str())
    }

    /// the line `at` sits on — 0-based, in ITS OWN FILE
    pub(crate) fn line_of(&self, at: ModuleFileSpan) -> u32 {
        self.rows[at.file.0 as usize].doc.line_of(at.value.lo)
    }

    /// the byte where the line holding `at` begins — in its own file
    pub(crate) fn line_start_of(&self, at: ModuleFileSpan) -> u32 {
        self.rows[at.file.0 as usize]
            .doc
            .line_span(self.line_of(at))
            .lo
    }
}

/// A position in a package: a span WITH its module file — the
/// position half of the filed wrapper. `lo`/`hi` are bytes INSIDE
/// that module file, counted from its own byte 0; no module file's
/// offsets say anything about another's.
pub(crate) type ModuleFileSpan = InFile<Span>;

use crate::filed::InFile;

impl InFile<Span> {
    /// the one "no position"
    pub(crate) const NONE: ModuleFileSpan = InFile {
        file: ModuleFileId(0),
        value: Span { lo: 0, hi: 0 },
    };

    /// the range without its module file
    pub(crate) fn span(self) -> Span {
        self.value
    }

    /// another range of the SAME module file — `[lo, hi)` in the
    /// coordinates `self` uses
    pub(crate) fn range(self, lo: u32, hi: u32) -> ModuleFileSpan {
        InFile::new(self.file, Span::new(lo, hi))
    }

    /// the "no position" sentinel
    pub(crate) fn is_none(self) -> bool {
        self == ModuleFileSpan::NONE
    }
}
