//! The per-file decl doors — [`DeclMap`] (name → node address, one
//! pass per file version) and the inventory views built on it. The
//! doors are questions on a [`File`]: the views carry the owning file
//! and the node address, deriving every other fact on read.

use rut_ast::{AnyHandle, ImportNode, ItemRef, MethodRef};

use crate::doc::Document;
use crate::world::views::{ConstView, FnView, ImportView, TyView};
use crate::world::File;

/// one file's decl inventory: the node ADDRESSES in source order, the
/// name lookups resolving through the interner at query time. Built
/// once per file version (at mount / at sync); views derive every
/// other fact on read.
#[derive(Debug, Default)]
pub(crate) struct DeclMap {
    /// type decls — struct/interface/enum/primitive/alias, in
    /// source order
    types: Vec<AnyHandle>,
    /// fns — free fns (the crossing `host function` rows included) and body
    /// methods (a method's owner derives from its parent type decl),
    /// in source order
    fns: Vec<AnyHandle>,
    /// module-scope consts
    consts: Vec<AnyHandle>,
    /// import edges (one row per locally-bound name rides the view,
    /// not here)
    imports: Vec<AnyHandle>,
}

/// The decl map builder — the small pass that replaced the row
/// extractor: walk the root items once, record the node addresses.
/// Error slots render no rows (errors are the panel's business).
pub(crate) fn decls_of(doc: &Document) -> DeclMap {
    let ast = doc.ast();
    let mut m = DeclMap::default();
    for item in ast.root().items(ast) {
        match item {
            ItemRef::Struct(h) => {
                m.types.push(h.any());
                for meth in &h.get(ast).methods {
                    let MethodRef::Method(mh) = meth else {
                        continue; // the recovery slot renders no row
                    };
                    m.fns.push(mh.any());
                }
            }
            ItemRef::Interface(h) => m.types.push(h.any()),
            ItemRef::Enum(h) => m.types.push(h.any()),
            ItemRef::Primitive(h) => m.types.push(h.any()),
            ItemRef::Alias(h) => m.types.push(h.any()),
            ItemRef::Fn(h) => m.fns.push(h.any()),
            ItemRef::ModuleConst(h) => m.consts.push(h.any()),
            ItemRef::Import(h) => m.imports.push(h.any()),
            ItemRef::Module(_) | ItemRef::Error(_) => {}
        }
    }
    m
}

impl File {
    // ---- per-file decl views, in source order ----

    /// the import-edge node handles, in source order — the one lane
    /// that reads the raw handles (the use-both gate's document
    /// side); every other reader rides [`File::imports`]' fan-out
    pub(crate) fn import_handles(&self) -> &[AnyHandle] {
        &self.decls.imports
    }

    pub(crate) fn types(&self) -> Vec<TyView<'_>> {
        self.decls
            .types
            .iter()
            .map(|&h| TyView { file: self, h })
            .collect()
    }

    pub(crate) fn fns(&self) -> Vec<FnView<'_>> {
        self.decls
            .fns
            .iter()
            .map(|&h| FnView { file: self, h })
            .collect()
    }

    pub(crate) fn consts(&self) -> Vec<ConstView<'_>> {
        self.decls
            .consts
            .iter()
            .map(|&h| ConstView { file: self, h })
            .collect()
    }

    /// import views — one per locally-bound name (a named clause fans
    /// out, the names in order; a namespace clause one row)
    pub(crate) fn imports(&self) -> Vec<ImportView<'_>> {
        let mut out = Vec::new();
        for &h in &self.decls.imports {
            let Some(u) = h.downcast::<ImportNode>() else {
                continue;
            };
            match &u.get(self.doc.ast()).clause {
                rut_ast::ImportClause::Named(names) => {
                    for i in 0..names.len() {
                        out.push(ImportView { file: self, h, i });
                    }
                }
                rut_ast::ImportClause::Namespace(_) => {
                    out.push(ImportView {
                        file: self,
                        h,
                        i: 0,
                    });
                }
            }
        }
        out
    }

    /// the type decl named `id` — first match in source order (the
    /// id compares: the world's one table gives every file's spelling
    /// of the name the same id)
    pub(crate) fn ty(&self, id: rut_ast::IdentId) -> Option<TyView<'_>> {
        self.types().into_iter().find(|t| t.ident() == id)
    }

    /// the builtin package's import-gated `public` surface ids — its
    /// `public` types (primitives excepted: they are ambient by kind), free fns,
    /// and module consts. Completion offers them only when the
    /// document's `import` names them, the same gate the compiler binds by.
    /// A non-builtin file contributes nothing. DERIVED at read — never
    /// stored; the ids join the auto-import tier's gate set.
    pub(crate) fn pub_gated(&self) -> Vec<rut_ast::IdentId> {
        if self.stamp.package.as_deref() != Some(rut_driver::BUILTIN_PKG) {
            return Vec::new();
        }
        let mut out = Vec::new();
        for t in self.types() {
            if t.vis() == rut_ast::Vis::Pub && !t.ambient() {
                out.push(t.ident());
            }
        }
        for f in self.fns() {
            if f.owner().is_none() && f.vis() == rut_ast::Vis::Pub {
                out.push(f.ident());
            }
        }
        for l in self.consts() {
            if l.vis() == rut_ast::Vis::Pub {
                out.push(l.ident());
            }
        }
        out
    }
}
