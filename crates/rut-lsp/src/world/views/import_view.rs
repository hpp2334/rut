//! [`ImportView`] — one locally-bound name of an import edge (a named
//! clause's names share the node; each is its own row; a namespace
//! clause binds its one name — row 0).

use rut_ast::{AnyHandle, ImportClause, ImportNode, Vis};

use super::decl_src;
use crate::world::File;

/// one locally-bound name of an import edge — `import { a as b }`'s
/// `b`, or `import * as x`'s `x`. The clause's TARGET rides the node
/// (the specifier), every row reading it.
#[derive(Clone, Copy)]
pub(crate) struct ImportView<'a> {
    pub(crate) file: &'a File,
    pub(crate) h: AnyHandle,
    /// the name's index within the clause (`i` indexes the named
    /// list; a namespace clause carries one row, `i == 0`)
    pub(crate) i: usize,
}

impl<'a> ImportView<'a> {
    fn d(&self) -> rut_ast::Handle<ImportNode> {
        self.h.downcast::<ImportNode>().expect("an import view")
    }

    /// the clause row's imported name — `a` of `a as b`; the namespace
    /// name for a namespace clause. The target's exported name is
    /// spelled here (the id compares, the span renders — the one-way
    /// interner law: text is the span read).
    pub(crate) fn imported(&self) -> &'a str {
        let doc = &self.file.doc;
        let ast = doc.ast();
        let d = self.d().get(ast);
        match &d.clause {
            ImportClause::Named(names) => doc.text(names[self.i].name.span),
            ImportClause::Namespace(n) => doc.text(n.span),
        }
    }

    /// the imported name's interner id
    pub(crate) fn imported_ident(&self) -> rut_ast::IdentId {
        let d = self.d().get(self.file.doc.ast());
        match &d.clause {
            ImportClause::Named(names) => names[self.i].name.ident,
            ImportClause::Namespace(n) => n.ident,
        }
    }

    /// the LOCAL name this row binds — the alias when spelled, else
    /// the imported name; the namespace name for a namespace clause
    pub(crate) fn name(&self) -> &'a str {
        let doc = &self.file.doc;
        let ast = doc.ast();
        let d = self.d().get(ast);
        match &d.clause {
            ImportClause::Named(names) => {
                let n = &names[self.i];
                let local = n.alias.unwrap_or(n.name);
                doc.text(local.span)
            }
            ImportClause::Namespace(n) => doc.text(n.span),
        }
    }

    /// the local name's interner id — the door the id compares ride
    /// (the world's one table gives every file's spelling the same id,
    /// so this answers the cross-file compares)
    pub(crate) fn ident(&self) -> rut_ast::IdentId {
        let d = self.d().get(self.file.doc.ast());
        match &d.clause {
            ImportClause::Named(names) => names[self.i].alias.unwrap_or(names[self.i].name).ident,
            ImportClause::Namespace(n) => n.ident,
        }
    }

    /// is this row a namespace binding (`import * as x` / the
    /// namespace re-export)?
    pub(crate) fn is_namespace(&self) -> bool {
        matches!(
            self.d().get(self.file.doc.ast()).clause,
            ImportClause::Namespace(_)
        )
    }

    /// the spelled edge visibility — `Vis::Self_` (a private import)
    /// when the keyword is `import`; the re-export tiers otherwise
    pub(crate) fn vis(&self) -> Vis {
        self.d().get(self.file.doc.ast()).vis()
    }

    /// the edge's DECODED specifier text (the `spec_kind` door's input)
    pub(crate) fn spec(&self) -> &'a str {
        let d = self.d().get(self.file.doc.ast());
        &d.spec.text
    }

    /// the edge as spelled — the verbatim `span × src` slice, trailing
    /// `;` trimmed: a candidate's provenance (which import a row rode)
    pub(crate) fn src(&self) -> String {
        let ast = self.file.doc.ast();
        decl_src(self.file.doc.src(), ast.span_of(self.h))
    }

    /// the statement's line in its own file
    pub(crate) fn line(&self) -> u32 {
        1 + self
            .file
            .doc
            .line_of(self.file.doc.ast().span_of(self.h).lo)
    }
}
