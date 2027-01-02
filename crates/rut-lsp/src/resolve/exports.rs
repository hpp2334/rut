//! The surface enumeration — completion's IMPORT-CLAUSE, BARE, and
//! MEMBER tiers keyed on the walk's NODE, and the one walked-surface
//! walk that answers them all. Enumeration + GATES live here; prefix
//! filtering and the wire mapping stay at the call site
//! (presentation). The doors read the queried file's `locals` record
//! internally where a receiver needs it; no caller runs a pass. The
//! file-scope
//! resolver the bare tier prices against is [`crate::resolve::scope`].
//!
//! Assignment law: a SURFACE or enumeration question lives here
//! (`import_exports`, `bare`,
//! `members`/`members_for` and their row types); a scope or binding
//! question lives beside it in [`crate::resolve::scope`].

use rut_ast::parser::SpecKind;
use rut_ast::{AnyHandle, ImportClause, ImportNode, Vis};
use rut_compiler::{ModuleEdges, ModuleId};

use super::member::used_ifaces;
use super::mods::PkgTree;
use super::scope::{bound_has, import_bound_scope, type_decl, type_via_imports};
use crate::resolve::cursor::Recv;
use crate::world::ty::TyForm;
use crate::world::views::{ConstView, FnView, ImportView, MemberView, TyView};
use crate::world::{FileId, World};

/// one member-tier row — the view the door found it from
#[derive(Clone, Copy)]
pub(crate) enum MemberRow<'a> {
    Field(MemberView<'a>),
    Method(MemberView<'a>),
}

/// one import-clause export row — the target surface's names
#[derive(Clone)]
pub(crate) enum ExportRow<'a> {
    Ty(TyView<'a>),
    Fn(FnView<'a>),
    Const(ConstView<'a>),
    /// the target re-exports the name (`export { a as b } from …`) —
    /// the edge rides for the "re-export of …" detail
    ReExport(ImportView<'a>),
    /// the target re-exports a NAMESPACE (`export * as y from …`)
    Namespace(ImportView<'a>),
}

/// the bare tier's answer — the visible decls under the bare-name law
/// (keywords are the call site's vocabulary, not a collection fact)
pub(crate) struct Bare<'a> {
    pub types: Vec<TyView<'a>>,
    pub fns: Vec<FnView<'a>>,
}

/// completion's MEMBER tier — keyed on the walk's NODE: the
/// member/receiver derive inside (a method call, a field access, or a
/// `::` path's tail), the receiver resolves inside (the resolver
/// family — the file's locals record read internally, never a
/// caller-run pass),
/// and the gates live here (the interface lane with the import-both rule;
/// the enum-member lane; the owner-matched methods by owner; the
/// member-vis dial against the queried file — the site context).
/// `None` = not a member position; an unresolved receiver is an EMPTY
/// tier, never a wrong one. The typing edge's absent member (`recv.`
/// mid-typing) enumerates the FULL list.
pub(crate) fn members<'a>(
    w: &'a World,
    file: FileId,
    pos: u32,
    node: AnyHandle,
) -> Option<Vec<MemberRow<'a>>> {
    let (_, recv) = crate::resolve::cursor::member_pos(w.file(file).doc.ast(), node, pos)?;
    members_for(w, file, pos, recv)
}

/// the member tier keyed on an already-derived receiver (the type
/// slot's `.`/`::` spelling: the head is the slot's own segments,
/// node-less data on the ty path). The member node's OWN name never
/// restricts the list — the typed prefix (the call site's filter) is
/// the only narrowing. The queried file is the site context the
/// member-vis dial reads.
pub(crate) fn members_for<'a>(
    w: &'a World,
    file: FileId,
    pos: u32,
    recv: Recv,
) -> Option<Vec<MemberRow<'a>>> {
    let ty = super::recv_ty(w, file, pos, recv).or_else(|| match recv {
        Recv::Expr(e) => super::expr_ty(w, file, e).filter(|t| t.head_ident().is_some()),
        _ => None,
    });
    let Some(ty) = ty else {
        return Some(Vec::new());
    };
    let ty = super::member::canonical_ty(w, file, &ty);
    let ty_id = super::qualified_ty_ident(w, file, &ty).or_else(|| ty.head_ident());
    // an interface receiver: the declared signatures are the whole
    // member list — satisfaction is structural, so no implement lookup
    // rides along. The import-both gate: a foreign interface's
    // members complete only when this document names the interface
    // in an `import`; an interface declared here is in scope natively
    if let Some(iface) = ty_id.and_then(|id| super::iface_decl(w, file, id)) {
        let mut rows: Vec<MemberRow<'a>> = Vec::new();
        if std::ptr::eq(iface.file, w.file(file))
            || used_ifaces(w.file(file)).contains(&iface.ident())
        {
            for m in iface.methods() {
                rows.push(MemberRow::Method(m));
            }
        }
        return Some(rows);
    }
    // the receiver's type head is a COMPUTED name (the inferred
    // `RequestBuilder` behind `let b = builder()`), not a spelling
    // the file binds — the file scope answers first, then the
    // doc's import packages ([`type_via_imports`])
    let ty = ty_id
        .and_then(|id| type_decl(w, file, id))
        .or_else(|| ty_id.and_then(|id| type_via_imports(w, file, id)))?;
    // the member-vis gate (the compiler's law mirrored): a CLASS's
    // fields + methods declared in the type's own body gate; enum
    // variants are the enum lane's rows, and the builtin/primitive
    // surfaces are compiler-lowered (builtin's plain-`function` rows keep
    // completing)
    let record = ty.form() == TyForm::Struct;
    let mut rows: Vec<MemberRow<'a>> = Vec::new();
    for m in ty.fields() {
        if record && !super::member_dial_allows(w, file, m.file, m.vis()) {
            continue;
        }
        rows.push(MemberRow::Field(m));
    }
    for m in ty.methods() {
        if ty.form() == TyForm::Primitive && !m.takes_self() && ty.generics().is_empty() {
            // a MONOMORPHIC primitive's type-method (`string::join`) rides
            // the `T::` tier, never a receiver. The generic table's
            // surface IS its whole seven-member contract (`map.new` /
            // `with_capacity` construct the same receiver), so it rides
            // both tiers.
            continue;
        }
        if record && !super::member_dial_allows(w, file, m.file, m.vis()) {
            continue;
        }
        rows.push(MemberRow::Method(m));
    }
    Some(rows)
}

