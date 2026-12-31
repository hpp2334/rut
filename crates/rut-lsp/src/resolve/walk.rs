//! The one walk from a caret to declarations (law L3). [`resolve`]
//! matches the classification ([`super::cursor::Cursor`]) to one of
//! six arms; the lane order inside each arm is binding. `[]` is a
//! miss; several is the candidate peek (hover's to render —
//! `definition` gates the one-name refusal's rows to `[]`, the
//! silence law).

use rut_ast::parser::SpecKind;
use rut_ast::{IdentId, ImportNode};
use rut_compiler::{ModuleEdges, ModuleId};

use super::cursor::{member_span, path_seg, Cursor, ImportAt};
use super::def::Def;
use crate::doc::is_cap;
use crate::resolve::mods::PkgTree;
use crate::resolve::pkg::matches_pkg;
use crate::resolve::{
    ambiguous_scope, file_scope, member, prefer_mounted, qualified_module, qualified_scope,
    CandRow, MemberHit, MemberTarget,
};
use crate::world::{File, FileId, World};

/// the caret's resolutions — one arm per cursor kind
pub(crate) fn resolve(w: &World, file: FileId, c: &Cursor) -> Vec<Def> {
    match c {
        Cursor::Decl(d) => decl_targets(w, file, d),
        Cursor::Import { .. } => import_targets(w, file, c),
        Cursor::Path { .. } => path_targets(w, file, c),
        Cursor::Member {
            recv: _,
            name: Some(_),
            ..
        } => member_targets(w, file, c),
        Cursor::Member { name: None, .. } => Vec::new(),
        Cursor::Name { .. } => name_targets(w, file, c),
        Cursor::Selfy { .. } | Cursor::Nothing => Vec::new(),
    }
}

/// a module row as a [`Def`] — its file and its label rendered at mint
fn module_def(tree: &PkgTree<'_>, id: ModuleId, file: FileId) -> Def {
    Def::Module {
        file,
        label: tree.label(id),
    }
}

/// the decl-site arm: every decl answers itself (modules are files —
/// no edge decl exists to walk into a child); a binding row IS the
/// declaration (the self-jump)
fn decl_targets(_w: &World, _file: FileId, d: &Def) -> Vec<Def> {
    vec![d.clone()]
}

/// the import-edge arm — the clause names resolve through the same
/// lanes the bare names do (the target's declaring rows; a namespace
/// name resolves to the module it binds; the specifier resolves to the
/// module it names, `Def::Module`). The cursor's `at` picks the lane.
fn import_targets(w: &World, file: FileId, c: &Cursor) -> Vec<Def> {
    let Cursor::Import { node, at } = c else {
        return Vec::new();
    };
    let ast = w.file(file).doc.ast();
    let uh = node
        .downcast::<ImportNode>()
        .expect("an import cursor rides an import node");
    let ud = uh.get(ast);
    match at {
        ImportAt::Specifier => {
            // the specifier names a file: an own-package specifier
            // resolves through the package tree, a bare one is the
            // dep's barrel. `[]` when neither resolves (an honest
            // miss, never a wrong jump).
            spec_module_defs(w, file, &ud.spec.text)
        }
        ImportAt::Name(i) | ImportAt::Alias(i) => {
            // a namespace clause's one name — the module it binds
            // (the index is always 0 there; the arm carries it for the
            // named clause's rows)
            if matches!(ud.clause, rut_ast::ImportClause::Namespace(_)) {
                // the namespace name binds its module — an own spec
                // through the package tree, a bare one the dep's barrel
                return spec_module_defs(w, file, &ud.spec.text);
            }
            let rut_ast::ImportClause::Named(names) = &ud.clause else {
                return Vec::new();
            };
            let Some(row) = names.get(*i) else {
                return Vec::new();
            };
            // the alias and the imported name answer the same
            // declaration — the alias IS a local spelling of it. The
            // one-name refusal: the walk answers the candidate rows
            // (definition's gate silences them — rule B)
            let local = row.alias.unwrap_or(row.name);
            if let Some(rows) = refusal_defs(w, file, local.ident) {
                return rows;
            }
            // the clause row resolves like the bare-name lane's
            // imported gate: the target's declaring rows (the
            // file-scope's resolve, keyed on the imported name)
            leaf_defs(w, file, *node, *i, local)
        }
    }
}

