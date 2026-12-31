//! THE PACKAGE, compiler-side: one borrowed [`Doc`] per module file. The
//! parsed-once law's data home — the package model parses each file ONCE
//! into the package's own name table and hands the compiler the borrowed
//! documents; every lane reads this map. rut-ast knows one file: a [`Doc`]
//! is one file's text, tokens and tree, and nothing in it names another
//! file — the package is THIS type's concern.
//!
//! Row `i` is addressed as [`ModuleId`] — the ONE-module law: node `i`
//! of the package's module tree is row `i` of this map. Row 0 is the
//! root module file, `index.rut` (name `""`), the children follow in
//! load order, named by their module names. Cold — read doors only: no
//! edit lane, no parse, no owned docs.

use rut_ast::lexer::diag::{Diag, DIAG_SUMMARY};
use rut_ast::lexer::span::Span;
use rut_ast::{Ast, Doc, ItemRef};

use crate::mods::ModuleEdges;
use crate::module_tree::ModuleId;

/// One row: the module's name (the stem of its module path; `""` the
/// root `index.rut`) and a BORROW of the package model's own document.
struct ModuleFile<'a> {
    name: String,
    doc: &'a Doc,
}

/// THE PACKAGE: `<module name → the module file's own Doc>`, row 0 the
/// root (`index.rut`), the children in name order. The compiler's only
/// view: borrowed docs in module-name order. The package model owns the
/// docs and the name table; the compiler parses nothing.
pub(crate) struct PkgFiles<'a> {
    rows: Vec<ModuleFile<'a>>,
}

impl<'a> PkgFiles<'a> {
    /// Wrap the package model's parsed documents (already ordered by the
    /// compiler's module-name sort, root first).
    pub(crate) fn from_parsed(modules: Vec<(&'a str, &'a Doc)>) -> PkgFiles<'a> {
        let rows = modules
            .into_iter()
            .map(|(module_path, doc)| ModuleFile {
                name: ModuleEdges::name_of(module_path),
                doc,
            })
            .collect();
        PkgFiles { rows }
    }

    /// THAT module's tree — the file row its module id names
    pub(crate) fn ast(&self, m: ModuleId) -> &Ast {
        self.rows[m.0 as usize].doc.ast()
    }

    /// the package's modules, row order (the root first). Node `i` is
    /// row `i` (the one-module law), so this is the module tree's
    /// file-complete node list in load order.
    pub(crate) fn modules(&self) -> impl Iterator<Item = ModuleId> {
        (0..self.rows.len() as u32).map(ModuleId)
    }

    /// the module count — rows and tree nodes, one number
    pub(crate) fn len(&self) -> usize {
        self.rows.len()
    }

    /// the module's name — the stem of its module path (`""` at the root)
    pub(crate) fn name(&self, m: ModuleId) -> &str {
        &self.rows[m.0 as usize].name
    }

    /// each module row's diagnostic file label under `package_label`:
    /// the package label for the root, `label/<module-name>` for a child
    /// (the one key `diag_file` spells), in module-row order.
    pub(crate) fn module_diag_files(&self, package_label: &str) -> Vec<String> {
        self.rows
            .iter()
            .map(|r| crate::graph::diag_file(package_label, &r.name))
            .collect()
    }

    /// THE ONE SPELLING OF "A MODULE'S ITEMS": the parse's own root
    /// item list of module `m` — handed back as a slice, nothing
    /// copied (the tree is the index; every declaration read walks
    /// this list through this door).
    pub(crate) fn items(&self, m: ModuleId) -> &[ItemRef] {
        let ast = self.ast(m);
        ast.root().items(ast)
    }

    /// a module's whole range — `[0, len)` in its own bytes
    pub(crate) fn module_file_span(&self, m: ModuleId) -> ModuleFileSpan {
        InFile::new(m, Span::new(0, self.rows[m.0 as usize].doc.len()))
    }

    /// a position's text — the row it names, sliced at its range
    pub(crate) fn text(&self, at: ModuleFileSpan) -> &str {
        self.rows[at.file.0 as usize].doc.text(at.value)
    }

    /// a diagnostic row at a position — born with its module's name;
    /// the "no position" sentinel stays bare
    pub(crate) fn diag(&self, at: ModuleFileSpan, msg: impl Into<String>) -> Diag {
        if at.is_none() {
            Diag::new(at.value, msg)
        } else {
            Diag::new(at.value, msg).in_file(self.name(at.file).to_string())
        }
    }

    /// THE PACKAGE'S PARSE PANEL — its files' panels in file order
    /// (row 0 first), each file's own `[lex rows…, parse rows…]`, born
    /// named (the map spells each row's module name). Within one file
    /// the order is the doc's own.
    pub(crate) fn errors(&self) -> impl Iterator<Item = Diag> + '_ {
        self.rows.iter().flat_map(|r| {
            r.doc.ast().errors().iter().cloned().map(|d| {
                if d.message == DIAG_SUMMARY {
                    d
                } else {
                    d.in_file(r.name.clone())
                }
            })
        })
    }

    /// no file carries a diag
    pub(crate) fn is_clean(&self) -> bool {
        self.rows.iter().all(|r| r.doc.ast().is_clean())
    }

    /// does module `m` carry a diag? A module named true here did not
    /// parse: the lanes that read a package's rows skip it and let the
    /// compile report the syntax.
    pub(crate) fn is_broken(&self, m: ModuleId) -> bool {
        !self.rows[m.0 as usize].doc.ast().is_clean()
    }

    /// the line `at` sits on — 0-based, in ITS OWN FILE
    pub(crate) fn line_of(&self, at: ModuleFileSpan) -> u32 {
        self.rows[at.file.0 as usize].doc.line_of(at.value.lo)
    }

    /// the byte where the line holding `at` begins — in its own file
    pub(crate) fn line_start_of(&self, at: ModuleFileSpan) -> u32 {
        let line = self.line_of(at);
        self.rows[at.file.0 as usize].doc.line_span(line).lo
    }
}

/// A position in a package: a span WITH its module — the position half
/// of the filed wrapper. `lo`/`hi` are bytes INSIDE that module's
/// file, counted from its own byte 0; no module's offsets say anything
/// about another's.
pub(crate) type ModuleFileSpan = InFile<Span>;

use crate::filed::InFile;

impl InFile<Span> {
    /// the one "no position"
    pub(crate) const NONE: ModuleFileSpan = InFile {
        file: ModuleId(0),
        value: Span { lo: 0, hi: 0 },
    };

    /// the range without its module
    pub(crate) fn span(self) -> Span {
        self.value
    }

    /// another range of the SAME module — `[lo, hi)` in the
    /// coordinates `self` uses
    pub(crate) fn range(self, lo: u32, hi: u32) -> ModuleFileSpan {
        InFile::new(self.file, Span::new(lo, hi))
    }

    /// the "no position" sentinel
    pub(crate) fn is_none(self) -> bool {
        self == ModuleFileSpan::NONE
    }
}