/// completion's IMPORT-CLAUSE tier — keyed on the walk's NODE (the
/// import edge the cursor sits in): `import { ⏐ } from "x"` lists the
/// TARGET's exported names — its visible decls, its re-exports (with
/// their "re-export of …" detail), and its namespaces. The specifier
/// decides the target: an own-package specifier resolves through
/// [`ModuleEdges::resolve`] from the importing file's module path; a bare
/// specifier is the dep's barrel row. A namespace clause or a
/// refused specifier answers empty. `None` = the cursor is not on an
/// import edge.
pub(crate) fn import_exports<'a>(
    w: &'a World,
    file: FileId,
    node: AnyHandle,
) -> Option<Vec<ExportRow<'a>>> {
    let uh = node.downcast::<ImportNode>()?;
    let ast = w.file(file).doc.ast();
    let d = uh.get(ast);
    // the namespace clause binds one name — no member list rides it
    if matches!(d.clause, ImportClause::Namespace(_)) {
        return Some(Vec::new());
    }
    let module_path = w
        .file(file)
        .stamp
        .module_path
        .as_deref()
        .unwrap_or("index.rut");
    match rut_ast::parser::spec_kind(&d.spec.text) {
        Ok(SpecKind::Bare) => {
            let tree = PkgTree::of(w, Some(d.spec.text.as_str()), file);
            let m = tree.root();
            let Some(f) = tree.file_of(m) else {
                return Some(Vec::new());
            };
            Some(surface_rows(w, file, &tree, m, f, true))
        }
        Ok(_) => {
            let Ok(stem) = ModuleEdges::resolve(module_path, &d.spec.text) else {
                return Some(Vec::new());
            };
            let tree = PkgTree::of(w, w.file(file).stamp.package.as_deref(), file);
            let Some(m) = tree.row_of_stem(&stem) else {
                return Some(Vec::new());
            };
            let Some(f) = tree.file_of(m) else {
                return Some(Vec::new());
            };
            Some(surface_rows(w, file, &tree, m, f, false))
        }
        Err(_) => Some(Vec::new()),
    }
}