/// the module a specifier names — an own-package specifier resolves
/// through the package tree, a bare one is the dep's barrel. `[]` when
/// neither resolves (an honest miss, never a wrong jump).
fn spec_module_defs(w: &World, file: FileId, spec: &str) -> Vec<Def> {
    match rut_ast::parser::spec_kind(spec) {
        Ok(SpecKind::Bare) => pkg_root_index(w, file, spec)
            .map(|f| {
                let tree = PkgTree::of(w, Some(spec), file);
                vec![module_def(&tree, tree.root(), f)]
            })
            .unwrap_or_default(),
        Ok(_) => {
            let module_path = w
                .file(file)
                .stamp
                .module_path
                .as_deref()
                .unwrap_or("index.rut");
            namespace_module_defs(w, file, module_path, spec)
        }
        Err(_) => Vec::new(),
    }
}

/// the module an OWN-package specifier names — the stem row, its file
/// top
fn namespace_module_defs(w: &World, file: FileId, module_path: &str, spec: &str) -> Vec<Def> {
    let Ok(stem) = ModuleEdges::resolve(module_path, spec) else {
        return Vec::new();
    };
    let tree = PkgTree::of(w, w.file(file).stamp.package.as_deref(), file);
    match tree.row_of_stem(&stem) {
        Some(m) => match tree.file_of(m) {
            Some(f) => vec![module_def(&tree, m, f)],
            None => Vec::new(),
        },
        None => Vec::new(),
    }
}

/// one clause row's target defs — the import view resolve (the
/// file-scope's leaf lane keyed on the imported name), every visible
/// hit
fn leaf_defs(
    w: &World,
    file: FileId,
    node: rut_ast::AnyHandle,
    i: usize,
    local: rut_ast::Name,
) -> Vec<Def> {
    let Some(u) = w
        .file(file)
        .imports()
        .into_iter()
        .find(|u| u.h == node && u.i == i)
    else {
        return Vec::new();
    };
    if u.is_namespace() {
        // a namespace name — the module it binds, at its file top
        return spec_module_defs(w, file, u.spec());
    }
    // the named row — the target's visible rows, the same lanes the
    // file scope answers the name by
    let scope = crate::resolve::import_leaf_scope(w, file, &u);
    let mut defs: Vec<Def> = scope
        .types
        .iter()
        .map(|t| node_def(w, t.file, t.h))
        .collect();
    defs.extend(scope.consts.iter().map(|l| node_def(w, l.file, l.h)));
    defs.extend(scope.fns.iter().map(|f| node_def(w, f.file, f.h)));
    // the local spelling the import binds is itself a candidate when
    // the target answers nothing (a miss rides the name lanes — the
    // more informative answer)
    if defs.is_empty() {
        return name_lane(w, file, local);
    }
    defs
}

/// a qualified path's head/mid segment — the module the prefix names,
/// at its file top ([`Def::Module`]). `None` = no module — the caller
/// keeps the bare-name fall-through on the ridden segment.
fn module_segment_defs(w: &World, file: FileId, segs: &[IdentId], is_ty: bool) -> Option<Vec<Def>> {
    let (tree, target_mod) = qualified_module(w, file, segs, is_ty)?;
    let target = tree.file_of(target_mod)?;
    Some(vec![module_def(&tree, target_mod, target)])
}

