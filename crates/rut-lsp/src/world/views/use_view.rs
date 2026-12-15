//! [`UseView`] — one imported name of a use edge (a brace list's names
//! share the node; each is its own row).

use rut_ast::{AnyHandle, UseNode, Vis};

use super::decl_src;
use crate::world::File;

/// one imported name of a use edge (a brace list's names share the
/// node; each is its own row)
#[derive(Clone, Copy)]
pub(crate) struct UseView<'a> {
    pub(crate) file: &'a File,
    pub(crate) h: AnyHandle,
    /// the name's index within the use node's names
    pub(crate) i: usize,
}

impl<'a> UseView<'a> {
    fn d(&self) -> rut_ast::Handle<UseNode> {
        self.h.downcast::<UseNode>().expect("a use view")
    }

    pub(crate) fn name(&self) -> &'a str {
        let doc = &self.file.doc;
        let ast = doc.ast();
        let d = self.d().get(ast);
        doc.text(d.names[self.i].span)
    }

    /// the name's interner id — the door the id compares ride (the
    /// one-way interner law: text is the span read above). The world's
    /// one table gives every file's spelling the same id, so this
    /// answers the cross-file compares.
    pub(crate) fn ident(&self) -> rut_ast::IdentId {
        self.d().get(self.file.doc.ast()).names[self.i].ident
    }

    pub(crate) fn vis(&self) -> Vis {
        self.d().get(self.file.doc.ast()).vis()
    }

    pub(crate) fn pkg(&self) -> &'a str {
        let doc = &self.file.doc;
        let ast = doc.ast();
        let d = self.d().get(ast);
        doc.text(d.path[0].span)
    }

    pub(crate) fn path(&self) -> Vec<String> {
        let doc = &self.file.doc;
        let ast = doc.ast();
        self.d()
            .get(ast)
            .path
            .iter()
            .map(|n| doc.text(n.span).to_string())
            .collect()
    }

    /// the use statement as spelled — the verbatim `span × src` slice,
    /// trailing `;` trimmed: a candidate's provenance (which `use` a
    /// row rode)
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
