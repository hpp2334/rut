//! The file scope — THE resolver every bare-name lane answers
//! through: what the QUERIED file binds by one name (own decls ∪
//! use-bound ∪ ambient), the qualified-path lane beside it, and the
//! two staged preferences every collector rides. The scopes' rows are
//! the views; the answers feed hover, definition, references, and the
//! completion tiers alike ([`crate::resolve::exports`] enumerates the
//! surfaces).
//!
//! Assignment law: a SCOPE or binding question lives here
//! (`file_scope` and its layers, `ambiguous_scope`, the one-name
//! refusal, the qualified lane, `prefer_mounted`);
//! a surface or enumeration question lives beside it in
//! [`crate::resolve::exports`].

use rut_ast::Vis;
use rut_compiler::ModuleId;

use crate::world::ty::Ty;
use crate::world::views::{ConstView, FnView, ModView, TyView, UseView};
use crate::world::{File, FileId, World};
/// one file-scope resolve — the layers' views in the walk order the
/// queries spell ([`file_scope`]). Every layer is exact inside:
/// own decls in source order, use-bound rows mounted-preferred
/// (`prefer_mounted`), ambient rows mounted-preferred.
#[derive(Clone, Default)]
pub(crate) struct FileScope<'a> {
    /// the type decls the scope binds, walk order
    pub types: Vec<TyView<'a>>,
    /// the module consts, walk order
    pub consts: Vec<ConstView<'a>>,
    /// the fns — free fns and body methods alike, walk order
    pub fns: Vec<FnView<'a>>,
}

impl<'a> FileScope<'a> {
    /// the next layer's rows join the walk order
    fn extend(&mut self, more: FileScope<'a>) {
        self.types.extend(more.types);
        self.consts.extend(more.consts);
        self.fns.extend(more.fns);
    }

    fn is_empty(&self) -> bool {
        self.types.is_empty() && self.consts.is_empty() && self.fns.is_empty()
    }
}

// ---- the file scope — the one resolver the flat doors re-spell ----

/// THE file-scope resolver — what the QUERIED file binds by `id`
/// (the name's interner id: the world's one table gives every file's
/// spelling the same id), walked in the compiler's layer order: the
/// file's own decls, then the name its use edges bind, then the
/// ambient primitive rows (the checker's wildcard-site split). A name
/// the file never binds answers an EMPTY scope — never a foreign
/// decl: sibling modules may share a name legally (the one-name
/// law's Act 1), and the old flat sweep answered for all of them.
/// This is the one home — hover, definition, and references answer
/// bare names through it (the flat doors re-spell it on top), the
/// same walk the completion tiers enumerate (`bare`, `use_exports`).
///
/// THE ONE-NAME LAW rides the front door: a name the file binds
/// TWICE by DISTINCT bindings ([`NameBindings::refused`]) is a file
/// the compiler refuses — the single-answer scope is EMPTY here
/// (never a pick between the bindings); the hover lists the
/// candidates through [`ambiguous_scope`].
pub(crate) fn file_scope<'a>(w: &'a World, file: FileId, id: rut_ast::IdentId) -> FileScope<'a> {
    let mut out = FileScope::default();
    let bindings = name_bindings(w, file, id);
    if bindings.refused() {
        return out;
    }
    out.extend(own_scope_of(w.file(file), id));
    bindings.layer2(w, file, id, &mut out);
    ambient_layers(w, file, id, &mut out);
    out
}

/// the type named `id` — the QUERIED file's view: the file's own
/// decl, the use-bound decl, or the ambient prelude row (the
/// mounted-over-embed preference survives INSIDE the ambient
/// layer — the mounted carrier over the embedded prelude, the
/// fallback shape the old flat `type_decl` carried). A name the
/// file never binds answers `None` — never a foreign decl
/// (sibling modules may share a name; the old flat sweep answered
/// for all of them).
pub(crate) fn type_decl<'a>(
    w: &'a World,
    file: FileId,
    id: rut_ast::IdentId,
) -> Option<TyView<'a>> {
    file_scope(w, file, id).types.into_iter().next()
}

/// the fns named `id` in the queried file's view — 0/1/many, the
/// honesty rule typed (the file scope's own fns + its use-bound +
/// ambient rows; a consumer that wants free fns only filters on
/// `owner()`)
pub(crate) fn functions<'a>(w: &'a World, file: FileId, id: rut_ast::IdentId) -> Vec<FnView<'a>> {
    file_scope(w, file, id).fns
}

/// a module const's type — the WRITTEN annotation when the decl carries
/// one, else the initializer-derived type (the same display-side
/// heuristic the binding pass uses, priced against THIS file's own
/// decls). The resolver's door: the view stays world-side
/// ([`ConstView::annotated`]) and names no layer above it — the split
/// that keeps the layering downward-only without changing an answer.
pub(crate) fn module_const_ty(w: &World, file: FileId, l: &ConstView<'_>) -> Option<Ty> {
    match l.annotated() {
        Some(t) => Some(t),
        None => {
            crate::resolve::ty_infer::expr_ty(w.file(file), &[w.file(file)], l.init(), &|_, _| None)
        }
    }
}