/// the qualified-path arm — a head/middle segment names the module the
/// prefix lands on ([`module_segment_defs`]; `[]` when the walk
/// fails — the bare lanes never read a qualified spelling). The TAIL
/// rides the member law keyed on the path's own receiver first (a
/// found or final-miss receiver ends the walk; an unknown receiver
/// falls through), then the module namespace lane with the cursor's
/// `is_ty` — authoritative: an unbound head is `[]`.
fn path_targets(w: &World, file: FileId, c: &Cursor) -> Vec<Def> {
    let Cursor::Path {
        node,
        segs,
        at,
        is_ty,
    } = c
    else {
        return Vec::new();
    };
    if at + 1 != segs.len() {
        // a head/middle segment — the module the prefix names. A walk
        // that fails keeps the bare-name fall-through on the ridden
        // segment — today's law, pinned (`Widget::new()`'s head answers
        // the import-bound struct): a DEAD qualified prefix is no
        // qualified spelling.
        let seg = path_seg(w.file(file).doc.ast(), *node, *at);
        // the prefix through the ridden segment: the landed module is
        // the segment's own namespace (never the tail's child)
        let prefix = &segs[..=*at];
        return match module_segment_defs(w, file, prefix, *is_ty) {
            Some(defs) => defs,
            None => name_lane(w, file, seg),
        };
    }
    // the tail's member law — the receiver is the segment before the
    // tail (the door derives it from the node)
    let ast = w.file(file).doc.ast();
    let sp = path_seg(ast, *node, *at).span;
    match member(w, file, sp.lo, *node) {
        MemberHit::Found(target) => return target_defs(w, &target),
        MemberHit::None => return Vec::new(),
        MemberHit::UnknownReceiver => {} // fall through
    }
    match qualified_scope(w, file, segs, *is_ty) {
        None => {
            // a SINGLE-segment type path is the bare-name lane's
            // spelling (`let b: Box2<int32>` over the import bound
            // `Box2` — the rename/edit set answers through the file
            // scope, never nothing)
            if segs.len() == 1 {
                let seg = path_seg(w.file(file).doc.ast(), *node, 0);
                return name_lane(w, file, seg);
            }
            Vec::new()
        }
        Some(scope) => {
            let mut defs: Vec<Def> = scope
                .types
                .iter()
                .map(|t| node_def(w, t.file, t.h))
                .collect();
            if !*is_ty {
                defs.extend(scope.consts.iter().map(|l| node_def(w, l.file, l.h)));
                defs.extend(scope.fns.iter().map(|f| node_def(w, f.file, f.h)));
            }
            defs
        }
    }
}

/// the member arm — today's member law (`member`), the target mapped
/// to `Def`s; an unknown receiver falls through to the name lanes on
/// the member's name (hover's law — the more informative answer; a
/// resolved receiver never falls through, and a final miss ends the
/// walk). The classification's (member, receiver) record feeds the
/// door — one derivation, no re-walk.
fn member_targets(w: &World, file: FileId, c: &Cursor) -> Vec<Def> {
    let Cursor::Member {
        node,
        recv,
        name: Some(n),
    } = c
    else {
        return Vec::new();
    };
    let sp = member_span(w.file(file).doc.ast(), *node);
    match crate::resolve::member_gated(w, file, sp.lo, Some((Some(*n), *recv))) {
        MemberHit::Found(target) => target_defs(w, &target),
        MemberHit::None => Vec::new(),
        // the bare-name fallback on the member's own name
        MemberHit::UnknownReceiver => name_lane(w, file, *n),
    }
}

/// the bare-name arm — the name lanes keyed on the cursor's own
/// recorded name; a record-literal label names a FIELD, never a
/// binding, so it resolves through the member law instead
fn name_targets(w: &World, file: FileId, c: &Cursor) -> Vec<Def> {
    let Cursor::Name {
        id, span, field_of, ..
    } = c
    else {
        return Vec::new();
    };
    let n = rut_ast::Name {
        ident: *id,
        span: *span,
    };
    if let Some(lit) = field_of {
        return match member::field_init(w, file, span.lo, *lit, n) {
            MemberHit::Found(target) => target_defs(w, &target),
            MemberHit::None | MemberHit::UnknownReceiver => Vec::new(),
        };
    }
    name_lane(w, file, n)
}

