//! The module-tree law: one package's module rows, and the visibility
//! and re-export walks over them. One home for every lane that asks
//! "which file is this module, and may this file see that
//! declaration?" — the compiler, the driver, and the editor carry
//! their trees into the same methods.
//!
//! THE ROW LAW: inside the resolver a module is a [`ModuleId`] — a row
//! of its package's [`ModuleTree`]. ONE number: row `i` of the tree is
//! row `i` of the package's `PkgFiles` map (the one-module law), so
//! `ModuleId(i)` addresses both. A module's key is its record's stem —
//! [`ModuleEdges::key_of`] of the file the row was laid from — and the
//! key is the row's identity: no parent links, no name segments, no
//! edges (a module is a file; nothing declares one — the tree-is-a-set
//! law). The rows carry the file's re-export rows: the `export … from`
//! edges its imports re-spell, and the namespace re-exports.

use std::collections::BTreeMap;

use rut_ast::Vis;

/// A module of one package — a row of its [`ModuleTree`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ModuleId(pub(crate) u32);

impl ModuleId {
    /// the package root — row 0, present whether the package is flat or not
    pub const ROOT: ModuleId = ModuleId(0);
}

/// One module row: the module's key (its record's stem), its record,
/// and the re-export rows its file's `export … from` edges spell.
#[derive(Clone, Debug)]
struct Node {
    /// the module's key — `""` on the root
    key: Box<str>,
    /// the record the row was laid from (`index.rut`, `a/b.rut`)
    record: Box<str>,
    /// this file's re-export rows: the name the module re-exports →
    /// the edge's vis and the target. A `public(pkg)` re-export
    /// crosses inside the package only.
    reexports: BTreeMap<Box<str>, (Vis, ReexportTarget)>,
}

/// What one re-export row's edge names — the loader spells it off the
/// importing file's `export … from` edge.
#[derive(Clone, Debug)]
pub enum ReexportTarget {
    /// an own-package edge: the target module's key segments, then the
    /// leaf name as the target spells it (`export { a as b } from
    /// "./imp"` binds `b` → the module `imp`, leaf `a`)
    Own(Vec<Box<str>>, Box<str>),
    /// a dependency's name crossing this file's surface
    /// (`export { panic } from "builtin"`): the dep's name, then the
    /// leaf name the dep's barrel exports
    Foreign(Box<str>, Box<str>),
    /// a namespace re-export: the target module's key segments
    /// (`export * as x from "./y"` binds `x` → the module `y`)
    Namespace(Vec<Box<str>>),
}

/// The module tree one compilation resolves against — a FROZEN value:
/// the package's rows. Construction and mutation live on
/// [`ModuleTreeBuilder`]; this type only reads. It holds no byte
/// geometry: which file a declaration belongs to is the package's
/// module-file map's question (`PkgFiles::key` over the row's
/// `ModuleId` — row `i` IS row `i`), and the tree is laid ONCE when a
/// package is loaded (`Pkg::load`). The package's scope reads it for
/// every namespace-aware lookup.
#[derive(Clone, Debug)]
pub struct ModuleTree {
    /// rows[0] is the root
    nodes: Vec<Node>,
    /// key → row — the key walk's index (a key names at most one row;
    /// first row wins)
    by_key: BTreeMap<Box<str>, ModuleId>,
}

/// Where a re-export walk landed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ReexportEdge {
    /// the name is a declaration of this module — no further edge
    Declaring(ModuleId),
    /// the path leaves the package at this head (a dependency's name):
    /// nothing follows a path across a package boundary
    Foreign(String),
    /// the walk revisited a `(module, name)` — the module chain it
    /// walked, start through the revisited module
    Cycle(Vec<ModuleId>),
}

/// The ONLY constructor of [`ModuleTree`]: assembly, first-wins rows,
/// and freeze. The state is the tree under construction; the row map
/// lives in the builder alone and is dropped by `build()`.
pub struct ModuleTreeBuilder {
    tree: ModuleTree,
}

impl ModuleTreeBuilder {
    /// An empty builder — the root alone: a flat tree (one row, one
    /// file). Every namespace-aware lookup answers the root module.
    #[allow(clippy::new_without_default)] // the builder is the one constructor; a Default would be a second door
    pub fn new() -> ModuleTreeBuilder {
        let root = Node {
            key: "".into(),
            record: "index.rut".into(),
            reexports: BTreeMap::new(),
        };
        let mut by_key = BTreeMap::new();
        by_key.insert("".into(), ModuleId::ROOT);
        ModuleTreeBuilder {
            tree: ModuleTree {
                nodes: vec![root],
                by_key,
            },
        }
    }

    /// THE row door: lay one module row for the file `file` — its key
    /// is [`crate::mods::ModuleEdges::key_of`] of the record, its
    /// record the file's own. The root record (`index.rut`) IS row 0; a key already laid
    /// answers its row unchanged (first row wins).
    pub fn add_row(&mut self, file: &str) -> ModuleId {
        let key = crate::mods::ModuleEdges::key_of(file);
        if key.is_empty() {
            self.tree.nodes[0].record = file.into();
            return ModuleId::ROOT;
        }
        if let Some(&id) = self.tree.by_key.get(key.as_str()) {
            return id;
        }
        let id = ModuleId(self.tree.nodes.len() as u32);
        let key: Box<str> = key.into();
        self.tree.nodes.push(Node {
            key: key.clone(),
            record: file.into(),
            reexports: BTreeMap::new(),
        });
        self.tree.by_key.insert(key, id);
        id
    }

