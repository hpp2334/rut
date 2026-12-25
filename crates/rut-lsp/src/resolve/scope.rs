//! The file scope — THE resolver every bare-name lane answers
//! through: what the QUERIED file binds by one name (own decls ∪
//! import-bound ∪ ambient), the qualified-path lane beside it, and the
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

use rut_ast::parser::SpecKind;
use rut_ast::{IdentId, Vis};
use rut_compiler::{ModuleEdges, ModuleId, ReexportEdge};

use crate::world::ty::Ty;
use crate::world::views::{ConstView, FnView, ImportView, TyView};
use crate::world::{File, FileId, World};

/// one file-scope resolve — the layers' views in the walk order the
/// queries spell ([`file_scope`]). Every layer is exact inside:
/// own decls in source order, import-bound rows mounted-preferred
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
/// file's own decls, then the name its import edges bind, then the
/// ambient primitive rows (the checker's wildcard-site split). A name
/// the file never binds answers an EMPTY scope — never a foreign
/// decl: sibling files may share a name legally (the one-name
/// law's Act 1), and the old flat sweep answered for all of them.
/// This is the one home — hover, definition, and references answer
/// bare names through it (the flat doors re-spell it on top), the
/// same walk the completion tiers enumerate (`bare`, `import_exports`).
///
/// THE ONE-NAME LAW rides the front door: a name the file binds
/// TWICE by DISTINCT bindings ([`NameBindings::refused`]) is a file
/// the compiler refuses — the single-answer scope is EMPTY here
/// (never a pick between the bindings); the hover lists the
/// candidates through [`ambiguous_scope`].
pub(crate) fn file_scope<'a>(w: &'a World, file: FileId, id: IdentId) -> FileScope<'a> {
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
/// decl, the import-bound decl, or the ambient prelude row (the
/// mounted-over-embed preference survives INSIDE the ambient
/// layer — the mounted carrier over the embedded prelude, the
/// fallback shape the old flat `type_decl` carried). A name the
/// file never binds answers `None` — never a foreign decl
/// (sibling files may share a name; the old flat sweep answered
/// for all of them).
pub(crate) fn type_decl<'a>(w: &'a World, file: FileId, id: IdentId) -> Option<TyView<'a>> {
    file_scope(w, file, id).types.into_iter().next()
}

/// the fns named `id` in the queried file's view — 0/1/many, the
/// honesty rule typed (the file scope's own fns + its import-bound +
/// ambient rows; a consumer that wants free fns only filters on
/// `owner()`)
pub(crate) fn functions<'a>(w: &'a World, file: FileId, id: IdentId) -> Vec<FnView<'a>> {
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
/// own, two import rows, a decl beside a row): the hover LISTS every
/// binding, each with its kind and provenance — the own decls first,
/// then each import row's target rows with the import they rode.
/// `None`
/// = the name binds once or never: the single-answer lanes answer
/// it. (Definition stays silent on an ambiguous name — never a
/// pick.)
pub(crate) fn ambiguous_scope<'a>(
    w: &'a World,
    file: FileId,
    id: IdentId,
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
    for u in &bindings.leaves {
        let mut rows = FileScope::default();
        leaf_scope(w, file, u, id, &mut rows);
        if rows.is_empty() {
            // the row binds nothing of its own (a miss, a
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
/// and the explicit import rows
fn name_bindings<'a>(w: &'a World, file: FileId, id: IdentId) -> NameBindings<'a> {
    NameBindings {
        own: own_binders(w.file(file), id),
        leaves: w
            .file(file)
            .imports()
            .into_iter()
            .filter(|u| u.ident() == id)
            .collect(),
    }
}

/// EVERY name the file's import edges bind — the file scope's layer 2
/// over all names at once (the same analysis
/// [`file_scope`] runs per name). Completion's enumeration gates
/// ride it: a foreign row is offered exactly when the file scope
/// would answer its name with it (a twice-bound name offers
/// nothing).
pub(crate) fn import_bound_scope<'a>(w: &'a World, file: FileId) -> FileScope<'a> {
    let doc = w.file(file);
    let mut names: Vec<IdentId> = doc.imports().iter().map(|u| u.ident()).collect();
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
pub(crate) fn one_name_refused(w: &World, file: FileId, id: IdentId) -> bool {
    name_bindings(w, file, id).refused()
}

/// The own-package package tree for the queried file's stamp.
fn own_pkg_tree<'a>(w: &'a World, file: FileId) -> crate::resolve::mods::PkgTree<'a> {
    crate::resolve::mods::PkgTree::of(w, w.file(file).stamp.module.as_deref(), file)
}

