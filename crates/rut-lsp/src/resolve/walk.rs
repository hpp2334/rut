//! The one walk from a caret to declarations (law L3). [`resolve`]
//! matches the classification ([`super::cursor::Cursor`]) to one of
//! six arms; the lane order inside each arm is binding. `[]` is a
//! miss; several is the candidate peek (hover's to render —
//! `definition` gates the one-name refusal's rows to `[]`, the
//! silence law).

use rut_ast::{ModDeclNode, UseNode, Vis};

use super::cursor::{member_span, path_seg, Cursor, UseAt};
use super::def::Def;
use crate::doc::is_cap;
use crate::resolve::pkg::{import_map, matches_pkg};
use crate::resolve::{
    ambiguous_scope, file_scope, member, prefer_mounted, qualified_module, qualified_scope,
    CandRow, MemberHit, MemberTarget,
};
use crate::world::{File, FileId, World};

/// the caret's resolutions — one arm per cursor kind
pub(crate) fn resolve(w: &World, file: FileId, c: &Cursor) -> Vec<Def> {
    match c {
        Cursor::Decl(d) => decl_targets(w, file, d),
        Cursor::Use { .. } => use_targets(w, file, c),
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

/// the decl-site arm: a `mod` edge resolves to its mounted child (the
/// child's file top — [`Def::Module`]); unmounted, the walk continues
/// into the name lanes on the edge's name, which answers nothing for a
/// lowercase edge. Every other decl answers itself.
fn decl_targets(w: &World, file: FileId, d: &Def) -> Vec<Def> {
    let Def::Node { node, .. } = d else {
        // a binding row IS the declaration (the self-jump)
        return vec![*d];
    };
    if let Some(m) = node.downcast::<ModDeclNode>() {
        let doc = w.file(file);
        let ast = doc.doc.ast();
        let md = m.get(ast);
        let name = doc.doc.text(md.name.span);
        // the child's mod path is `child_path(doc's mod path, NAME)`;
        // the `(pkg, mod_path)` pair keys the match — another
        // package's same-path child never leaks in. An unstamped doc
        // answers nothing here and falls through.
        if let Some(from) = w.file(file).stamp.mod_path.as_deref() {
            let child = rut_compiler::check::child_path(from, name);
            if let Some(mounted) =
                crate::resolve::mods::find_mod(w, w.file(file).stamp.module.as_deref(), &child)
            {
                return vec![Def::Module { file: mounted }];
            }
        }
        // unmounted: the name lanes on the edge's name (today's
        // fall-through)
        return name_lane(w, file, md.name);
    }
    vec![*d]
}

/// the use-edge arm — today's use-site lanes: the leaf (own lane's
/// visible rows, else the use graph's `pub` rows, else a module leaf's
/// file top), the head (the own lane's module file, else the pkg root
/// index), a middle segment (the own lane's mounting edge, else the
/// pub-walk's edge in the parent module). The cursor's segs are the
/// tree's ids; the PATH lanes' texts render from the use node's own
/// spans (the mod-tree domain)
fn use_targets(w: &World, file: FileId, c: &Cursor) -> Vec<Def> {
    let Cursor::Use { node, at, .. } = c else {
        return Vec::new();
    };
    let ast = w.file(file).doc.ast();
    let uh = node
        .downcast::<UseNode>()
        .expect("a use cursor rides a use node");
    let ud = uh.get(ast);
    let seg_text = |i: usize| w.file(file).doc.text(ud.path[i].span).to_string();
    match at {
        UseAt::Leaf(i) => {
            let leaf = ud.names[*i];
            // the one-name refusal: the walk answers the candidate
            // rows (definition's gate silences them — rule B)
            if let Some(rows) = refusal_defs(w, file, leaf.ident) {
                return rows;
            }
            let pkg = seg_text(0);
            // the OWN lane — the walk is the intra-package one (any
            // declared edge; the doc's own rows read for its own
            // scope), the leaf visibility-gates at the door
            if let Some(start) = crate::resolve::mods::position_head(w, file, &pkg) {
                let interior: Vec<String> = (1..ud.path.len()).map(seg_text).collect();
                return match crate::resolve::mods::position_walk(
                    w,
                    w.file(file).stamp.module.as_deref(),
                    file,
                    &start,
                    &interior,
                ) {
                    Some(p) => own_leaf_defs(w, file, &p, leaf),
                    None => Vec::new(),
                };
            }
            let walked = if ud.path.len() == 1 {
                Some(String::new())
            } else {
                let interior: Vec<String> = (1..ud.path.len()).map(seg_text).collect();
                crate::resolve::mods::use_walk(w, &pkg, file, &interior)
            };
            let defs = use_graph_defs(w, file, &pkg, walked.as_deref(), leaf.ident);
            if !defs.is_empty() {
                return defs;
            }
            // a MODULE leaf (`use calc::{ math }`): the walked module's
            // `pub` child opens at its file top — the pkg-head
            // convention
            if let Some(p) = walked {
                if let Some((child, _)) =
                    crate::resolve::mods::use_module_leaf(w, &pkg, &p, leaf.ident)
                {
                    return vec![Def::Module { file: child }];
                }
            }
            Vec::new()
        }
        UseAt::Head => {
            let pkg = seg_text(0);
            // the OWN lane — the package's own name starts at the root
            // module, an own mod edge at the edge's child (the
            // compiler's bare-head law)
            if let Some(start) = crate::resolve::mods::position_head(w, file, &pkg) {
                return match own_scope(w, file, &start) {
                    Some(f) => vec![Def::Module { file: f }],
                    None => Vec::new(),
                };
            }
            // the own lane missed: a head naming the asking file's own
            // package in a flat package is refused outright (the
            // compiler refuses the whole use line) — the walk answers
            // nothing, never the generic root lane
            if head_refused(w, file, &pkg) {
                return Vec::new();
            }
            // the pkg's ROOT file, picked once for every consumer
            pkg_root_index(w, file, &pkg)
                .map(|f| vec![Def::Module { file: f }])
                .unwrap_or_default()
        }
        UseAt::Segment(k) => {
            let pkg = seg_text(0);
            // the OWN lane — deeper segments walk intra-package, the
            // mounting edge in the parent module answers
            if let Some(start) = crate::resolve::mods::position_head(w, file, &pkg) {
                let interior: Vec<String> = (1..=*k).map(seg_text).collect();
                return match crate::resolve::mods::position_walk(
                    w,
                    w.file(file).stamp.module.as_deref(),
                    file,
                    &start,
                    &interior,
                ) {
                    Some(p) => own_edge_defs(w, file, &p),
                    None => Vec::new(),
                };
            }
            // the pub-walk's edge in the parent module
            let interior: Vec<String> = (1..=*k).map(seg_text).collect();
            let Some(walked) = crate::resolve::mods::use_walk(w, &pkg, file, &interior) else {
                return Vec::new();
            };
            let Some(parent) = crate::resolve::mods::find_mod(
                w,
                Some(&pkg),
                rut_compiler::check::parent_of(&walked),
            ) else {
                return Vec::new();
            };
            // the mounting edge — the id compares (the same spelling
            // in any file is one id)
            let Some(edge) = w
                .file(parent)
                .mods()
                .into_iter()
                .find(|m| m.ident() == ud.path[*k].ident)
            else {
                return Vec::new();
            };
            vec![Def::Node {
                file: parent,
                node: edge.h,
            }]
        }
    }
}

/// a qualified path's head/mid segment — the module the prefix names:
/// its mounting `mod NAME;` edge in the parent module's file
/// ([`Def::Node`] — today's law, keyed on the queried file's own entry
/// when the parent IS its module), else — where that resolution fails
/// (an unstamped document's own edge, a parent the world does not
/// carry) — the module itself at its file top ([`Def::Module`], the
/// plan's delta 6: the walked module stands). `None` = no module —
/// the caller keeps the bare-name fall-through on the ridden segment.
fn module_segment_defs(
    w: &World,
    file: FileId,
    segs: &[rut_ast::IdentId],
    is_ty: bool,
) -> Option<Vec<Def>> {
    let target = qualified_module(w, file, segs, is_ty)?;
    let path = crate::resolve::mods::mod_path_of(w.file(target));
    if path.is_empty() {
        // the package's own name — the root module, at its file top
        // (the pkg-head convention)
        return Some(vec![Def::Module { file: target }]);
    }
    // a `mod NAME;` edge in the parent module's file — inside the
    // TARGET's own package (the queried file's own entry when the
    // parent is the open document)
    let name = path.rsplit('/').next();
    let parent_path = rut_compiler::check::parent_of(path);
    let parent = if w.file(file).stamp.module.as_deref() == w.file(target).stamp.module.as_deref()
        && w.file(file).stamp.mod_path.as_deref() == Some(parent_path)
    {
        Some(file)
    } else {
        crate::resolve::mods::find_mod(w, w.file(target).stamp.module.as_deref(), parent_path)
    };
    let edge = parent.and_then(|p| {
        w.file(p)
            .mods()
            .into_iter()
            .find(|m| Some(m.name()) == name)
            .map(|m| Def::Node { file: p, node: m.h })
    });
    Some(match edge {
        Some(def) => vec![def],
        // the module stands, its edge unresolvable — the file top
        None => vec![Def::Module { file: target }],
    })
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
        // a head/middle segment — the module the prefix names: its
        // mounting edge, else (where the edge does not resolve) the
        // module at its file top (delta 6). A walk that fails keeps
        // the bare-name fall-through on the ridden segment — today's
        // law, pinned (`Widget::new()`'s head answers the use-bound
        // struct): a DEAD qualified prefix is no qualified spelling.
        let seg = path_seg(w.file(file).doc.ast(), *node, *at);
        return match module_segment_defs(w, file, &segs[..=*at], *is_ty) {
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
        None => Vec::new(),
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
        // a primitive token with no surface decl (i32, bool …) is a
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
    scope.fns.iter().map(|f| node_def(w, f.file, f.h)).collect()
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
/// honest multi-answer. A use leaf that binds nothing of its own has
/// no declaration to name (the spelling is the candidate), so it rides
/// the answer only through the hover's rendering, which reads
/// [`ambiguous_scope`]'s rows again for the provenance (which `use`
/// bound each — a bare `Def` carries none).
fn refusal_defs(w: &World, file: FileId, id: rut_ast::IdentId) -> Option<Vec<Def>> {
    let cands = ambiguous_scope(w, file, id)?;
    let defs: Vec<Def> = cands
        .iter()
        .filter_map(|c| match &c.row {
            CandRow::Ty(t) => Some(node_def(w, t.file, t.h)),
            CandRow::Const(l) => Some(node_def(w, l.file, l.h)),
            CandRow::Fn(f) => Some(node_def(w, f.file, f.h)),
            CandRow::Mod(m) => Some(node_def(w, m.file, m.h)),
            // a leaf that binds nothing: no declaration to name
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

/// the own-lane leaf: the walked mod path's scope answers the
/// declaring type / module-const / free-fn defs — each row VISIBLE from
/// the importing file (`rut_compiler::check::vis_crosses`: "import is no
/// visibility bypass" — a leaf the use line refuses jumps nowhere),
/// a `pub use` row followed to its DECLARING module (law 5's one
/// walk — the scope doors' `reexport_declaring`). `leaf` is the
/// tree's own `Name` — the id keys every row compare, the span
/// renders the spelling the module-leaf lane needs.
fn own_leaf_defs(w: &World, file: FileId, walked: &str, leaf: rut_ast::Name) -> Vec<Def> {
    // a re-export row NAMES its target: an own-package leaf resolves
    // through law 5's one walk (the scope doors' `reexport_declaring`)
    // to the DECLARING module; a direct leaf stays where it is
    let walked = super::scope::reexport_declaring(
        w,
        w.file(file).stamp.module.as_deref(),
        file,
        walked,
        leaf.ident,
    )
    .unwrap_or_else(|| walked.to_string());
    let Some(f) = own_scope(w, file, &walked) else {
        return Vec::new();
    };
    let from = w.file(file).stamp.mod_path.as_deref().unwrap_or("");
    let allows = |vis: Vis| rut_compiler::check::vis_crosses(from, &walked, vis);
    let scope = w.file(f);
    let mut defs: Vec<Def> = Vec::new();
    if let Some(t) = scope.ty(leaf.ident).filter(|t| allows(t.vis())) {
        defs.push(Def::Node { file: f, node: t.h });
    }
    if let Some(l) = scope
        .consts()
        .into_iter()
        .find(|l| l.ident() == leaf.ident && allows(l.vis()))
    {
        defs.push(Def::Node { file: f, node: l.h });
    }
    for fv in scope
        .fns()
        .into_iter()
        .filter(|f| f.ident() == leaf.ident && f.owner().is_none() && allows(f.vis()))
    {
        defs.push(Def::Node {
            file: f,
            node: fv.h,
        });
    }
    // law 3's cross-package hand-off: the walked module's row names a
    // DEPENDENCY (the compiler binds the row from that surface) — the
    // target's declaration is the answer, `pub` like any crossing leaf.
    // Only the kinds the surface carries: a module `const` has no row.
    if defs.is_empty() {
        for t in super::scope::reexport_target_files(w, file, leaf.ident, &[f]) {
            let target = w.file(t);
            if let Some(ty) = target.ty(leaf.ident).filter(|t| t.vis() == Vis::Pub) {
                defs.push(Def::Node {
                    file: t,
                    node: ty.h,
                });
            }
            for fv in target
                .fns()
                .into_iter()
                .filter(|f| f.ident() == leaf.ident && f.owner().is_none() && f.vis() == Vis::Pub)
            {
                defs.push(Def::Node {
                    file: t,
                    node: fv.h,
                });
            }
        }
    }
    defs
}

/// the own-lane interior segment: the walked path's mounting `mod
/// NAME;` edge in the parent module's file — the foreign lane's
/// target law, keyed on the own package
fn own_edge_defs(w: &World, file: FileId, walked: &str) -> Vec<Def> {
    let parent_path = rut_compiler::check::parent_of(walked);
    let Some(name) = walked.rsplit('/').next() else {
        return Vec::new();
    };
    let Some(parent) = own_scope(w, file, parent_path) else {
        return Vec::new();
    };
    let Some(edge) = w.file(parent).mods().into_iter().find(|m| m.name() == name) else {
        return Vec::new();
    };
    vec![Def::Node {
        file: parent,
        node: edge.h,
    }]
}

/// the scope file for a resolved own mod path — the queried file's
/// own entry when the path IS its own module, else the world file
/// stamped for the `(pkg, path)` pair. `None` = nothing speaks for
/// the path (an unmounted module — the callers answer empty).
fn own_scope(w: &World, file: FileId, walked: &str) -> Option<FileId> {
    if w.file(file).stamp.mod_path.as_deref() == Some(walked) {
        return Some(file);
    }
    crate::resolve::mods::find_mod(w, w.file(file).stamp.module.as_deref(), walked)
}

/// does the walk REFUSE this use head? The compiler's flat law: the
/// head names the asking file's own package, but the package has no
/// child module (`mod_head`'s own-spec arm refuses a flat tree), so
/// the whole use line is refused and nothing may answer for it. The
/// ONE predicate — the Head arm answers through it and the
/// completion tier reads it to stay silent.
pub(crate) fn head_refused(w: &World, file: FileId, pkg: &str) -> bool {
    crate::resolve::mods::position_head(w, file, pkg).is_none()
        && w.file(file).stamp.module.as_deref() == Some(pkg)
}

/// the pkg's ROOT file — where a pkg-head click lands. Among the
/// world's `matches_pkg` files only the root-shaped ones count: the
/// root `mod.rut` (`mod_path == Some("")` — how a dep walk /
/// bundle loader stamps the root) first, then the flat roots
/// (`mod_path == None` — how a flat dep's root file mounts).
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
                && crate::resolve::mods::mod_path_of(w.file(*id)).is_empty()
        })
        .collect();
    roots.sort_by_key(|id| {
        let f = w.file(*id);
        (f.stamp.mod_path.is_none(), !f.stamp.origin.contains("://"))
    });
    roots.into_iter().next()
}

/// where an imported name declares — strictly inside the named pkg's
/// files AND inside the walked mod path (`use gadgets::a::b::{ C }`
/// resolves C only in gadgets' module `a/b`; a walk the world cannot
/// satisfy falls back to the flat pkg — better a broad answer than
/// none, the `chain_for` law). Only `pub` rows bind a cross-package
/// leaf (the compiler's leaf gate — a private or `pub(pkg)` row the
/// use line refuses), and the queried file itself never exports to
/// its own import (layer 1 speaks for it).
fn use_graph_defs(
    w: &World,
    file: FileId,
    pkg: &str,
    mod_path: Option<&str>,
    id: rut_ast::IdentId,
) -> Vec<Def> {
    let in_scope: Vec<FileId> = match mod_path {
        Some(p) => {
            let scoped: Vec<FileId> = w
                .chain(file)
                .filter(|id| {
                    matches_pkg(w.file(*id), pkg)
                        && crate::resolve::mods::mod_path_of(w.file(*id)) == p
                })
                .collect();
            if scoped.is_empty() {
                w.chain(file)
                    .filter(|id| matches_pkg(w.file(*id), pkg))
                    .collect()
            } else {
                scoped
            }
        }
        None => w
            .chain(file)
            .filter(|id| matches_pkg(w.file(*id), pkg))
            .collect(),
    };
    let mut out: Vec<(&File, Def)> = Vec::new();
    for &fid in &in_scope {
        if fid == file {
            continue;
        }
        let f = w.file(fid);
        if let Some(t) = f.ty(id).filter(|t| t.vis() == Vis::Pub) {
            out.push((
                f,
                Def::Node {
                    file: fid,
                    node: t.h,
                },
            ));
        }
        if let Some(l) = f
            .consts()
            .into_iter()
            .find(|l| l.ident() == id && l.vis() == Vis::Pub)
        {
            out.push((
                f,
                Def::Node {
                    file: fid,
                    node: l.h,
                },
            ));
        }
        for fv in f
            .fns()
            .into_iter()
            .filter(|f| f.ident() == id && f.owner().is_none() && f.vis() == Vis::Pub)
        {
            out.push((
                f,
                Def::Node {
                    file: fid,
                    node: fv.h,
                },
            ));
        }
    }
    // no declaration in scope: a `pub use` re-export row of the dep is
    // the surface edge the compiler binds — its target is the answer.
    // The builtin package's declared `pub const` re-exports ride too
    // (`use builtin::{ NAN }` — law 3/9); an ordinary package's module
    // const still carries no crossing row.
    if out.is_empty() {
        let asking = w.file(file).stamp.module.as_deref();
        for t in super::scope::reexport_target_files(w, file, id, &in_scope) {
            let f = w.file(t);
            if let Some(ty) = f.ty(id).filter(|t| t.vis() == Vis::Pub) {
                out.push((
                    f,
                    Def::Node {
                        file: t,
                        node: ty.h,
                    },
                ));
            }
            if let Some(l) = f
                .consts()
                .into_iter()
                .find(|l| l.ident() == id && l.vis() == Vis::Pub && super::pkg::same_pkg(asking, f))
            {
                out.push((f, Def::Node { file: t, node: l.h }));
            }
            for fv in f
                .fns()
                .into_iter()
                .filter(|f| f.ident() == id && f.owner().is_none() && f.vis() == Vis::Pub)
            {
                out.push((
                    f,
                    Def::Node {
                        file: t,
                        node: fv.h,
                    },
                ));
            }
        }
    }
    // the mounted-over-embed preference (`prefer_mounted`): a real
    // store mount outranks an ambient embed answering the same name
    prefer_mounted(&out)
        .into_iter()
        .map(|(_, def)| def)
        .collect()
}

/// a type head's declaration targets — typeDefinition's computed-head
/// lane (today's `ty_name_locations`): the type name here was REACHED
/// THROUGH A VALUE (a member's declared type, a binding's inferred
/// head, a module const's), not spelled at the cursor, so the
/// file-scope law does not gate it — the use graph restricts the
/// search ([`chain_for`]), the mounted-over-embed preference stages
/// the hits ([`prefer_mounted`]), and `None` when the name has no
/// indexed decl anywhere (a bare miss, kept distinct from an empty
/// hit list). Spelled type tokens answer through the file scope (the
/// name lanes).
pub(crate) fn type_targets(w: &World, file: FileId, id: rut_ast::IdentId) -> Option<Vec<Def>> {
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

/// the world restricted to the pkg that declares `name` — the
/// computed-head lane's gate (typeDefinition's value-reached type
/// heads; the spelling lanes answer through the file scope instead).
/// An import the world cannot satisfy falls back to the flat world
/// (navigation for a computed head: better a broad answer than none)
fn chain_for(w: &World, file: FileId, id: rut_ast::IdentId) -> Vec<&File> {
    let imported = import_map(w.file(file));
    match imported.get(&id) {
        Some(pkg) => {
            let filtered: Vec<&File> = w
                .chain(file)
                .map(|id| w.file(id))
                .filter(|f| matches_pkg(f, pkg))
                .collect();
            if filtered.is_empty() {
                w.chain(file).map(|id| w.file(id)).collect()
            } else {
                filtered
            }
        }
        None => w.chain(file).map(|id| w.file(id)).collect(),
    }
}