/// THE mid-edit candidates — the file binds `name` twice by
/// DISTINCT bindings ([`NameBindings::refused`]: two decls of its
/// own, two use leaves, a decl beside a leaf): the hover LISTS every
/// binding, each with its kind and provenance — the own decls first,
/// then each use leaf's rows with the `use` they rode. `None`
/// = the name binds once or never: the single-answer lanes answer
/// it. (Definition stays silent on an ambiguous name — never a
/// pick.)
pub(crate) fn ambiguous_scope<'a>(
    w: &'a World,
    file: FileId,
    id: rut_ast::IdentId,
) -> Option<Vec<Candidate<'a>>> {
    let bindings = name_bindings(w, file, id);
    if !bindings.refused() {
        return None;
    }
    let mut out: Vec<Candidate<'a>> = Vec::new();
    for t in &bindings.own.types {
        out.push(Candidate::own(CandRow::Ty(*t)));
    }
    for l in &bindings.own.consts {
        out.push(Candidate::own(CandRow::Const(*l)));
    }
    for f in &bindings.own.fns {
        out.push(Candidate::own(CandRow::Fn(*f)));
    }
    for m in &bindings.own.mods {
        out.push(Candidate::own(CandRow::Mod(*m)));
    }
    for u in &bindings.leaves {
        let mut rows = FileScope::default();
        leaf_scope(w, file, u, id, &mut rows);
        if rows.is_empty() {
            // the leaf binds nothing of its own (a miss, a
            // visibility gate) — the spelling itself is the
            // candidate
            out.push(Candidate::own(CandRow::Leaf(*u)));
            continue;
        }
        out.extend(rows.into_candidates(*u));
    }
    Some(out)
}

/// ONE name's bindings in the queried file — the analysis every
/// scope door reads ([`NameBindings`]): the own module-scope decls
/// and the explicit use leaves
fn name_bindings<'a>(w: &'a World, file: FileId, id: rut_ast::IdentId) -> NameBindings<'a> {
    NameBindings {
        own: own_binders(w.file(file), id),
        leaves: w
            .file(file)
            .uses()
            .into_iter()
            .filter(|u| u.ident() == id)
            .collect(),
    }
}

/// EVERY name the head's use edges bind — the file scope's layer 2
/// over all names at once (the same analysis
/// [`file_scope`] runs per name). Completion's enumeration gates
/// ride it: a foreign row is offered exactly when the file scope
/// would answer its name with it (a twice-bound name offers
/// nothing).
pub(crate) fn use_bound_scope<'a>(w: &'a World, file: FileId) -> FileScope<'a> {
    let doc = w.file(file);
    let mut names: Vec<rut_ast::IdentId> = doc.uses().iter().map(|u| u.ident()).collect();
    names.sort_unstable();
    names.dedup();
    let mut out = FileScope::default();
    for id in names {
        let bindings = name_bindings(w, file, id);
        if !bindings.refused() {
            bindings.layer2(w, file, id, &mut out);
        }
    }
    out
}

/// the one-name law's refusal for `id` in the queried file — it
/// binds the name twice by DISTINCT bindings
/// ([`NameBindings::refused`]): the compiler refuses the file at
/// the second spelling, so no lane PICKS an answer for it
/// (definition jumps nowhere; the hover lists the candidates)
pub(crate) fn one_name_refused(w: &World, file: FileId, id: rut_ast::IdentId) -> bool {
    name_bindings(w, file, id).refused()
}

/// The own-package package tree for the queried file's stamp.
fn own_pkg_tree<'a>(w: &'a World, file: FileId) -> crate::resolve::mods::PkgTree<'a> {
    crate::resolve::mods::PkgTree::of(w, w.file(file).stamp.module.as_deref(), file)
}

/// Is a `pub use` row declared in `row_file` visible to `consumer`? A
/// row in the consumer's OWN package may be package-private (law 2's
/// edge — the leaf's visibility is gated separately); a row in another
/// package must be a full `pub use` (law 3 is the across-package law,
/// and the wire carries no vis).
fn row_crosses(w: &World, consumer: FileId, row_file: &File, vis: Vis) -> bool {
    let same_pkg = match (
        row_file.stamp.module.as_deref(),
        w.file(consumer).stamp.module.as_deref(),
    ) {
        (Some(a), Some(b)) => a == b,
        (None, None) => true,
        _ => false,
    };
    if same_pkg {
        vis != Vis::Self_
    } else {
        vis == Vis::Pub
    }
}