/// the record the queried file mounts under — its own `src/`-relative
/// path when its stamp carries one, the root record's spelling
/// otherwise (the resolver's own-specifier questions all ask from it)
fn record_of(f: &File) -> &str {
    f.stamp.record.as_deref().unwrap_or("index.rut")
}

/// ONE import row's resolve — the locally-bound name answers the
/// TARGET's declaration. An own-package specifier lands on the walked
/// module and binds the imported name's declaration — its own decl
/// there, or the one the module's re-export rows name (law 5's one
/// walk: the row carries its target, so the chain resolves to the
/// declaring file; a cycle binds nothing, and a row that names a
/// DEPENDENCY is law 3's surface edge —
/// [`reexport_target_files`] follows it to the declaring package's
/// decl) — visible from the importing file (the tree's visibility
/// law; the compiler's own import binding reads the same walk and
/// then the TARGET module's decl tables:
/// `fn_in`/`const_in`/`resolve_qualified_leaf_ty`). A namespace row
/// binds a module — never a leaf (the qualified lane answers
/// `x::…`). A bare specifier rides the cross-package lane.
fn leaf_scope<'a>(
    w: &'a World,
    file: FileId,
    u: &ImportView<'a>,
    _id: IdentId,
    out: &mut FileScope<'a>,
) {
    if u.is_namespace() {
        return; // a namespace binds a module, never a leaf
    }
    let target_id = u.imported_ident();
    match rut_ast::parser::spec_kind(u.spec()) {
        Ok(SpecKind::Bare) => dep_leaf(w, file, u.spec(), target_id, out),
        Ok(_) => own_leaf(w, file, u, target_id, out),
        Err(_) => {}
    }
}

/// ONE import row's target rows — the leaf resolve exposed for the
/// definition walk (the same lanes [`file_scope`]'s layer 2 rides,
/// keyed on the row's imported name)
pub(crate) fn import_leaf_scope<'a>(
    w: &'a World,
    file: FileId,
    u: &ImportView<'a>,
) -> FileScope<'a> {
    let mut out = FileScope::default();
    leaf_scope(w, file, u, u.ident(), &mut out);
    out
}

/// an OWN-package import row's resolve: the specifier's stem row, its
/// file, the imported name's declaration — the re-export walk first
/// (the chain to the declaring file), then the visibility gate
/// against the importing file.
fn own_leaf<'a>(
    w: &'a World,
    file: FileId,
    u: &ImportView<'a>,
    target_id: IdentId,
    out: &mut FileScope<'a>,
) {
    let tree = own_pkg_tree(w, file);
    let stem = match ModuleEdges::resolve(record_of(w.file(file)), u.spec()) {
        Ok(stem) => stem,
        Err(_) => return,
    };
    let Some(m) = tree.row_of_key(&stem) else {
        return;
    };
    let Some(f) = tree.file_of(m) else {
        return;
    };
    let seed = u.imported().to_string();
    let (f, m) = crate::resolve::mods::declaring_file(&tree, f, m, &seed);
    let from = tree.module_of(file).unwrap_or_else(|| tree.root());
    let mut rows = decl_rows_visible(w.file(f), target_id, |vis| tree.vis_crosses(from, m, vis));
    // law 3's cross-package hand-off: the walked module's row names a
    // DEPENDENCY (the compiler hands the binding to that surface) — the
    // target's declaration is the answer, `public` like any crossing leaf
    if rows.is_empty() {
        for t in reexport_target_files(w, file, target_id, &[f]) {
            rows.extend(decl_rows_visible(w.file(t), target_id, |vis| {
                vis == Vis::Pub
            }));
        }
    }
    out.extend(rows);
}

