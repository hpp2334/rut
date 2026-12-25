//! File modules in the editor index — the adapters that carry the
//! world's stamped files into rut-compiler's pure mod laws (the editor face
//! of the phase-3 semantic core).
//!
//! A package's files are keyed by the (module, mod_path) pair:
//! `module` is the bare pkg name an import's bare specifier spells,
//! `mod_path` the module KEY — [`rut_compiler::ModuleEdges::key_of`] of the
//! file's record (`""` = the pkg root's `index.rut`, `"layout/grid"` =
//! that file), computed at the stamp. The pair is a STAMP the mount lanes
//! lay down — a lookup keys on it exactly ([`matches_mod`]); the
//! `matches_pkg` URI-segment derivation answers the FLAT sweeps'
//! question only (which unnamed files speak for a package name) and
//! never lands a mod-tree lookup, so an unstamped file cannot
//! impersonate its package's root. Each file records its own-package
//! `export … from` edges; the tree's re-export rows are read off them.
//! Declarations are the graph, exactly as the loader mounts them —
//! nothing here reads a directory listing.
//!
//! The WALKS are rut-compiler's, one home each — [`PkgTree`] builds
//! one package's tree per query and calls the law:
//! - namespace heads and interior walks → `ModuleTree::row_of_key` /
//!   `ModuleTree::namespace_child`;
//! - visibility → `ModuleTree::vis_crosses`;
//! - re-export edges → `ModuleTree::reexport_edge`.

use std::collections::{HashMap, HashSet};

use rut_ast::parser::SpecKind;
use rut_ast::{ImportClause, ImportNode, Vis};
use rut_compiler::{
    ModuleEdges, ModuleId, ModuleTree, ModuleTreeBuilder, ReexportEdge, ReexportTarget,
};

use crate::world::{File, FileId, World};

/// does this file speak for `pkg`'s module `key`? A mod-tree
/// lookup keys on the STAMP a mount laid down — the explicit manifest
/// name beside the module key — never on a URI-segment derivation: an
/// unstamped file ([`crate::world::Stamp::scratch`]/`workspace` with no pkg)
/// must not land a package's root because its path happens to name
/// the package. A flat named file
/// (no record — a single-file dep, a package's surface beside
/// its root) speaks for its package's ROOT only. `pkg` `None` matches
/// UNNAMED files only, and only where a face STAMPED the mod path.
pub fn matches_mod(f: &File, pkg: Option<&str>, key: &str) -> bool {
    match pkg {
        Some(p) => {
            f.stamp.module.as_deref() == Some(p)
                && match f.stamp.mod_path.as_deref() {
                    Some(mp) => mp == key,
                    // the flat shape sits at its package's root
                    None => key.is_empty(),
                }
        }
        None => f.stamp.module.is_none() && f.stamp.mod_path.as_deref() == Some(key),
    }
}

/// the world's file that IS `pkg`'s module `key`: the STAMPED tree
/// entry first (the mounted root's `(pkg, Some(""))` outranks a flat
/// one of the same package — a lib's surface beside its body), the
/// flat shape only when no stamped entry stands.
pub(crate) fn find_mod(w: &World, pkg: Option<&str>, key: &str) -> Option<FileId> {
    w.files()
        .find(|id| matches_mod(w.file(*id), pkg, key) && w.file(*id).stamp.record.is_some())
        .or_else(|| w.files().find(|id| matches_mod(w.file(*id), pkg, key)))
}

/// One package's module tree for one query — the tree built from the
/// world's stamps (one row per stamped record), with the world's file
/// ids bridged to its rows and its row names rendered back through
/// `key` or `record`.
#[derive(Clone)]
pub(crate) struct PkgTree<'w> {
    w: &'w World,
    pkg: Option<Box<str>>,
    tree: ModuleTree,
    /// file → its module row (files of this package only)
    by_file: HashMap<FileId, ModuleId>,
}