/// The file a `pub use` row of one of `in_scope` targets for `id` —
/// the surface edge the compiler binds (law 3). The row's path resolves
/// through the package tree: an own-package head walks the intra-package
/// law, a foreign head walks the dependency's package tree over the
/// segments, and the walk is transitive with a seen-set. `[]` = no
/// re-export row, or a cycle.
pub(crate) fn reexport_target_files(
    w: &World,
    prefer: FileId,
    id: rut_ast::IdentId,
    in_scope: &[FileId],
) -> Vec<FileId> {
    fn resolve(
        w: &World,
        prefer: FileId,
        file: FileId,
        id: rut_ast::IdentId,
        seen: &mut Vec<(FileId, rut_ast::IdentId)>,
    ) -> Option<FileId> {
        if seen.iter().any(|(f, n)| *f == file && *n == id) {
            return None;
        }
        seen.push((file, id));
        let f = w.file(file);
        // the row's target is a declaration here — the walk's end
        if f.ty(id).is_some()
            || f.consts().into_iter().any(|l| l.ident() == id)
            || f.fns()
                .into_iter()
                .any(|fv| fv.ident() == id && fv.owner().is_none())
        {
            return Some(file);
        }
        let u = f
            .uses()
            .into_iter()
            .find(|u| u.ident() == id && row_crosses(w, prefer, f, u.vis()))?;
        let path = u.path();
        let (head, interior) = path.split_first()?;
        let interior: Vec<&str> = interior.iter().map(String::as_str).collect();
        let pkg = f.stamp.module.as_deref();
        let own = crate::resolve::mods::PkgTree::of(w, pkg, prefer);
        let target = match own.head(file, head) {
            Some(start) => {
                let walked = own.walk(start, &interior).unwrap_or(start);
                own.file_of(walked)
            }
            None => {
                let foreign = crate::resolve::mods::PkgTree::of(w, Some(head), prefer);
                foreign
                    .walk(foreign.root(), &interior)
                    .and_then(|m| foreign.file_of(m))
            }
        }?;
        resolve(w, prefer, target, id, seen)
    }
    let mut out: Vec<FileId> = Vec::new();
    for &start in in_scope {
        let mut seen = Vec::new();
        if let Some(t) = resolve(w, prefer, start, id, &mut seen) {
            if !out.contains(&t) {
                out.push(t);
            }
        }
    }
    out
}

/// The file and module node a name's re-export edge lands on: `cur`
/// when the name is a declaration there, the DECLARING module's node
/// when it is one of `cur`'s re-export rows (the chain walked to its
/// end).
fn declaring_file(
    _w: &World,
    tree: &crate::resolve::mods::PkgTree<'_>,
    prefer: FileId,
    cur_file: FileId,
    cur_mod: ModuleId,
    id: rut_ast::IdentId,
) -> (FileId, ModuleId) {
    if let Some(d) = tree.reexport_declaring(prefer, cur_mod, id) {
        if let Some(f) = tree.file_of(d) {
            return (f, d);
        }
    }
    (cur_file, cur_mod)
}

/// one EXPLICIT use leaf's resolve: an own-package head lands on
/// the walked module and binds the name's DECLARATION — its own decl
/// there, or the one its `pub use` re-export row names (law 5's walk:
/// the row carries its target, so the chain resolves to the declaring
/// module; a cycle binds nothing, and a row that names a DEPENDENCY is
/// law 3's surface edge — [`reexport_target_files`] follows it to the
/// declaring package's decl) — visible from the importing file
/// (the tree's visibility law; the compiler's own-use binding reads
/// the same walk and then the TARGET module's decl tables:
/// `fn_in`/`const_in`/`resolve_qualified_leaf_ty`). A module name is no
/// import (no module rows here). A foreign head rides the
/// cross-package lane.
fn leaf_scope<'a>(
    w: &'a World,
    file: FileId,
    u: &UseView<'a>,
    id: rut_ast::IdentId,
    out: &mut FileScope<'a>,
) {
    let path = u.path();
    let (head, interior) = (&path[0], &path[1..]);
    let mut tree = own_pkg_tree(w, file);
    let start = match tree.head(file, head) {
        Some(start) => Some(start),
        None => match tree.own_edge_target(file, head) {
            Some((t, m)) => {
                tree = t;
                Some(m)
            }
            None => None,
        },
    };
    let Some(start) = start else {
        if w.file(file).mods().iter().any(|m| m.name() == head) {
            return;
        }
        use_bound(w, file, u.pkg(), interior, id, out);
        return;
    };
    let segs: Vec<&str> = interior.iter().map(String::as_str).collect();
    let Some(cur_mod) = tree.walk(start, &segs) else {
        return;
    };
    let Some(cur_file) = tree.file_of(cur_mod) else {
        return;
    };
    let (cur_file, cur_mod) = declaring_file(w, &tree, file, cur_file, cur_mod, id);
    let from = tree.module_of(file).unwrap_or_else(|| tree.root());
    let mut rows = decl_rows_visible(w.file(cur_file), id, |vis| {
        tree.vis_crosses(from, cur_mod, vis)
    });
    // law 3's cross-package hand-off: the walked module's row names a
    // DEPENDENCY (the compiler hands the binding to that surface) — the
    // target's declaration is the answer, `pub` like any crossing leaf
    if rows.is_empty() {
        for t in reexport_target_files(w, file, id, &[cur_file]) {
            rows.extend(decl_rows_visible(w.file(t), id, |vis| vis == Vis::Pub));
        }
    }
    out.extend(rows);
}

