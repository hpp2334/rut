//! File modules in the editor index — the adapters that carry the
//! world's stamped files into rut-compiler's pure mod laws (the editor face
//! of the phase-3 semantic core).
//!
//! A package's files are keyed by the (module, mod_path) pair:
//! `module` is the bare pkg name a `use` path spells, `mod_path` the
//! full file-module path (`""` = the pkg root's `mod.rut`,
//! `"layout/grid"` = that child). The pair is a STAMP the mount lanes
//! lay down — a lookup keys on it exactly ([`matches_mod`]); the
//! `matches_pkg` URI-segment derivation answers the FLAT sweeps'
//! question only (which unnamed files speak for a package name) and
//! never lands a mod-tree lookup, so an unstamped file cannot
//! impersonate its package's root. Each file records the `mod NAME;`
//! edges its decl map carries; the mounted child lives in its own
//! file, found through the world at the child's mod path.
//! Declarations are the graph, exactly as the loader mounts them —
//! nothing here reads a directory listing.
//!
//! The WALKS are rut-compiler's, one home each — [`PkgTree`] builds
//! one package's tree per query and calls the law:
//! - own-package head → `ModuleTree::head`;
//! - intra-package interior walk → `ModuleTree::walk`;
//! - cross-package walk (every edge `pub`) → `ModuleTree::walk_pub`;
//! - visibility → `ModuleTree::vis_crosses`;
//! - re-export edges → `ModuleTree::reexport_edge`.

use std::collections::{BTreeMap, HashMap};

use rut_ast::Vis;
use rut_compiler::{ModuleId, ModuleTree, ModuleTreeBuilder, ReexportEdge};

use crate::world::{File, FileId, World};

/// does this file speak for `pkg`'s file module `path`? A mod-tree
/// lookup keys on the STAMP a mount laid down — the explicit manifest
/// name beside the mod path — never on a URI-segment derivation: an
/// unstamped file (`Stamp::scratch`/`Stamp::workspace` with no pkg)
/// must not land a package's root because its path happens to name
/// the package. A flat named file
/// (`mod_path` `None` — a single-file dep, a package's surface beside
/// its root) speaks for its package's ROOT only. `pkg` `None` matches
/// UNNAMED files only, and only where a face STAMPED the mod path.
pub fn matches_mod(f: &File, pkg: Option<&str>, path: &str) -> bool {
    match pkg {
        Some(p) => {
            f.stamp.module.as_deref() == Some(p)
                && match f.stamp.mod_path.as_deref() {
                    Some(mp) => mp == path,
                    // the flat shape sits at its package's root
                    None => path.is_empty(),
                }
        }
        None => f.stamp.module.is_none() && f.stamp.mod_path.as_deref() == Some(path),
    }
}

/// the world's file that IS `pkg`'s module `path`: the STAMPED tree
/// entry first (the mounted root's `(pkg, Some(""))` outranks a flat
/// one of the same package — a lib's surface beside its body), the
/// flat shape only when no stamped entry stands.
pub(crate) fn find_mod(w: &World, pkg: Option<&str>, path: &str) -> Option<FileId> {
    w.files()
        .find(|id| matches_mod(w.file(*id), pkg, path) && w.file(*id).stamp.mod_path.is_some())
        .or_else(|| w.files().find(|id| matches_mod(w.file(*id), pkg, path)))
}

/// One package's module tree for one query — the tree built from the
/// world's stamps, with the world's file ids bridged to its nodes and
/// its node names rendered back through `key` or `display`.
#[derive(Clone)]
pub(crate) struct PkgTree<'w> {
    w: &'w World,
    pkg: Option<Box<str>>,
    tree: ModuleTree,
    /// file → its module node (files of this package only)
    by_file: HashMap<FileId, ModuleId>,
}