    /// Replace all of `of`'s re-export rows: `(the name the row binds,
    /// the edge's vis, what the edge names)`; an empty iterator clears
    /// them.
    pub fn set_reexports<'a>(
        &mut self,
        of: ModuleId,
        rows: impl Iterator<Item = (&'a str, Vis, ReexportTarget)>,
    ) {
        let map = rows
            .map(|(name, vis, target)| (Box::from(name), (vis, target)))
            .collect();
        self.tree.nodes[of.0 as usize].reexports = map;
    }

    /// Freeze — move the laid tree out; the builder is consumed.
    pub fn build(self) -> ModuleTree {
        self.tree
    }
}

impl ModuleTree {
    /// The package root row.
    pub fn root(&self) -> ModuleId {
        ModuleId::ROOT
    }

    fn node(&self, id: ModuleId) -> &Node {
        &self.nodes[id.0 as usize]
    }

    /// The module's key — its record's stem (`""` on the root).
    pub fn key(&self, id: ModuleId) -> String {
        self.node(id).key.to_string()
    }

    /// The module's key, split — the export rows' and host rows'
    /// module path (the root contributes nothing).
    pub fn segments(&self, id: ModuleId) -> Vec<&str> {
        let key = &self.node(id).key;
        if key.is_empty() {
            Vec::new()
        } else {
            key.split('/').collect()
        }
    }

    /// The record the row was laid from — the file name a diagnostic
    /// prints.
    pub fn record(&self, id: ModuleId) -> &str {
        &self.node(id).record
    }

    /// The row a key names — the namespace walk's answer.
    pub fn row_of_key(&self, key: &str) -> Option<ModuleId> {
        self.by_key.get(key).copied()
    }

    /// The re-export rows of `of` — `(the name the row binds, the
    /// edge's vis, what the edge names)`, name order. The collector's
    /// Foreign-row lane reads them (a re-export row that leaves the
    /// package names the dep it pulls in).
    pub fn reexports(&self, of: ModuleId) -> impl Iterator<Item = (&str, Vis, &ReexportTarget)> {
        self.node(of)
            .reexports
            .iter()
            .map(|(name, (vis, target))| (name.as_ref(), *vis, target))
    }

    /// The visibility predicate: may `from` see a decl declared in
    /// `def_mod` with visibility `vis`? `Pub` and `Pkg` pass within
    /// the package by construction; `Self_` is the declaring FILE
    /// only — there are no ancestors (the three-tier law).
    pub fn vis_crosses(&self, from: ModuleId, def: ModuleId, vis: Vis) -> bool {
        match vis {
            Vis::Pub | Vis::Pkg => true,
            Vis::Self_ => from == def,
        }
    }

    /// Follow `name`'s re-export rows from `from` to the DECLARING
    /// module — the rows are the nodes' own; no caller data rides in.
    /// An `Own` edge walks to the target row and follows ITS row for
    /// the leaf (a chain of re-exports collapses); a `Foreign` edge
    /// names the dependency it leaves by; a `Namespace` edge lands on
    /// the namespace's module (its surface owns the name — the leaf
    /// inside is `namespace_child`'s question).
    pub fn reexport_edge(&self, from: ModuleId, name: &str) -> ReexportEdge {
        let (mut cur, mut name) = (from, name);
        let mut seen: Vec<(ModuleId, String)> = Vec::new();
        let mut chain: Vec<ModuleId> = Vec::new();
        loop {
            if seen.iter().any(|(m, n)| *m == cur && n == name) {
                chain.push(cur);
                return ReexportEdge::Cycle(chain);
            }
            seen.push((cur, name.to_string()));
            let Some((_, target)) = self.node(cur).reexports.get(name) else {
                return ReexportEdge::Declaring(cur);
            };
            match target {
                ReexportTarget::Own(path, leaf) => {
                    let key = path.join("/");
                    let Some(&at) = self.by_key.get(key.as_str()) else {
                        // a path that names no row: the declaring row stands
                        return ReexportEdge::Declaring(cur);
                    };
                    chain.push(cur);
                    cur = at;
                    name = leaf;
                }
                ReexportTarget::Foreign(dep, _) => {
                    let _ = dep;
                    return ReexportEdge::Foreign(dep.to_string());
                }
                ReexportTarget::Namespace(path) => {
                    let key = path.join("/");
                    let Some(&at) = self.by_key.get(key.as_str()) else {
                        return ReexportEdge::Declaring(cur);
                    };
                    chain.push(cur);
                    return ReexportEdge::Declaring(at);
                }
            }
        }
    }

    /// The namespace child: `of`'s row `name` when it re-exports a
    /// NAMESPACE — the target module, beside the edge's vis (the
    /// interior walk's crossing predicate reads it).
    pub fn namespace_child(&self, of: ModuleId, name: &str) -> Option<(ModuleId, Vis)> {
        let (vis, target) = self.node(of).reexports.get(name)?;
        let ReexportTarget::Namespace(path) = target else {
            return None;
        };
        let key = path.join("/");
        let at = self.by_key.get(key.as_str()).copied()?;
        Some((at, *vis))
    }
}