/// one CROSS-package use edge's resolve — the (pkg, interior)
/// scope's `pub` decls of `name` (the compiler's leaf gate: "only
/// `pub` names cross packages" — a `pub(pkg)` row, a private, and
/// the module's own private imports never bind). The interior walk
/// rides the foreign package's tree (`PkgTree::walk_pub`); the walk's
/// own carrying law (the use tier's): a mod-carrying package scopes
/// the flat spelling to its root, a flat package's whole world
/// answers. The mounted-over-embed preference rides inside
/// ([`prefer_mounted`]); the queried file is excluded (layer 1 already
/// spoke for it — by identity).
fn use_bound<'a>(
    w: &'a World,
    file: FileId,
    pkg: &str,
    interior: &[String],
    id: rut_ast::IdentId,
    out: &mut FileScope<'a>,
) {
    let tree = crate::resolve::mods::PkgTree::of(w, Some(pkg), file);
    let segs: Vec<&str> = interior.iter().map(String::as_str).collect();
    let walked = if interior.is_empty() {
        Some(tree.root())
    } else {
        tree.walk_pub(&segs)
    };
    // the walk's own carrying law (the use tier's): a mod-carrying
    // package scopes the flat spelling to its root; a flat
    // package's whole world answers
    let carrying = w.chain(file).any(|id| {
        crate::resolve::pkg::matches_pkg(w.file(id), pkg) && w.file(id).stamp.mod_path.is_some()
    });
    let in_scope: Vec<FileId> = match walked {
        Some(m) if carrying => w
            .chain(file)
            .filter(|id| {
                crate::resolve::pkg::matches_pkg(w.file(*id), pkg) && tree.module_of(*id) == Some(m)
            })
            .collect(),
        _ => w
            .chain(file)
            .filter(|id| crate::resolve::pkg::matches_pkg(w.file(*id), pkg))
            .collect(),
    };
    let mut tys: Vec<(&File, TyView<'a>)> = Vec::new();
    let mut consts: Vec<(&File, ConstView<'a>)> = Vec::new();
    let mut fns: Vec<(&File, FnView<'a>)> = Vec::new();
    let asking = w.file(file).stamp.module.as_deref();
    for &id0 in &in_scope {
        if id0 == file {
            continue;
        }
        let f = w.file(id0);
        // only `pub` names cross packages
        if let Some(t) = f.ty(id).filter(|t| t.vis() == Vis::Pub) {
            tys.push((f, t));
        }
        for l in f.consts() {
            if l.ident() == id && l.vis() == Vis::Pub && crate::resolve::pkg::same_pkg(asking, f) {
                consts.push((f, l));
            }
        }
        // the use leaves bind free fns — methods are reached
        // through a receiver, never named bare
        for fv in f.fns() {
            if fv.ident() == id && fv.owner().is_none() && fv.vis() == Vis::Pub {
                fns.push((f, fv));
            }
        }
    }
    if tys.is_empty() && consts.is_empty() && fns.is_empty() {
        for t in reexport_target_files(w, file, id, &in_scope) {
            let f = w.file(t);
            if let Some(ty) = f.ty(id).filter(|t| t.vis() == Vis::Pub) {
                tys.push((f, ty));
            }
            for l in f.consts() {
                if l.ident() == id
                    && l.vis() == Vis::Pub
                    && crate::resolve::pkg::same_pkg(asking, f)
                {
                    consts.push((f, l));
                }
            }
            for fv in f.fns() {
                if fv.ident() == id && fv.owner().is_none() && fv.vis() == Vis::Pub {
                    fns.push((f, fv));
                }
            }
        }
    }
    out.types
        .extend(prefer_mounted(&tys).into_iter().map(|(_, t)| t));
    out.consts
        .extend(prefer_mounted(&consts).into_iter().map(|(_, l)| l));
    out.fns
        .extend(prefer_mounted(&fns).into_iter().map(|(_, f)| f));
}

/// layer 3 — the world's AMBIENT rows (the primitive items: the names
/// the checker binds in every file, no `use` needed). Ambient is
/// `ItemRef::Primitive` by kind — there are no ambient fns or structs.
/// The queried file is excluded (its own decls spoke at layer 1 — by
/// identity); the mounted carrier wins over the embedded tree — the
/// mounted-over-embed preference, the fallback shape the old flat
/// `type_decl` carried.
fn ambient_layers<'a>(w: &'a World, file: FileId, id: rut_ast::IdentId, out: &mut FileScope<'a>) {
    let mut tys: Vec<(&File, TyView<'a>)> = Vec::new();
    for id0 in w.chain(file) {
        if id0 == file {
            continue;
        }
        let f = w.file(id0);
        for t in f.types() {
            if t.ident() == id && t.ambient() {
                tys.push((f, t));
            }
        }
    }
    out.types
        .extend(super::prefer_mounted(&tys).into_iter().map(|(_, t)| t));
}

/// the computed-head lane — a type name REACHED THROUGH A VALUE
/// (the receiver's inferred `RequestBuilder`, a binding's type
/// head) is not a spelling the file binds, so the file-scope law
/// does not gate it: the candidate set is the asking file's own
/// declaration plus the pkgs the document's use edges NAME (the
/// import machinery's own shape), the world's flat
/// mounted-over-embed sweep the fallback. The lane answers a type
/// only when that set is ONE declaration — every hit the same node
/// after the body/mount staging; distinct candidates are the
/// one-name law's refusal and the lane is silent (never a pick
/// between the bindings). A spelled type token never rides this
/// door — the spelling lanes answer through [`file_scope`].
pub(crate) fn type_via_imports<'a>(
    w: &'a World,
    file: FileId,
    id: rut_ast::IdentId,
) -> Option<TyView<'a>> {
    let doc = w.file(file);
    // the heads resolve to PACKAGES: a foreign head is its pkg, an
    // own-package head (a `mod` edge, the own-pkg name) is the
    // doc's own package — the type behind the value lives where
    // the value's edge points
    let own = own_pkg_tree(w, file);
    let mut pkgs: Vec<&str> = Vec::new();
    for head in doc.uses().into_iter().map(|u| u.pkg()) {
        let p = match own.head(file, head) {
            Some(_) => doc.stamp.module.as_deref().unwrap_or(head),
            None => head,
        };
        if !pkgs.contains(&p) {
            pkgs.push(p);
        }
    }
    let mut hits: Vec<(&File, TyView<'a>)> = Vec::new();
    // the asking file's own declaration is a candidate like any
    // other: [`type_decl`]'s own lane answers a name the file binds
    // once, so it rides here exactly where the one-name law refused
    // the name there — and then it decides with the rest
    if let Some(t) = doc.ty(id) {
        hits.push((doc, t));
    }
    for pkg in &pkgs {
        for id0 in w
            .chain(file)
            .filter(|id0| crate::resolve::pkg::matches_pkg(w.file(*id0), pkg))
        {
            if id0 == file {
                continue;
            }
            let f = w.file(id0);
            if let Some(t) = f.ty(id) {
                hits.push((f, t));
            }
        }
    }
    let hits = prefer_mounted(&hits);
    // one DECLARATION answers — every hit the same node; a distinct
    // candidate is silence, never the old first-take. The staging
    // above is the preference (mounted over embeds), NOT a pick: what
    // survives it must still be one
    // declaration
    let mut one = hits.iter().map(|&(_, t)| t);
    if let Some(first) = one.next() {
        let same = one.all(|t| std::ptr::eq(t.file, first.file) && t.h == first.h);
        return same.then_some(first);
    }
    // the flat fallback — the old `type_decl` law, kept for the
    // computed heads ONLY: a type the doc neither declares nor
    // imports still navigates to its carrier (a mounted dep's type
    // with no use edge); the mounted carrier wins
    // over the embedded prelude. Spelled names never ride this —
    // the spelling lanes stop at [`file_scope`]. The staging is the
    // preference, never a pick: two same-named mounted types are two
    // declarations, and the lane answers NOTHING (the one-name law).
    let mut flat: Vec<(&File, TyView<'a>)> = Vec::new();
    for id0 in w.chain(file) {
        if id0 == file {
            continue;
        }
        let f = w.file(id0);
        if let Some(t) = f.ty(id) {
            flat.push((f, t));
        }
    }
    let staged = prefer_mounted(&flat);
    let mut one = staged.iter().map(|&(_, t)| t);
    let first = one.next()?;
    let same = one.all(|t| std::ptr::eq(t.file, first.file) && t.h == first.h);
    same.then_some(first)
}

// ---- the qualified path — the module namespace lane ----

/// the qualified-path lane — `head::…::tail` where the HEAD opens
/// a module the queried file binds. A qualified path is the other
/// explicit form of file-scope access (cross-module access is
/// qualified paths or use bindings), so the file scope answers
/// BOTH forms. Four head sources, each an established walk —
/// never a new rule:
/// - the OWN lane (the package tree's head): the doc's own
///   `mod` edge, an ancestor's edge, or the own-pkg name — any
///   declared edge walks (the intra-package rule);
/// - the doc's own `mod NAME;` edge read off the DeclMap — the
///   unstamped document's shape (the unnamed-owner law);
/// - a use-bound module leaf (`use calc::{ math }`) — the
///   cross-package `pub` walk (the package tree's `walk_pub`; a
///   walkable child is a namespace segment, never a bound name);
/// - a pkg-rooted DEP name (`calc::math::…`, the dep merely
///   declared) — the manifest's own naming (the dep stamps:
///   [`Stamp::dep`](crate::world::Stamp::dep) carries `module: Some(name)`), bound
///   AMBIENTLY by the compiler — "the manifest's own naming, never
///   a use's" — but ONLY when the dep carries a module tree ("a
///   flat dep — no module path can root inside") AND the path
///   roots INSIDE that tree: the dep root's own members are not
///   nameable by position (`calc::ctop()` refuses — "unknown name
///   `calc::ctop`", tree dep and flat dep alike; the use is their
///   only door).
///
/// The segments are the tree's ids (the ids compare); every walk's
/// text renders from the walk's own views and stamps (the mod-path
/// domain).
///
/// The TYPE ladder walks the own family ONLY
/// (the own package tree's head — `resolve_qualified_ty`'s law: a
/// used package's name in a type position refuses, "uses are the
/// only cross-package door"); the value ladder adds the two
/// cross-package heads. The interior segments walk the mounted
/// mod tree edge by edge (any declared edge intra-package,
/// `pub`-gated cross-package); the TAIL resolves against the
/// target module's DECLARATIONS ([`decl_rows_visible`] — the
/// compiler's qualified leaf is decls-plus-rows: an own-package
/// `pub use` row NAMES its target, so the tail follows law 5's walk
/// to the DECLARING module exactly as the compiler's `*_in` lookups
/// do; a cross-package path stays decls-only — the re-export edge is
/// a USE row's (the surface owns it), never a path chased across the
/// boundary — with the leaves tier-gated by visibility:
/// [`ModuleTree::vis_crosses`] against the reading file
/// intra-package, `pub`-only cross-package, ambient rows passing. A
/// head the file does not bind answers NONE — never the flat sweep.
pub(crate) fn qualified_scope<'a>(
    w: &'a World,
    file: FileId,
    segs: &[rut_ast::IdentId],
    is_ty: bool,
) -> Option<FileScope<'a>> {
    let (head, rest) = segs.split_first()?;
    let (tail, middles) = rest.split_last()?;
    let (tree, cur0, src) = module_head(w, file, *head, is_ty)?;
    // the dep-root source roots inside the dep's module tree — a
    // leaf directly behind the dep name is the dep root's own
    // member, which no position names
    if src == HeadSrc::DepRoot && middles.is_empty() {
        return None;
    }
    let cur = module_walk(w, &tree, cur0, src, middles)?;
    let mut cur_file = tree.file_of(cur)?;
    let mut cur_mod = cur;
    let cross = src != HeadSrc::Own;
    // an own-package leaf that names a re-export row resolves to the
    // DECLARING module (law 5's one walk); a cross-package leaf stays
    // decls-only — the surface owns that edge, never a path chase
    if !cross {
        (cur_file, cur_mod) = declaring_file(w, &tree, file, cur_file, cur_mod, *tail);
    }
    let mut scope = decl_rows_visible(w.file(cur_file), *tail, |_| true);
    // the leaf's fns are the module's own FREE fns — body methods
    // are type-scoped, never module rows
    scope.fns.retain(|f| f.owner().is_none());
    // the leaves tier-gate by visibility (the compiler's leaf rule);
    // the READER is the queried file, its module node its stamp
    let from = tree.module_of(file).unwrap_or_else(|| tree.root());
    let gate = |vis: Vis, ambient: bool| {
        ambient
            || if cross {
                vis == Vis::Pub
            } else {
                tree.vis_crosses(from, cur_mod, vis)
            }
    };
    scope.types.retain(|t| gate(t.vis(), t.ambient()));
    // no ambient fn exists: a fn leaf gates by its own visibility
    scope.fns.retain(|f| gate(f.vis(), false));
    // module consts cross NO package boundary through a qualified
    // path — intra-package heads only
    if cross {
        scope.consts.clear();
    } else {
        scope.consts.retain(|l| gate(l.vis(), false));
    }
    Some(scope)
}

/// the module file a qualified path's PREFIX lands on — the
/// head-plus-interior walk where every spelled segment names a
/// module (the mid-segment hover's target; each ladder renders
/// its own heads — the flag threads through)
pub(crate) fn qualified_module<'a>(
    w: &'a World,
    file: FileId,
    segs: &[rut_ast::IdentId],
    is_ty: bool,
) -> Option<(crate::resolve::mods::PkgTree<'a>, ModuleId)> {
    let (head, rest) = segs.split_first()?;
    let (tree, cur, src) = module_head(w, file, *head, is_ty)?;
    let landed = module_walk(w, &tree, cur, src, rest)?;
    Some((tree, landed))
}