/// THE NAME LANES — the definition feature's layers 4-7, keyed on a
/// name: a capitalized or primitive name through the file scope's
/// types (a primitive with none is a miss), then the binding pass
/// (the declaring row), then the one-name refusal's candidate rows,
/// then the file scope's lets, then its free fns. `n` is the tree's
/// own `Name` — the text is its span read on the queried file's
/// document, the binding resolve keys on its id (a bare id names no
/// text — the one-way interner law).
pub(crate) fn name_lane(w: &World, file: FileId, n: rut_ast::Name) -> Vec<Def> {
    let d = w.file(file);
    let name = d.doc.text(n.span);
    // 4. type position — the file scope's spelled type (the ONE home)
    if is_cap(name) || crate::doc::is_primitive_ty(name) {
        let tys: Vec<Def> = file_scope(w, file, n.ident)
            .types
            .iter()
            .map(|t| node_def(w, t.file, t.h))
            .collect();
        if !tys.is_empty() {
            return tys;
        }
        // a primitive token with no surface decl (int32, boolean …) is a
        // miss — never a wrong jump
        if crate::doc::is_primitive_ty(name) {
            return Vec::new();
        }
    }
    // 5. the binding layer — locals/params/iter-vars, shadow-correct;
    // the declaring ident is the span-first contract
    if let Some(b) = rut_ast::resolve_binding(d.doc.bindings(), n.span.lo, n.ident) {
        let row = d
            .doc
            .bindings()
            .iter()
            .position(|r| std::ptr::eq(r, b))
            .expect("the binding pass answers a row of this doc");
        return vec![Def::Binding { file, row }];
    }
    // the one-name refusal — the walk answers the candidate list (the
    // peek is hover's; definition's gate silences it)
    if let Some(rows) = refusal_defs(w, file, n.ident) {
        return rows;
    }
    // 6. module-const use sites — the file scope's lets, every hit
    let scope = file_scope(w, file, n.ident);
    if !scope.consts.is_empty() {
        return scope
            .consts
            .iter()
            .map(|l| node_def(w, l.file, l.h))
            .collect();
    }
    // 7. fn names — the file scope's fns (free fns and body methods),
    // every hit
    if !scope.fns.is_empty() {
        return scope.fns.iter().map(|f| node_def(w, f.file, f.h)).collect();
    }
    // 8. a namespace binding — `import * as x from "…"` names the
    // module it binds (its barrel / own file top)
    if let Some(u) = d
        .imports()
        .into_iter()
        .find(|u| u.is_namespace() && u.ident() == n.ident)
    {
        return spec_module_defs(w, file, u.spec());
    }
    Vec::new()
}

/// a world node as a [`Def`] — the id joined back through identity
/// (the views carry `&File`; the answer keys files by id)
fn node_def(w: &World, f: &File, h: rut_ast::AnyHandle) -> Def {
    Def::Node {
        file: w.id_of(f),
        node: h,
    }
}

/// the one-name refusal's candidate rows as bare [`Def`]s — the walk's
/// honest multi-answer. An import row that binds nothing of its own has
/// no declaration to name (the spelling is the candidate), so it rides
/// the answer only through the hover's rendering, which reads
/// [`ambiguous_scope`]'s rows again for the provenance (which import
/// bound each — a bare `Def` carries none).
fn refusal_defs(w: &World, file: FileId, id: IdentId) -> Option<Vec<Def>> {
    let cands = ambiguous_scope(w, file, id)?;
    let defs: Vec<Def> = cands
        .iter()
        .filter_map(|c| match &c.row {
            CandRow::Ty(t) => Some(node_def(w, t.file, t.h)),
            CandRow::Const(l) => Some(node_def(w, l.file, l.h)),
            CandRow::Fn(f) => Some(node_def(w, f.file, f.h)),
            // a row that binds nothing: no declaration to name
            CandRow::Leaf(_) => None,
        })
        .collect();
    Some(defs)
}

/// a resolved member target as [`Def`]s — the target's declaring node
/// in its own file (every arm's view carries the owning type beside
/// the node)
fn target_defs(w: &World, target: &MemberTarget) -> Vec<Def> {
    let def = match target {
        MemberTarget::StructMember(m)
        | MemberTarget::PrimitiveMember(m)
        | MemberTarget::EnumMember(m)
        | MemberTarget::IfaceMember(m) => node_def(w, m.file, m.h),
        MemberTarget::Method(f) => node_def(w, f.file, f.h),
    };
    vec![def]
}