/// one BARE-specifier import row's resolve — the dep's barrel
/// surface's `public` decls of the imported name (the compiler's leaf
/// gate: "only `public` names cross packages" — a `public(pkg)` row,
/// a private, and the dep's own private imports never bind). The
/// mounted-over-embed preference rides inside
/// ([`prefer_mounted`]); the queried file is excluded (layer 1 already
/// spoke for it — by identity).
fn dep_leaf<'a>(w: &'a World, file: FileId, pkg: &str, id: IdentId, out: &mut FileScope<'a>) {
    let tree = crate::resolve::mods::PkgTree::of(w, Some(pkg), file);
    let root = tree.root();
    // the dep's barrel surface — the files whose row IS the root
    let mut placed = false;
    let mut tys: Vec<(&File, TyView<'a>)> = Vec::new();
    let mut consts: Vec<(&File, ConstView<'a>)> = Vec::new();
    let mut fns: Vec<(&File, FnView<'a>)> = Vec::new();
    let asking = w.file(file).stamp.module.as_deref();
    for id0 in w.chain(file) {
        if id0 == file {
            continue;
        }
        if !crate::resolve::pkg::matches_pkg(w.file(id0), pkg) {
            continue;
        }
        if tree.module_of(id0) != Some(root) {
            continue;
        }
        placed = true;
        let f = w.file(id0);
        collect_pub_rows(f, id, asking, &mut tys, &mut consts, &mut fns);
    }
    if !placed {
        // the tree cannot place the dep's files (an unstamped flat
        // dep) — its whole world window answers
        for id0 in w.chain(file) {
            if id0 == file || !crate::resolve::pkg::matches_pkg(w.file(id0), pkg) {
                continue;
            }
            let f = w.file(id0);
            collect_pub_rows(f, id, asking, &mut tys, &mut consts, &mut fns);
        }
    }
    if tys.is_empty() && consts.is_empty() && fns.is_empty() {
        for t in reexport_target_files(w, file, id, &w.chain(file).collect::<Vec<_>>()) {
            let f = w.file(t);
            collect_pub_rows(f, id, asking, &mut tys, &mut consts, &mut fns);
        }
    }
    out.types
        .extend(prefer_mounted(&tys).into_iter().map(|(_, t)| t));
    out.consts
        .extend(prefer_mounted(&consts).into_iter().map(|(_, l)| l));
    out.fns
        .extend(prefer_mounted(&fns).into_iter().map(|(_, f)| f));
}

/// the `public` rows of `f` named `id` — types, same-package consts,
/// free fns — pushed onto the dep-scope's staged lists
fn collect_pub_rows<'a>(
    f: &'a File,
    id: IdentId,
    asking: Option<&str>,
    tys: &mut Vec<(&'a File, TyView<'a>)>,
    consts: &mut Vec<(&'a File, ConstView<'a>)>,
    fns: &mut Vec<(&'a File, FnView<'a>)>,
) {
    if let Some(t) = f.ty(id).filter(|t| t.vis() == Vis::Pub) {
        tys.push((f, t));
    }
    for l in f.consts() {
        if l.ident() == id && l.vis() == Vis::Pub && crate::resolve::pkg::same_pkg(asking, f) {
            consts.push((f, l));
        }
    }
    // the import rows bind free fns — methods are reached
    // through a receiver, never named bare
    for fv in f.fns() {
        if fv.ident() == id && fv.owner().is_none() && fv.vis() == Vis::Pub {
            fns.push((f, fv));
        }
    }
}

/// layer 3 — the world's AMBIENT rows (the primitive items: the names
/// the checker binds in every file, no import needed). Ambient is
/// `ItemRef::Primitive` by kind — there are no ambient fns or structs.
/// The queried file is excluded (its own decls spoke at layer 1 — by
/// identity); the mounted carrier wins over the embedded tree — the
/// mounted-over-embed preference, the fallback shape the old flat
/// `type_decl` carried.
fn ambient_layers<'a>(w: &'a World, file: FileId, id: IdentId, out: &mut FileScope<'a>) {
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
/// declaration plus the packages the document's import edges NAME
/// (the import machinery's own shape), the world's flat
/// mounted-over-embed sweep the fallback. The lane answers a type
/// only when that set is ONE declaration — every hit the same node
/// after the body/mount staging; distinct candidates are the
/// one-name law's refusal and the lane is silent (never a pick
/// between the bindings). A spelled type token never rides this
/// door — the spelling lanes answer through [`file_scope`].
pub(crate) fn type_via_imports<'a>(w: &'a World, file: FileId, id: IdentId) -> Option<TyView<'a>> {
    let doc = w.file(file);
    // the specifiers resolve to PACKAGES: a bare specifier is its
    // dep's name, an own specifier the doc's own package — the type
    // behind the value lives where the value's edge points
    let mut pkgs: Vec<&str> = Vec::new();
    for u in doc.imports() {
        let p = match rut_ast::parser::spec_kind(u.spec()) {
            Ok(SpecKind::Bare) => u.spec(),
            _ => match doc.stamp.module.as_deref() {
                Some(m) => m,
                None => continue,
            },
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
    // with no import edge); the mounted carrier wins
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

/// the qualified-path lane — `head::…::tail` where the HEAD opens a
/// namespace the queried file binds and every middle nests one the
/// walk lands on. A qualified path is the other
/// explicit form of file-scope access (cross-file access is
/// qualified paths or import bindings), so the file scope answers
/// BOTH forms. The heads:
/// - an own namespace import (`import * as x from "./x"`) — the
///   target file's row, the intra-package law (`x::tail` reads the
///   target's surface);
/// - an own namespace re-export (`export * as y from "./y"`) — the
///   same walk (the row binds its name locally too);
/// - a bare-spec namespace (`import * as ink from "ink"`) — the
///   dependency's barrel row, the value ladder only (`public`-gated).
///
/// The interior segments nest through namespace re-export rows only
/// (the namespace law: a surface nests only through
/// `export * as y`); the TAIL resolves against the landed module's
/// DECLARATIONS ([`decl_rows_visible`] — the compiler's qualified
/// leaf is decls-plus-rows: an own-package re-export row NAMES its
/// target, so the tail follows law 5's walk to the DECLARING file
/// exactly as the compiler's `*_in` lookups
/// do; a cross-package path stays decls-only — the re-export edge is
/// an export row's (the surface owns it), never a path chased across
/// the boundary — with the leaves tier-gated by visibility:
/// [`ModuleTree::vis_crosses`] against the reading file
/// intra-package, `public`-only cross-package, ambient rows passing. A
/// head the file does not bind answers NONE — never the flat sweep.
pub(crate) fn qualified_scope<'a>(
    w: &'a World,
    file: FileId,
    segs: &[IdentId],
    is_ty: bool,
) -> Option<FileScope<'a>> {
    let (head, rest) = segs.split_first()?;
    let (tail, middles) = rest.split_last()?;
    let (tree, cur0, src) = module_head(w, file, *head, is_ty)?;
    let cur = module_walk(w, &tree, cur0, &src, middles)?;
    let mut cur_file = tree.file_of(cur)?;
    let mut cur_mod = cur;
    let cross = matches!(src, HeadSrc::Dep);
    // an own-package leaf that names a re-export row resolves to the
    // DECLARING file (law 5's one walk); a cross-package leaf stays
    // decls-only — the surface owns that edge, never a path chase
    if !cross {
        (cur_file, cur_mod) = declaring_file_by_id(w, &tree, cur_file, cur_mod, *tail);
    }
    let mut scope = decl_rows_visible(w.file(cur_file), *tail, |_| true);
    // the leaf's fns are the module's own FREE fns — body methods
    // are type-scoped, never module rows
    scope.fns.retain(|f| f.owner().is_none());
    // the leaves tier-gate by visibility (the compiler's leaf rule);
    // the READER is the queried file, its module row its stamp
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
    // consts gate by the leaf visibility like every other decl row
    // (an exported literal const is a public surface row)
    scope.consts.retain(|l| gate(l.vis(), false));
    Some(scope)
}