/// the head's module node — the own family for both ladders, the
/// cross-package heads for the value ladder only; the source
/// marks the cross-package walks (everything beyond stays
/// `pub`-gated) and the dep root (its own members are no leaf).
fn module_head<'a>(
    w: &'a World,
    file: FileId,
    head: rut_ast::IdentId,
    is_ty: bool,
) -> Option<(crate::resolve::mods::PkgTree<'a>, ModuleId, HeadSrc)> {
    let doc = w.file(file);
    let own = crate::resolve::mods::PkgTree::of(w, doc.stamp.module.as_deref(), file);
    // 1. the own lane — the machinery's own walk (own/ancestor
    //    edges + the own-pkg head; the doc's stamp keys it). The id
    //    SELECTS the spelling: an own/ancestor edge's own rendering,
    //    or the stamped pkg name looked up forward
    if let Some(m) = own.head_id(file, head) {
        if own.file_of(m).is_some() {
            return Some((own, m, HeadSrc::Own));
        }
    }
    // 2. the doc's own mod edge off the DeclMap — the
    //    unstamped-doc shape (no doc context: the edge's own
    //    record walks, the unnamed-owner law finds the child)
    if let Some(m) = doc.mods().into_iter().find(|m| m.ident() == head) {
        if let Some((tree, child)) = own.own_edge_target(file, m.name()) {
            return Some((tree, child, HeadSrc::Own));
        }
    }
    // the TYPE ladder stops at the own family — a used package's
    // name in a type position refuses ("uses are the only
    // cross-package door")
    if is_ty {
        return None;
    }
    // 3. a use-bound module leaf — the cross-package pub walk
    for u in doc.uses() {
        if u.ident() != head {
            continue;
        }
        let pkg = u.pkg();
        let tree = crate::resolve::mods::PkgTree::of(w, Some(pkg), file);
        // the walk starts at the pkg root — the edge's interior
        // (after the pkg head) rides ahead of the leaf
        let mut walk: Vec<String> = u.path().into_iter().skip(1).collect();
        walk.push(u.name().to_string());
        let segs: Vec<&str> = walk.iter().map(String::as_str).collect();
        if let Some(m) = tree.walk_pub(&segs) {
            if tree.file_of(m).is_some() {
                return Some((tree, m, HeadSrc::UseBound));
            }
        }
    }
    // 4. a pkg-rooted DEP name — the manifest's own naming: the
    //    dep's ROOT module, stamped by the dep lanes
    //    ([`Stamp::dep`](crate::world::Stamp::dep) carries `module: Some(name)`),
    //    found by that stamp alone (a dep is manifest-named; no
    //    URI derivation lands it). The mounted carrier wins over
    //    the embedded prelude, and the dep must carry a module tree
    //    ("a flat dep — no module path can root inside"). The stamp's
    //    pkg name is looked up FORWARD (text in, id out) against the
    //    head id.
    let named = |f: &File| {
        f.stamp
            .module
            .as_deref()
            .and_then(|m| w.names.lookup(m))
            .is_some_and(|m| m == head)
            && f.stamp.mod_path.as_deref().is_none_or(|p| p.is_empty())
    };
    let tree_carrying = |f: &File| {
        !f.mods().is_empty()
            || w.chain(file).any(|x| {
                w.file(x)
                    .stamp
                    .module
                    .as_deref()
                    .and_then(|m| w.names.lookup(m))
                    == Some(head)
                    && w.file(x)
                        .stamp
                        .mod_path
                        .as_deref()
                        .is_some_and(|p| !p.is_empty())
            })
    };
    let root = w
        .chain(file)
        .find(|id| named(w.file(*id)) && w.file(*id).stamp.src_path.is_none())
        .or_else(|| w.chain(file).find(|id| named(w.file(*id))))?;
    if !tree_carrying(w.file(root)) {
        return None;
    }
    let pkg_name = w.file(root).stamp.module.as_deref()?;
    let tree = crate::resolve::mods::PkgTree::of(w, Some(pkg_name), file);
    let m = tree.root();
    tree.file_of(m)?;
    Some((tree, m, HeadSrc::DepRoot))
}