impl<'w> PkgTree<'w> {
    /// THE stamp parse door: read the package's stamps once.
    pub(crate) fn of(w: &'w World, pkg: Option<&str>, prefer: FileId) -> PkgTree<'w> {
        let pkg = pkg.map(Box::from);
        let mine = |f: &File| f.stamp.module.as_deref() == pkg.as_deref();
        let root = root_file(w, pkg.as_deref(), &w.file(prefer).stamp.origin);
        let mut builder = ModuleTreeBuilder::new().own_name(pkg.as_deref().unwrap_or(""));
        let mut path_ids: HashMap<Box<str>, ModuleId> = HashMap::new();
        path_ids.insert("".into(), ModuleId::ROOT);
        // pick the winning file per stamped child path (first store
        // order), then mount its row: missing ancestors become fileless
        // nodes by themselves
        let mut winners: BTreeMap<Box<str>, FileId> = BTreeMap::new();
        for id in w.files() {
            let f = w.file(id);
            if !mine(f) {
                continue;
            }
            let Some(p) = f.stamp.mod_path.as_deref() else {
                continue;
            };
            if p.is_empty() {
                continue;
            }
            winners.entry(p.into()).or_insert(id);
        }
        let mut mounted: Vec<(FileId, ModuleId)> = Vec::new();
        for (p, id) in &winners {
            let f = w.file(*id);
            let rec = record_of(root, f);
            let node = builder.mount_row(p, Vis::Self_, rec.as_deref());
            mounted.push((*id, node));
            path_ids.insert(p.clone(), node);
        }
        // each mounted file's declared edges and re-export rows
        for (id, node) in &mounted {
            let f = w.file(*id);
            set_children_of(&mut builder, *node, f);
            set_reexports_of(&mut builder, *node, f);
        }
        // the root file (the first stamped root, a flat named file only
        // where no stamped root stands) fills the root
        if let Some(rf) = root {
            builder.set_file(ModuleId::ROOT, record_of(root, rf).as_deref());
            let edges = edges_of(rf);
            if !edges.is_empty() {
                builder.set_children(ModuleId::ROOT, edges.iter().map(|(n, v)| (n.as_str(), *v)));
            }
            set_reexports_of(&mut builder, ModuleId::ROOT, rf);
        }
        // the prefer document's own rows read first: its buffer is the
        // truth (its scope and re-export rows overwrite, its record fills)
        let doc = w.file(prefer);
        if mine(doc) {
            if let Some(p) = doc.stamp.mod_path.as_deref() {
                let rec = record_of(root, doc);
                let node = builder.mount_row(p, Vis::Self_, rec.as_deref());
                if !p.is_empty() {
                    path_ids.insert(p.into(), node);
                }
                let edges = edges_of(doc);
                if !edges.is_empty() || !p.is_empty() {
                    builder.set_children(node, edges.iter().map(|(n, v)| (n.as_str(), *v)));
                }
                set_reexports_of(&mut builder, node, doc);
                builder.set_file(node, rec.as_deref());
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
                None => ModuleId::ROOT,
                Some("") => ModuleId::ROOT,
                Some(p) => match path_ids.get(p) {
                    Some(&node) => node,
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

    /// the node of a file of THIS package; the flat shape (`mod_path`
    /// None under a named package) and an unnamed file answer the root;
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

    pub(crate) fn head(&self, file: FileId, head: &str) -> Option<ModuleId> {
        let from = self.module_of(file)?;
        self.tree.head(from, head)
    }

    /// the id selects its spelling in the file's `use` views, then
    /// `head`
    pub(crate) fn head_id(&self, file: FileId, head: rut_ast::IdentId) -> Option<ModuleId> {
        let doc = self.w.file(file);
        let mut cur = self.module_of(file)?;
        let mut mods = doc.mods();
        loop {
            if let Some(m) = mods.iter().find(|m| m.ident() == head) {
                return self.tree.head(cur, m.name());
            }
            let Some(parent) = self.tree.parent(cur) else {
                break;
            };
            let parent_key = self.tree.key(parent);
            let parent_file = find_mod(self.w, self.pkg.as_deref(), &parent_key)?;
            mods = self.w.file(parent_file).mods();
            cur = parent;
        }
        let pkg = self.pkg.as_deref()?;
        let spelled = (self.w.names.lookup(pkg) == Some(head)).then(|| pkg.to_string())?;
        self.head(file, &spelled)
    }

    /// resolve a document's own `mod NAME;` edge to a module node:
    /// the package tree's own child when it stands with a file, else
    /// an unnamed owner's legacy world scan for a file stamped at the
    /// child's mod path.
    pub(crate) fn own_edge_target(
        &self,
        owner: FileId,
        name: &str,
    ) -> Option<(PkgTree<'w>, ModuleId)> {
        let from = self.module_of(owner).unwrap_or_else(|| self.root());
        if let Some((child, _)) = self.tree.child(from, name) {
            if self.file_of(child).is_some() {
                return Some((self.clone(), child));
            }
        }
        if self.pkg.is_none() {
            let owner_path = self.w.file(owner).stamp.mod_path.as_deref().unwrap_or("");
            let key = if owner_path.is_empty() {
                name.to_string()
            } else {
                format!("{owner_path}/{name}")
            };
            let target = self
                .w
                .files()
                .find(|id| self.w.file(*id).stamp.mod_path.as_deref() == Some(key.as_str()))?;
            let tf = self.w.file(target);
            let tree = PkgTree::of(self.w, tf.stamp.module.as_deref(), target);
            let m = tree.module_of(target)?;
            return Some((tree, m));
        }
        None
    }

    pub(crate) fn walk(&self, start: ModuleId, segs: &[&str]) -> Option<ModuleId> {
        self.tree.walk(start, segs).ok()
    }

    /// `tree.walk_pub(self.root(), segs).ok()` — the LSP answers
    /// `Option` (it offers nothing rather than wrong names)
    pub(crate) fn walk_pub(&self, segs: &[&str]) -> Option<ModuleId> {
        self.tree.walk_pub(self.root(), segs).ok()
    }

    /// THE stamp door for node → file: `find_mod(w, pkg, &tree.key(id))`
    pub(crate) fn file_of(&self, id: ModuleId) -> Option<FileId> {
        find_mod(self.w, self.pkg.as_deref(), &self.tree.key(id))
    }

    pub(crate) fn display(&self, id: ModuleId) -> String {
        self.tree.display(id)
    }

    /// the module's declared label: the package's own name for the
    /// root, the node's `mod NAME;` segment for a child
    pub(crate) fn label(&self, id: ModuleId) -> Box<str> {
        if id == self.tree.root() {
            self.pkg.as_deref().unwrap_or("").into()
        } else {
            self.tree.name(id).into()
        }
    }

    pub(crate) fn vis_crosses(&self, from: ModuleId, def: ModuleId, vis: Vis) -> bool {
        self.tree.vis_crosses(from, def, vis)
    }

    /// the id selects its seed spelling in the file's `use` views, then
    /// the tree's own walk: `tree.reexport_edge(module, seed)`
    pub(crate) fn reexport_declaring(
        &self,
        prefer: FileId,
        module: ModuleId,
        id: rut_ast::IdentId,
    ) -> Option<ModuleId> {
        let file = if self.module_of(prefer) == Some(module) {
            prefer
        } else {
            self.file_of(module)?
        };
        let f = self.w.file(file);
        let u = f
            .uses()
            .into_iter()
            .find(|u| u.vis() != Vis::Self_ && u.ident() == id)?;
        let seed = u.name().to_string();
        match self.tree.reexport_edge(module, &seed) {
            ReexportEdge::Declaring(d) if d != module => Some(d),
            _ => None,
        }
    }

    pub(crate) fn tree(&self) -> &ModuleTree {
        &self.tree
    }
}

/// the `mod NAME;` edges a file offers
fn edges_of(f: &File) -> Vec<(String, Vis)> {
    f.mods()
        .into_iter()
        .map(|m| (m.name().to_string(), m.vis()))
        .collect()
}

fn set_children_of(builder: &mut ModuleTreeBuilder, id: ModuleId, f: &File) {
    let edges = edges_of(f);
    builder.set_children(id, edges.iter().map(|(n, v)| (n.as_str(), *v)));
}

/// a file's non-private `use` rows: `(the bound name, the full path)` —
/// the tree's re-export rows read off the file's use views.
fn set_reexports_of(builder: &mut ModuleTreeBuilder, id: ModuleId, f: &File) {
    let rows: Vec<(String, Vec<String>)> = f
        .uses()
        .into_iter()
        .filter(|u| u.vis() != Vis::Self_)
        .map(|u| {
            let name = u.name().to_string();
            let mut path = u.path();
            path.push(name.clone());
            (name, path)
        })
        .collect();
    builder.set_reexports(
        id,
        rows.iter()
            .map(|(n, p)| (n.as_str(), p.iter().map(String::as_str).collect())),
    );
}

/// The file that speaks for `pkg`'s ROOT module: the first stamped
/// `""` file in store order, a flat named file only where no stamped
/// root stands ([`matches_mod`]'s law) — and among roots of one package
/// name, the root whose origin's DIRECTORY prefixes the asking file's
/// origin (`of`) first: two mounted packages of one name answer the
/// root that OWNS the asking child. The first match stays the fallback
/// for a file no root prefixes. The display carrier's base: every record
/// is a mounted file's origin minus this file's directory.
fn root_file<'a>(w: &'a World, pkg: Option<&str>, of: &str) -> Option<&'a File> {
    let roots = |stamped: bool| -> Vec<&'a File> {
        w.files()
            .map(|id| w.file(id))
            .filter(|f| matches_mod(f, pkg, "") && f.stamp.mod_path.is_some() == stamped)
            .collect()
    };
    // the stamped shape first; a flat named file only where no stamped
    // root stands
    let mut staged = roots(true);
    if staged.is_empty() && pkg.is_some() {
        staged = roots(false);
    }
    staged
        .iter()
        .copied()
        .find(|f| origin_dir_prefixes(&f.stamp.origin, of))
        .or_else(|| staged.first().copied())
}

/// does `root`'s origin DIRECTORY prefix `of`'s path? The lexical
/// prefix test [`root_file`] prefers by — `file://` stripped the way
/// [`root_relative`] strips it, the directory cut at the last `/` (a
/// non-path origin names no directory, so it prefixes nothing).
fn origin_dir_prefixes(root: &str, of: &str) -> bool {
    fn path(origin: &str) -> &str {
        origin.strip_prefix("file://").unwrap_or(origin)
    }
    let root = path(root);
    let Some(i) = root.rfind('/') else {
        return false;
    };
    path(of).starts_with(&root[..=i])
}

/// The carrier fact both display lanes read: `origin`'s path RELATIVE
/// TO the package root file's DIRECTORY — `file:///ws/app/src/mod.rut`
/// plus `file:///ws/app/src/imp.rut` answers `imp.rut`, the dep walk's
/// rooted plain paths the same. A non-path origin (the prelude's
/// `builtin`, a store key) names no directory, so no relative path
/// exists: `None`, and the display law answers its bare form.
pub(crate) fn root_relative(root_origin: &str, origin: &str) -> Option<String> {
    fn path(origin: &str) -> &str {
        origin.strip_prefix("file://").unwrap_or(origin)
    }
    let (root, origin) = (path(root_origin), path(origin));
    let dir = root.rfind('/').map(|i| &root[..=i])?;
    let rel = origin.strip_prefix(dir)?;
    (!rel.is_empty()).then(|| rel.to_string())
}

/// The display record a mounted file carries: its origin's path
/// relative to the package root file's directory — the fact the tree's
/// `display` answers, derived ONCE. A directory-form origin, `builtin`
/// and a store key contribute none, so the bare law stands in.
fn record_of(root: Option<&File>, f: &File) -> Option<String> {
    root.and_then(|root| root_relative(&root.stamp.origin, &f.stamp.origin))
}