/// the module file a qualified path's PREFIX lands on — the
/// head-plus-interior walk where every spelled segment names a
/// namespace (the mid-segment hover's target; each ladder renders
/// its own heads — the flag threads through)
pub(crate) fn qualified_module<'a>(
    w: &'a World,
    file: FileId,
    segs: &[IdentId],
    is_ty: bool,
) -> Option<(crate::resolve::mods::PkgTree<'a>, ModuleId)> {
    let (head, rest) = segs.split_first()?;
    let (tree, cur, src) = module_head(w, file, *head, is_ty)?;
    let landed = module_walk(w, &tree, cur, &src, rest)?;
    Some((tree, landed))
}

/// the head's module row — a namespace binding of the queried file
/// (the import machinery's own shape); the source marks the
/// cross-package walk (everything beyond stays `public`-gated).
fn module_head<'a>(
    w: &'a World,
    file: FileId,
    head: IdentId,
    is_ty: bool,
) -> Option<(crate::resolve::mods::PkgTree<'a>, ModuleId, HeadSrc)> {
    let doc = w.file(file);
    // the file's own namespace bindings — `import * as x` and the
    // namespace re-export `export * as y` alike (the row binds its
    // name locally either way; duplicates are the one-name refusal)
    for u in doc.imports() {
        if !u.is_namespace() || u.ident() != head {
            continue;
        }
        let record = record_of(doc);
        let _ = is_ty;
        return match rut_ast::parser::spec_kind(u.spec()) {
            // a dependency's barrel — the namespace law reads a path
            // head in value AND type position alike
            Ok(SpecKind::Bare) => {
                let pkg = u.spec().to_string();
                let tree = crate::resolve::mods::PkgTree::of(w, Some(&pkg), file);
                let m = tree.root();
                tree.file_of(m)?;
                Some((tree, m, HeadSrc::Dep))
            }
            Ok(_) => {
                let stem = ModuleEdges::resolve(record, u.spec()).ok()?;
                let tree = own_pkg_tree(w, file);
                let m = tree.row_of_key(&stem)?;
                tree.file_of(m)?;
                Some((tree, m, HeadSrc::Own))
            }
            Err(_) => None,
        };
    }
    None
}