/// the interior walk — each segment a declared edge of the module
/// the walk stands at (the cross-package sources keep the use walk's
/// gate: only `pub` crosses)
fn module_walk(
    w: &World,
    tree: &crate::resolve::mods::PkgTree<'_>,
    mut cur: ModuleId,
    src: HeadSrc,
    segs: &[rut_ast::IdentId],
) -> Option<ModuleId> {
    for seg in segs {
        let cur_file = tree.file_of(cur)?;
        let edge = w
            .file(cur_file)
            .mods()
            .into_iter()
            .find(|m| m.ident() == *seg)?;
        if src != HeadSrc::Own && edge.vis() != Vis::Pub {
            return None;
        }
        let (child, _) = tree.tree().child(cur, edge.name())?;
        cur = child;
    }
    Some(cur)
}

/// where a qualified path's head resolved from — the walk's gates key
/// on it: the own family (any declared edge, the visibility dial),
/// the cross-package heads (the `pub` walk), the dep root (whose own
/// members no position names)
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum HeadSrc {
    Own,
    UseBound,
    DepRoot,
}

/// does the use-bound scope bind a row of `id` declared in `f`?
/// (The bare and type tiers' imported gate — one answer with
/// [`file_scope`].)
pub(crate) fn bound_has(bound: &FileScope<'_>, f: &File, id: rut_ast::IdentId) -> bool {
    bound
        .types
        .iter()
        .any(|t| std::ptr::eq(t.file, f) && t.ident() == id)
        || bound
            .fns
            .iter()
            .any(|fv| std::ptr::eq(fv.file, f) && fv.ident() == id)
        || bound
            .consts
            .iter()
            .any(|l| std::ptr::eq(l.file, f) && l.ident() == id)
}