/// the target module's export surface — its visible decls, its
/// re-export rows, and its namespace rows, gated by the reading
/// file's position (`cross` = another package: `public`-only).
fn surface_rows<'a>(
    w: &'a World,
    file: FileId,
    tree: &PkgTree<'a>,
    m: ModuleId,
    f: FileId,
    cross: bool,
) -> Vec<ExportRow<'a>> {
    let from = tree.module_of(file).unwrap_or_else(|| tree.root());
    let gate = |vis: Vis| {
        if cross {
            vis == Vis::Pub
        } else {
            tree.vis_crosses(from, m, vis)
        }
    };
    let target = w.file(f);
    let asking = w.file(file).stamp.package.as_deref();
    let mut rows: Vec<ExportRow<'a>> = Vec::new();
    // the import is the gate-opener, so the visibility dial reads the
    // tree's crossing law (this IS the import that names them)
    for t in target.types() {
        if gate(t.vis()) {
            rows.push(ExportRow::Ty(t));
        }
    }
    for fv in target.fns() {
        if fv.owner().is_none() && gate(fv.vis()) {
            rows.push(ExportRow::Fn(fv));
        }
    }
    for l in target.consts() {
        if l.vis() == Vis::Pub && crate::resolve::pkg::same_pkg(asking, target) {
            rows.push(ExportRow::Const(l));
        }
    }
    for u in target.imports() {
        if u.vis() == Vis::Self_ {
            continue;
        }
        if !gate(u.vis()) {
            continue;
        }
        if u.is_namespace() {
            // the namespace itself: the tree row must answer (a
            // bare-spec namespace re-export rides the dep's surface)
            if tree.namespace_child(m, u.name()).is_some() {
                rows.push(ExportRow::Namespace(u));
            }
        } else {
            rows.push(ExportRow::ReExport(u));
        }
    }
    rows
}

/// completion's BARE tier — the visible decls under the compiler's
/// own bare-name law: the queried file's decls, the world's AMBIENT
/// primitive rows (bound in every unit, no import needed), and the
/// rows the document's import
/// edges BIND (the file scope's own resolve, [`import_bound_scope`]
/// — an own-package edge and a dep's leaf answer the same
/// way hover does; never a package-name match). Every other
/// foreign name rides ONLY the auto-import tier: a plain offer the
/// compile would reject is a trap. Free fns and types only;
/// methods are reached through a receiver, not named bare.
pub(crate) fn bare<'a>(w: &'a World, file: FileId) -> Bare<'a> {
    // the names the document's import edges bind — through the ONE
    // home ([`import_bound_scope`]): a foreign row is offered
    // exactly when the file scope answers its name with it (an
    // own-package edge, a dep's leaf — the resolve, never
    // a package-name match)
    let bound = import_bound_scope(w, file);
    let mut out = Bare {
        types: Vec::new(),
        fns: Vec::new(),
    };
    for id in w.chain(file) {
        let i = w.file(id);
        let own = id == file;
        let offered = |row_id: rut_ast::IdentId, ambient: bool| {
            own || ambient || bound_has(&bound, i, row_id)
        };
        for t in i.types() {
            if offered(t.ident(), t.ambient()) {
                out.types.push(t);
            }
        }
        for f in i.fns() {
            // no ambient fn exists: a foreign fn rides only its import edge
            if f.owner().is_none() && offered(f.ident(), false) {
                out.fns.push(f);
            }
        }
    }
    out
}