/// the interior walk — each segment a namespace the module the walk
/// stands at re-exports (the namespace law: a surface nests only
/// through `export * as y`); the cross-package source keeps the
/// `public` gate on every row
fn module_walk(
    w: &World,
    tree: &crate::resolve::mods::PkgTree<'_>,
    mut cur: ModuleId,
    src: &HeadSrc,
    segs: &[IdentId],
) -> Option<ModuleId> {
    for seg in segs {
        let cur_file = tree.file_of(cur)?;
        // the id selects the spelling: the walked file's namespace
        // re-export row named `seg`
        let seed = w
            .file(cur_file)
            .imports()
            .into_iter()
            .find(|u| u.is_namespace() && u.vis() != Vis::Self_ && u.ident() == *seg)
            .map(|u| u.name().to_string())?;
        let (child, vis) = tree.namespace_child(cur, &seed)?;
        if matches!(src, HeadSrc::Dep) && vis != Vis::Pub {
            return None;
        }
        cur = child;
    }
    Some(cur)
}

/// where a qualified path's head resolved from — the walk's gates key
/// on it: the own family (the tree's visibility dial) or the
/// cross-package dep barrel (`public`-only beyond the head)
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum HeadSrc {
    Own,
    Dep,
}

/// does the import-bound scope bind a row of `id` declared in `f`?
/// (The bare and type tiers' imported gate — one answer with
/// [`file_scope`].)
pub(crate) fn bound_has(bound: &FileScope<'_>, f: &File, id: IdentId) -> bool {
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
/// [`file_scope`] layers the import-bound + ambient rows on top
/// (the BARE name's scope); the qualified leaf answers from this
/// alone plus law 5's re-export walk (`decl_rows_visible` on the
/// DECLARING file when the target re-exports the name).
pub(crate) fn own_scope_of<'a>(f: &'a File, id: IdentId) -> FileScope<'a> {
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
/// FREE fn (body methods are type-scoped and never meet the law)
fn own_binders<'a>(f: &'a File, id: IdentId) -> OwnBinders<'a> {
    OwnBinders {
        types: f.types().into_iter().filter(|t| t.ident() == id).collect(),
        consts: f.consts().into_iter().filter(|l| l.ident() == id).collect(),
        fns: f
            .fns()
            .into_iter()
            .filter(|fv| fv.ident() == id && fv.owner().is_none())
            .collect(),
    }
}

/// one file's DECLARATION rows of `id` — its own type / module const
/// / FREE fn (body methods are type-scoped, never module rows), each
/// passing `gate`: the leaf shape the compiler's import binding and
/// its qualified leaf both read (`fn_in`/`const_in`/the data tables of
/// the TARGET module)
fn decl_rows_visible<'a>(f: &'a File, id: IdentId, gate: impl Fn(Vis) -> bool) -> FileScope<'a> {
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
/// the import edges say, the analysis every scope door reads
/// ([`file_scope`], [`ambiguous_scope`],
/// [`import_bound_scope`]).
struct NameBindings<'a> {
    /// the doc's own module-scope decls of the name — the one-name
    /// registry's kinds (a type, a module const, a free fn;
    /// body methods are type-scoped and never meet the law)
    own: OwnBinders<'a>,
    /// the explicit import rows naming it, source order
    leaves: Vec<ImportView<'a>>,
}

impl<'a> NameBindings<'a> {
    /// THE ONE-NAME LAW's refusal — every shape the compiler refuses:
    /// the registry's three: two own decls ("duplicate name `mk` — the
    /// function already declares it in this file"), two import rows (an
    /// identical row twice included — "`import m::{ mk }` already
    /// binds it in this file"), and an own decl beside a row.
    fn refused(&self) -> bool {
        !matches!(
            (self.own.len(), self.leaves.len()),
            (0, 0) | (0, 1) | (1, 0)
        )
    }