/// the OWN layer of one file's scope — the shared core both scope
/// doors call: `f`'s DeclMap decls named `id`, source order.
/// [`file_scope`] layers the use-bound + ambient rows on top
/// (the BARE name's scope); the qualified leaf answers from this
/// alone plus law 5's re-export walk (`decl_rows_visible` on the
/// DECLARING module when the target re-exports the name).
pub(crate) fn own_scope_of<'a>(f: &'a File, id: rut_ast::IdentId) -> FileScope<'a> {
    let mut out = FileScope::default();
    if let Some(t) = f.ty(id) {
        out.types.push(t);
    }
    out.consts
        .extend(f.consts().into_iter().filter(|l| l.ident() == id));
    out.fns
        .extend(f.fns().into_iter().filter(|fv| fv.ident() == id));
    out
}

/// one file's OWN module-scope binders of `id` — every one, the
/// one-name registry's kinds: each type decl, each module const, each
/// FREE fn (body methods are type-scoped and never meet the law), each
/// `mod` edge
fn own_binders<'a>(f: &'a File, id: rut_ast::IdentId) -> OwnBinders<'a> {
    OwnBinders {
        types: f.types().into_iter().filter(|t| t.ident() == id).collect(),
        consts: f.consts().into_iter().filter(|l| l.ident() == id).collect(),
        fns: f
            .fns()
            .into_iter()
            .filter(|fv| fv.ident() == id && fv.owner().is_none())
            .collect(),
        mods: f.mods().into_iter().filter(|m| m.ident() == id).collect(),
    }
}