impl<'w> PkgTree<'w> {
    /// THE stamp parse door: read the package's stamps once — one row
    /// per stamped record, each file's `export … from` edges set as
    /// its re-export rows. The prefer document's buffer is the truth:
    /// its rows overwrite (set_reexports replaces, first-wins rows
    /// answer its record).
    pub(crate) fn of(w: &'w World, pkg: Option<&str>, prefer: FileId) -> PkgTree<'w> {
        let pkg = pkg.map(Box::from);
        let mine = |f: &File| f.stamp.module.as_deref() == pkg.as_deref();
        let mut builder = ModuleTreeBuilder::new();
        // one row per stamped record, store order (first row wins on a
        // repeated record)
        for id in w.files() {
            let f = w.file(id);
            if mine(f) {
                if let Some(rec) = f.stamp.record.as_deref() {
                    builder.add_row(rec);
                }
            }
        }
        // each file's re-export rows, read off its `export … from`
        // edges; the prefer document's rows land last — its buffer is
        // the truth
        for id in w.files() {
            let f = w.file(id);
            if mine(f) {
                if let Some(rec) = f.stamp.record.as_deref() {
                    let node = builder.add_row(rec);
                    let rows = reexport_rows(f, rec);
                    builder.set_reexports(
                        node,
                        rows.iter().map(|(n, v, t)| (n.as_str(), *v, t.clone())),
                    );
                }
            }
        }
        if let Some(rec) = w.file(prefer).stamp.record.as_deref() {
            if mine(w.file(prefer)) {
                let node = builder.add_row(rec);
                let rows = reexport_rows(w.file(prefer), rec);
                builder.set_reexports(
                    node,
                    rows.iter().map(|(n, v, t)| (n.as_str(), *v, t.clone())),
                );
            }
        }
        let tree = builder.build();
        let mut by_file: HashMap<FileId, ModuleId> = HashMap::new();
        for id in w.files() {
            let f = w.file(id);
            if !mine(f) {
                continue;
            }
            let node = match f.stamp.mod_path.as_deref() {
                None => tree.root(),
                Some(k) => match tree.row_of_key(k) {
                    Some(node) => node,
                    None => continue,
                },
            };
            by_file.insert(id, node);
        }
        PkgTree {
            w,
            pkg,
            tree,
            by_file,
        }
    }

    pub(crate) fn root(&self) -> ModuleId {
        self.tree.root()
    }

    /// the row of a file of THIS package; the flat shape (no record
    /// under a named package) and an unnamed file answer the root;
    /// `None` = the file is not a file of this tree's package
    pub(crate) fn module_of(&self, file: FileId) -> Option<ModuleId> {
        let f = self.w.file(file);
        if f.stamp.module.as_deref() != self.pkg.as_deref() {
            return None;
        }
        match f.stamp.mod_path.as_deref() {
            None => Some(self.root()),
            Some("") => Some(self.root()),
            Some(_) => self.by_file.get(&file).copied(),
        }
    }

    /// the module row a KEY names — the namespace walk's answer
    pub(crate) fn row_of_key(&self, key: &str) -> Option<ModuleId> {
        self.tree.row_of_key(key)
    }

    /// THE stamp door for row → file: `find_mod(w, pkg, &tree.key(id))`
    pub(crate) fn file_of(&self, id: ModuleId) -> Option<FileId> {
        find_mod(self.w, self.pkg.as_deref(), &self.tree.key(id))
    }

    /// the module's declared label: the package's own name for the
    /// root, the key (the whole name) for a child
    pub(crate) fn label(&self, id: ModuleId) -> Box<str> {
        if id == self.tree.root() {
            self.pkg.as_deref().unwrap_or("").into()
        } else {
            self.tree.key(id).into()
        }
    }

    pub(crate) fn vis_crosses(&self, from: ModuleId, def: ModuleId, vis: Vis) -> bool {
        self.tree.vis_crosses(from, def, vis)
    }

    /// the row `name`'s re-export edge lands on — `None` when the name
    /// is a declaration of `module` itself (no edge), a dependency
    /// (`Foreign`), or a cycle. The chain inside the tree collapses a
    /// chain of re-exports to its declaring row.
    pub(crate) fn reexport_declaring(&self, module: ModuleId, seed: &str) -> Option<ModuleId> {
        match self.tree.reexport_edge(module, seed) {
            ReexportEdge::Declaring(d) if d != module => Some(d),
            _ => None,
        }
    }

    /// the dependency an exported name's row leaves by — the surface
    /// edge the compiler binds (law 3's hand-off: the dep's own
    /// surface owns the name)
    pub(crate) fn reexport_foreign(&self, module: ModuleId, seed: &str) -> Option<String> {
        match self.tree.reexport_edge(module, seed) {
            ReexportEdge::Foreign(dep) => Some(dep),
            _ => None,
        }
    }

    /// the namespace child: `of`'s row `name` when it re-exports a
    /// NAMESPACE — the target row, beside the edge's vis
    pub(crate) fn namespace_child(&self, of: ModuleId, name: &str) -> Option<(ModuleId, Vis)> {
        self.tree.namespace_child(of, name)
    }

    pub(crate) fn tree(&self) -> &ModuleTree {
        &self.tree
    }
}

/// a file's re-export rows, read off its `export … from` edges: `(the
/// bound name, the edge's vis, what the edge names)`. An own-package
/// specifier resolves through [`ModuleEdges::resolve`] from the
/// file's record; a bare specifier names the dependency it leaves by.
/// Private imports (`Vis::Self_`) bind nothing on the surface and
/// contribute no rows.
fn reexport_rows(f: &File, record: &str) -> Vec<(String, Vis, ReexportTarget)> {
    let ast = f.doc.ast();
    let mut out: Vec<(String, Vis, ReexportTarget)> = Vec::new();
    for &h in f.import_handles() {
        let Some(u) = h.downcast::<ImportNode>() else {
            continue;
        };
        let d = u.get(ast);
        let vis = d.vis();
        if vis == Vis::Self_ {
            continue;
        }
        let kind = rut_ast::parser::spec_kind(&d.spec.text);
        let own_segs = |spec: &str| -> Option<Vec<Box<str>>> {
            let stem = ModuleEdges::resolve(record, spec).ok()?;
            Some(stem.split('/').map(Box::from).collect())
        };
        match &d.clause {
            ImportClause::Named(names) => match kind {
                Ok(SpecKind::Bare) => {
                    for n in names {
                        let local = n.alias.unwrap_or(n.name);
                        out.push((
                            f.doc.text(local.span).to_string(),
                            vis,
                            ReexportTarget::Foreign(
                                d.spec.text.clone().into_boxed_str(),
                                f.doc.text(n.name.span).into(),
                            ),
                        ));
                    }
                }
                Ok(_) => {
                    let Some(segs) = own_segs(&d.spec.text) else {
                        continue;
                    };
                    for n in names {
                        let local = n.alias.unwrap_or(n.name);
                        out.push((
                            f.doc.text(local.span).to_string(),
                            vis,
                            ReexportTarget::Own(segs.clone(), f.doc.text(n.name.span).into()),
                        ));
                    }
                }
                Err(_) => {}
            },
            ImportClause::Namespace(n) => {
                if !matches!(
                    kind,
                    Ok(SpecKind::Root | SpecKind::FromRoot | SpecKind::Relative)
                ) {
                    continue;
                }
                let Some(segs) = own_segs(&d.spec.text) else {
                    continue;
                };
                out.push((
                    f.doc.text(n.span).to_string(),
                    vis,
                    ReexportTarget::Namespace(segs),
                ));
            }
        }
    }
    out
}

/// The file a dep-surface re-export row of `id` declares in — the rows
/// of `in_scope`'s files followed through [`PkgTree::reexport_foreign`]:
/// the named dependency's files carrying `id` as a `public` decl (the
/// compiler's leaf gate: only `public` names cross packages). `[]` =
/// no foreign row, or the dep mounts nothing with that name.
pub(crate) fn foreign_surface_files(
    w: &World,
    prefer: FileId,
    id: rut_ast::IdentId,
    in_scope: &[FileId],
) -> Vec<FileId> {
    let mut out: Vec<FileId> = Vec::new();
    for &start in in_scope {
        let f = w.file(start);
        let tree = PkgTree::of(w, f.stamp.module.as_deref(), prefer);
        let Some(m) = tree.module_of(start) else {
            continue;
        };
        // the seed spelling: any exported name spelled `id` in the
        // start file — its own export edges' local names
        let Some(seed) = f
            .imports()
            .into_iter()
            .find(|u| u.vis() != Vis::Self_ && u.ident() == id)
            .map(|u| u.name().to_string())
        else {
            continue;
        };
        let Some(dep) = tree.reexport_foreign(m, &seed) else {
            continue;
        };
        for fid in w.chain(prefer) {
            let df = w.file(fid);
            if df.stamp.module.as_deref() != Some(dep.as_str()) || fid == start {
                continue;
            }
            let has = df.ty(id).is_some_and(|t| t.vis() == Vis::Pub)
                || df
                    .consts()
                    .iter()
                    .any(|l| l.ident() == id && l.vis() == Vis::Pub)
                || df
                    .fns()
                    .iter()
                    .any(|fv| fv.ident() == id && fv.owner().is_none() && fv.vis() == Vis::Pub);
            if has && !out.contains(&fid) {
                out.push(fid);
            }
        }
    }
    out
}

/// The file and module row a name's re-export edge lands on: `cur`
/// when the name is a declaration there, the DECLARING module's row
/// when it is one of `cur`'s re-export rows (the chain walked to its
/// end). `seed` is the name AS SPELLED AT THE TARGET — the consumer's
/// imported name or the qualified tail, the same spelling the row
/// keys on.
pub(crate) fn declaring_file(
    tree: &PkgTree<'_>,
    cur_file: FileId,
    cur_mod: ModuleId,
    seed: &str,
) -> (FileId, ModuleId) {
    if let Some(d) = tree.reexport_declaring(cur_mod, seed) {
        if let Some(f) = tree.file_of(d) {
            return (f, d);
        }
    }
    (cur_file, cur_mod)
}

/// the own-package records a package's world window carries, name
/// order — the specifier tier's candidates. A stem both spellings
/// offer (`x.rut` beside `x/index.rut`) is listed ONCE, with the
/// ambiguity flagged (the R2 sentence the walk and the compile name).
pub(crate) fn own_records(w: &World, pkg: Option<&str>) -> Vec<(String, bool)> {
    let mut stems: Vec<String> = Vec::new();
    let mut records: Vec<&str> = Vec::new();
    let mut dupes: HashSet<String> = HashSet::new();
    for id in w.files() {
        let f = w.file(id);
        if f.stamp.module.as_deref() != pkg {
            continue;
        }
        let Some(rec) = f.stamp.record.as_deref() else {
            continue;
        };
        if records.contains(&rec) {
            continue; // the same record mounted twice — one stem
        }
        records.push(rec);
        let key = ModuleEdges::key_of(rec);
        if key.is_empty() {
            continue; // the root's barrel spells `@`, offered below
        }
        if stems.contains(&key) {
            dupes.insert(key);
        } else {
            stems.push(key);
        }
    }
    stems.sort();
    stems
        .into_iter()
        .map(|s| {
            let ambiguous = dupes.contains(&s);
            (s, ambiguous)
        })
        .collect()
}
