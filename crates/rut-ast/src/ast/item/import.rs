//! `import … from "…"` / `export … from "…"` — the import edge: one
//! node for both keywords, the keyword being the spelling of the
//! visibility (`import` is `Vis::Self_`, `export`/`export(pkg)` is
//! the re-export).

use super::modifier::{item_vis, ModifierNode};
use super::{ItemRef, Vis};
use crate::ast::doc::DocData;
use crate::ast::handle::{AnyHandle, Handle, NodeChildren};
use crate::lexer::span::Span;
use crate::slot_alloc;
use crate::Name;

/// One `import`/`export … from` edge — `import` is `Vis::Self_`,
/// `export`/`export(pkg)` is the re-export (the imported names join
/// the module's public surface). The named clause binds its LOCAL
/// names (`b` for `a as b`) under the one-name law; the namespace
/// clause (`* as x`) binds `x` to the target module's surface.
#[derive(Clone, Debug)]
pub struct ImportNode {
    /// starts at the item's FIRST token — `export(pkg)` when spelled,
    /// `import` otherwise; ends at `;`
    pub span: Span,
    /// `ModKind::Export(vis)` when the keyword is `export`; empty for
    /// `import` — `vis()` derives from it
    pub modifiers: Vec<ModifierNode>,
    pub clause: ImportClause,
    pub spec: Specifier,
    /// did the named list eat its own `}`? (`false` only while it is
    /// being typed)
    pub closed: bool,
    pub doc: DocData,
}

/// the edge's clause: a named list (each name optionally aliased —
/// the alias is the LOCAL name) or a namespace (`* as x`). An empty
/// named list binds nothing and reaches the file.
#[derive(Clone, Debug)]
pub enum ImportClause {
    Named(Vec<ImportName>),
    Namespace(Name),
}

/// one imported name — `alias` is the LOCAL name when spelled
/// (`a as b` binds `b`)
#[derive(Clone, Debug)]
pub struct ImportName {
    pub name: Name,
    pub alias: Option<Name>,
}

/// the string literal — its RAW span (quotes included, the verbatim
/// door) and its DECODED text (the `spec_kind` door)
#[derive(Clone, Debug)]
pub struct Specifier {
    pub span: Span,
    pub text: String,
}

impl ImportNode {
    /// the spelled edge visibility — `Vis::Self_` (a private import)
    /// when the keyword is `import`
    pub fn vis(&self) -> Vis {
        item_vis(&self.modifiers)
    }

    /// the names this edge binds in its own file — each alias, else
    /// each imported name; the namespace name for a namespace clause
    pub fn local_names(&self) -> impl Iterator<Item = Name> + '_ {
        match &self.clause {
            ImportClause::Named(names) => Box::new(names.iter().map(|n| n.alias.unwrap_or(n.name)))
                as Box<dyn Iterator<Item = Name>>,
            ImportClause::Namespace(n) => Box::new(std::iter::once(*n)) as _,
        }
    }
}

slot_alloc!(ImportNode, ItemRef::Import);

impl NodeChildren for ImportNode {
    /// the import edge holds no child nodes (names and the specifier
    /// are data on the node)
    fn children(_h: Handle<Self>, _ast: &crate::Ast, _visit: &mut dyn FnMut(AnyHandle)) {}
}