/// one file's DECLARATION rows of `id` — its own type / module const
/// / FREE fn (body methods are type-scoped, never module rows), each
/// passing `gate`: the leaf shape the compiler's use binding and its
/// qualified leaf both read (`fn_in`/`const_in`/the data tables of the
/// TARGET module)
fn decl_rows_visible<'a>(
    f: &'a File,
    id: rut_ast::IdentId,
    gate: impl Fn(Vis) -> bool,
) -> FileScope<'a> {
    let mut out = FileScope::default();
    if let Some(t) = f.ty(id).filter(|t| gate(t.vis())) {
        out.types.push(t);
    }
    out.consts.extend(
        f.consts()
            .into_iter()
            .filter(|l| l.ident() == id && gate(l.vis())),
    );
    out.fns.extend(
        f.fns()
            .into_iter()
            .filter(|fv| fv.ident() == id && fv.owner().is_none() && gate(fv.vis())),
    );
    out
}

/// ONE name's bindings in the queried file — what the own decls and
/// the use edges say, the analysis every scope door reads
/// ([`file_scope`], [`ambiguous_scope`],
/// [`use_bound_scope`]).
struct NameBindings<'a> {
    /// the doc's own module-scope decls of the name — the one-name
    /// registry's kinds (a type, a module const, a free fn, a `mod`
    /// edge; body methods are type-scoped and never meet the law)
    own: OwnBinders<'a>,
    /// the explicit use leaves naming it, source order
    leaves: Vec<UseView<'a>>,
}

impl<'a> NameBindings<'a> {
    /// THE ONE-NAME LAW's refusal — every shape the compiler refuses:
    /// the registry's three: two own decls ("duplicate name `mk` — the
    /// fn already declares it in this file"), two use leaves (an
    /// identical leaf twice included — "`use m::{ mk }` already
    /// binds it in this file"), and an own decl beside a leaf.
    fn refused(&self) -> bool {
        !matches!(
            (self.own.len(), self.leaves.len()),
            (0, 0) | (0, 1) | (1, 0)
        )
    }

    /// layer 2 — the ONE use binding's rows: the explicit leaf's
    /// resolve (an own decl shadows it — layer 1 already spoke)
    fn layer2(&self, w: &'a World, file: FileId, id: rut_ast::IdentId, out: &mut FileScope<'a>) {
        if !self.own.is_empty() {
            return;
        }
        if let Some(u) = self.leaves.first() {
            leaf_scope(w, file, u, id, out);
        }
    }
}

/// the doc's own module-scope decls of one name — the one-name
/// registry's kinds
struct OwnBinders<'a> {
    types: Vec<TyView<'a>>,
    consts: Vec<ConstView<'a>>,
    fns: Vec<FnView<'a>>,
    mods: Vec<ModView<'a>>,
}

impl OwnBinders<'_> {
    fn is_empty(&self) -> bool {
        self.len() == 0
    }

    fn len(&self) -> usize {
        self.types.len() + self.consts.len() + self.fns.len() + self.mods.len()
    }
}

/// one candidate of a twice-bound name — the row and the use edge
/// that bound it (`None` = the doc's own decl, or a leaf that binds
/// nothing: the spelling is the candidate)
pub(crate) struct Candidate<'a> {
    pub row: CandRow<'a>,
    /// the `use` leaf the row rode in on; `None` for the doc's own
    /// decl, or a leaf that binds nothing
    pub via: Option<UseView<'a>>,
}

impl<'a> Candidate<'a> {
    /// a row the doc declares itself (or a method beside a same-named
    /// free fn — the legal own ambiguity the fn lane lists)
    pub(crate) fn own(row: CandRow<'a>) -> Candidate<'a> {
        Candidate { row, via: None }
    }
}

/// a candidate's decl row — a type, a module const, a fn, a `mod` edge,
/// or a use leaf that binds nothing of its own
pub(crate) enum CandRow<'a> {
    Ty(TyView<'a>),
    Const(ConstView<'a>),
    Fn(FnView<'a>),
    Mod(ModView<'a>),
    Leaf(UseView<'a>),
}

impl<'a> FileScope<'a> {
    /// the scope's rows as candidates of ONE use binding, each beside
    /// the edge that bound it
    fn into_candidates(self, u: UseView<'a>) -> Vec<Candidate<'a>> {
        let mut out: Vec<Candidate<'a>> = Vec::new();
        for t in self.types {
            out.push(Candidate {
                row: CandRow::Ty(t),
                via: Some(u),
            });
        }
        for l in self.consts {
            out.push(Candidate {
                row: CandRow::Const(l),
                via: Some(u),
            });
        }
        for f in self.fns {
            out.push(Candidate {
                row: CandRow::Fn(f),
                via: Some(u),
            });
        }
        out
    }
}

// ---- the staged preference — mounted-over-embed ----

/// the ambient layer's mounted-over-embed pick: the MOUNTED carriers
/// (real origins) when any exist, else the embedded prelude — the
/// zero-fetch fallback (the old flat `type_decl`'s precedence, kept
/// as the ambient fallback shape). THE one home of the preference;
/// the collectors stage it before the one-name refusal, and the
/// inference pass's ctor lane rides it over its own window.
pub(crate) fn prefer_mounted<'a, T: Clone>(pairs: &[(&'a File, T)]) -> Vec<(&'a File, T)> {
    let mounted: Vec<(&File, T)> = pairs
        .iter()
        .filter(|(f, _)| f.stamp.src_path.is_none())
        .map(|(f, t)| (*f, t.clone()))
        .collect();
    if mounted.is_empty() {
        pairs.to_vec()
    } else {
        mounted
    }
}