    /// layer 2 — the ONE import binding's rows: the row's resolve (an
    /// own decl shadows it — layer 1 already spoke)
    fn layer2(&self, w: &'a World, file: FileId, id: IdentId, out: &mut FileScope<'a>) {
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
}

impl OwnBinders<'_> {
    fn is_empty(&self) -> bool {
        self.len() == 0
    }

    fn len(&self) -> usize {
        self.types.len() + self.consts.len() + self.fns.len()
    }
}

/// one candidate of a twice-bound name — the row and the import edge
/// that bound it (`None` = the doc's own decl, or a row that binds
/// nothing: the spelling is the candidate)
pub(crate) struct Candidate<'a> {
    pub row: CandRow<'a>,
    /// the import row the target rode in on; `None` for the doc's own
    /// decl, or a row that binds nothing
    pub via: Option<ImportView<'a>>,
}

impl<'a> Candidate<'a> {
    /// a row the doc declares itself (or a method beside a same-named
    /// free fn — the legal own ambiguity the fn lane lists)
    pub(crate) fn own(row: CandRow<'a>) -> Candidate<'a> {
        Candidate { row, via: None }
    }
}

/// a candidate's decl row — a type, a module const, a fn,
/// or an import row that binds nothing of its own
pub(crate) enum CandRow<'a> {
    Ty(TyView<'a>),
    Const(ConstView<'a>),
    Fn(FnView<'a>),
    Leaf(ImportView<'a>),
}

impl<'a> FileScope<'a> {
    /// the scope's rows as candidates of ONE import binding, each beside
    /// the edge that bound it
    fn into_candidates(self, u: ImportView<'a>) -> Vec<Candidate<'a>> {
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

// ---- the re-export walk — the tree rows and the foreign hand-off ----

/// The files a name's re-export rows declare in — the tree's one walk
/// per in-scope start: an own `export { x } from "./n"` row lands on
/// the DECLARING file (the chain the tree collapses), a row that
/// names a DEPENDENCY lands on the dep's `public` decls (law 3's
/// surface edge). `id` keys the seed spelling: the start file's own
/// export rows spelled `id`. `[]` = no re-export row, or a cycle.
pub(crate) fn reexport_target_files(
    w: &World,
    prefer: FileId,
    id: IdentId,
    in_scope: &[FileId],
) -> Vec<FileId> {
    let mut out: Vec<FileId> = Vec::new();
    for &start in in_scope {
        let f = w.file(start);
        let tree = crate::resolve::mods::PkgTree::of(w, f.stamp.module.as_deref(), prefer);
        let Some(m) = tree.module_of(start) else {
            continue;
        };
        // the seed spelling: any exported name spelled `id` in the
        // start file — its export edges' local names. A `package`-tier
        // edge (`export(pkg) … from`) crosses only inside ITS OWN
        // package: the asking file's stamp must match the exporter's
        let Some(seed) = f
            .imports()
            .into_iter()
            .find(|u| {
                u.ident() == id
                    && match u.vis() {
                        Vis::Pub => true,
                        Vis::Pkg => f.stamp.module == w.file(prefer).stamp.module,
                        Vis::Self_ => false,
                    }
            })
            .map(|u| u.name().to_string())
        else {
            continue;
        };
        match tree.tree().reexport_edge(m, &seed) {
            ReexportEdge::Declaring(d) if d != m => {
                if let Some(t) = tree.file_of(d) {
                    if !out.contains(&t) {
                        out.push(t);
                    }
                }
            }
            ReexportEdge::Foreign(_) => {
                for t in crate::resolve::mods::foreign_surface_files(w, prefer, id, &[start]) {
                    if !out.contains(&t) {
                        out.push(t);
                    }
                }
            }
            _ => {}
        }
    }
    out
}

/// the qualified tail's declaring file — [`declaring_file`] keyed by
/// id: the target file's own export row spelled `id` seeds the walk
/// (the id compares; the row key is the spelling).
fn declaring_file_by_id(
    w: &World,
    tree: &crate::resolve::mods::PkgTree<'_>,
    cur_file: FileId,
    cur_mod: ModuleId,
    id: IdentId,
) -> (FileId, ModuleId) {
    let seed = w
        .file(cur_file)
        .imports()
        .into_iter()
        .find(|u| u.vis() != Vis::Self_ && u.ident() == id)
        .map(|u| u.name().to_string());
    match seed {
        Some(s) => crate::resolve::mods::declaring_file(tree, cur_file, cur_mod, &s),
        None => (cur_file, cur_mod),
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