/// the pkg's ROOT file — where a bare specifier's click lands. Among
/// the world's `matches_pkg` files only the root-shaped ones count: the
/// root `index.rut` (`module_name == Some("")` — how a dep walk /
/// scan mounts the root) first, then the flat roots
/// (no module path — how a flat dep's root file mounts).
/// Equals once more tie-broken toward the
/// MOUNTED closure: a scheme'd origin (`file://`, `bundle:`) is a real
/// artifact this workspace pinned, the scheme-less one an ambient
/// embed answering for a name nothing mounted — the mount wins, the
/// embed is the fallback. No root-shaped file → `None` — an honest
/// miss, never a wrong jump.
pub(crate) fn pkg_root_index(w: &World, file: FileId, pkg: &str) -> Option<FileId> {
    // the queried file is no package's root by a path coincidence (a
    // document that IS the root rides the own lane before this door)
    let mut roots: Vec<FileId> = w
        .chain(file)
        .filter(|id| {
            *id != file
                && matches_pkg(w.file(*id), pkg)
                && w.file(*id)
                    .stamp
                    .module_name
                    .as_deref()
                    .is_none_or(|p| p.is_empty())
        })
        .collect();
    roots.sort_by_key(|id| {
        let f = w.file(*id);
        (
            f.stamp.module_path.is_none(),
            !f.stamp.origin.contains("://"),
        )
    });
    roots.into_iter().next()
}

/// a type head's declaration targets — typeDefinition's computed-head
/// lane (today's `ty_name_locations`): the type name here was REACHED
/// THROUGH A VALUE (a member's declared type, a binding's inferred
/// head, a module const's), not spelled at the cursor, so the
/// file-scope law does not gate it — the import graph restricts the
/// search ([`chain_for`]: the queried file's own decls plus the
/// packages its import edges name, and ambient rows), the
/// mounted-over-embed preference stages the hits ([`prefer_mounted`]),
/// and `None` when the name has no indexed decl there (a bare miss,
/// kept distinct from an empty hit list). Spelled type tokens answer
/// through the file scope (the name lanes).
pub(crate) fn type_targets(w: &World, file: FileId, id: IdentId) -> Option<Vec<Def>> {
    let defs: Vec<Def> = chain_for(w, file, id)
        .into_iter()
        .filter_map(|f| f.ty(id).map(|t| node_def(w, f, t.h)))
        .collect();
    // the mounted over the embed (`prefer_mounted`), so an ambient
    // twin never beats a real store mount here either
    let pairs: Vec<(&File, Def)> = defs.into_iter().map(|d| (w.file(d.file()), d)).collect();
    let hits = prefer_mounted(&pairs);
    match hits.as_slice() {
        [] => None,
        _ => Some(hits.into_iter().map(|(_, d)| d).collect()),
    }
}

/// the candidate files for a computed-head lookup — the queried file
/// itself, the packages its import edges name, and the ambient rows.
/// A computed head the file neither declares nor imports has no
/// foreign candidate: no flat-world sweep exists.
fn chain_for(w: &World, file: FileId, id: IdentId) -> Vec<&File> {
    let doc = w.file(file);
    // the specifiers resolve to PACKAGES: a bare specifier is its
    // dep's name, an own specifier the doc's own package
    let mut pkgs: Vec<&str> = Vec::new();
    for u in doc.imports() {
        let p = match rut_ast::parser::spec_kind(u.spec()) {
            Ok(SpecKind::Bare) => u.spec(),
            _ => match doc.stamp.package.as_deref() {
                Some(m) => m,
                None => continue,
            },
        };
        if !pkgs.contains(&p) {
            pkgs.push(p);
        }
    }
    let mut out: Vec<&File> = Vec::new();
    for id0 in w.chain(file) {
        let f = w.file(id0);
        let imported = pkgs.iter().any(|pkg| matches_pkg(f, pkg));
        let ambient = f.ty(id).is_some_and(|t| t.ambient());
        if id0 == file || imported || ambient {
            out.push(f);
        }
    }
    out
}
