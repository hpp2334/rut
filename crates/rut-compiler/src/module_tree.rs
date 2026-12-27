//! The module-tree law: one package's module rows, and the visibility
//! and re-export walks over them. One home for every lane that asks
//! "which file is this module, and may this file see that
//! declaration?" — the compiler, the driver, and the editor carry
//! their trees into the same methods.
//!
//! THE ROW LAW: inside the resolver a module is a [`ModuleId`] — a row
//! of its package's [`ModuleTree`]. ONE number: row `i` of the tree is
//! row `i` of the package's `PkgFiles` map (the one-module law), so
//! `ModuleId(i)` addresses both. A module's identity is its module path
//! — the file's path under `src/` (`index.rut`, `a/b.rut`,
//! `a/b/index.rut`) — and its name is the stem of that path
//! ([`crate::mods::ModuleEdges::name_of`], derived, never a row's identity): no
//! parent links, no name segments, no edges (a module is a file;
//! nothing declares one — the tree-is-a-set law). The rows carry the
//! file's re-export rows: the `export … from` edges its imports
//! re-spell, and the namespace re-exports.

use std::collections::BTreeMap;

use rut_ast::Vis;

/// A module of one package — a row of its [`ModuleTree`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ModuleId(pub(crate) u32);

impl ModuleId {
    /// the package root — row 0, present whether the package is flat or not
    pub const ROOT: ModuleId = ModuleId(0);
}

/// One module row: the module's module path (its file's path under
/// `src/`), and the re-export rows its file's `export … from` edges
/// spell.
#[derive(Clone, Debug)]
struct Node {
    /// the module path — `index.rut` on the root
    module_path: Box<str>,
    /// this file's re-export rows: the name the module re-exports →
    /// the edge's vis and the target. A `public(pkg)` re-export
    /// crosses inside the package only.
    reexports: BTreeMap<Box<str>, (Vis, ReexportTarget)>,
}

/// One doubled module spelling: two module paths (`x.rut` beside
/// `x/index.rut`) that derive the same module NAME. The tree records
/// it as it lays; the compiler's graph gate reports it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DoubledSpelling {
    /// the shared module name (`x`)
    pub name: Box<str>,
    /// the first row laid under the name
    pub first: ModuleId,
    /// the later row laid under the name
    pub second: ModuleId,
}

/// What one re-export row's edge names — the loader spells it off the
/// importing file's `export … from` edge.
#[derive(Clone, Debug)]
pub enum ReexportTarget {
    /// an own-package edge: the target module's name segments, then the
    /// leaf name as the target spells it (`export { a as b } from
    /// "./imp"` binds `b` → the module `imp`, leaf `a`)
    Own(Vec<Box<str>>, Box<str>),
    /// a dependency's name crossing this file's surface
    /// (`export { panic } from "builtin"`): the dep's name, then the
    /// leaf name the dep's barrel exports
    Foreign(Box<str>, Box<str>),
    /// a namespace re-export: the target module's name segments
    /// (`export * as x from "./y"` binds `x` → the module `y`)
    Namespace(Vec<Box<str>>),
}

/// The module tree one compilation resolves against — a FROZEN value:
/// the package's rows. Construction and mutation live on
/// [`ModuleTreeBuilder`]; this type only reads. It holds no byte
/// geometry: which file a declaration belongs to is the package's
/// module-file map's question (`PkgFiles::name` over the row's
/// `ModuleId` — row `i` IS row `i`), and the tree is laid ONCE when a
/// package is loaded (`Pkg::load`). The package's scope reads it for
/// every namespace-aware lookup.
#[derive(Clone, Debug)]
pub struct ModuleTree {
    /// rows[0] is the root
    nodes: Vec<Node>,
    /// module path → row — the row index (a module path names at most
    /// one row)
    by_module_path: BTreeMap<Box<str>, ModuleId>,
    /// the doubled module spellings recorded as the rows were laid
    doubled: Vec<DoubledSpelling>,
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
            module_path: "index.rut".into(),
            reexports: BTreeMap::new(),
        };
        let mut by_module_path = BTreeMap::new();
        by_module_path.insert("index.rut".into(), ModuleId::ROOT);
        ModuleTreeBuilder {
            tree: ModuleTree {
                nodes: vec![root],
                by_module_path,
                doubled: Vec::new(),
            },
        }
    }

    /// THE row door: lay `module_path`'s row, keyed by its module path; a
    /// file already laid answers its row. A module path that derives an
    /// already-laid name records the doubled spelling (first row wins).
    pub fn add_row(&mut self, module_path: &str) -> ModuleId {
        if let Some(&id) = self.tree.by_module_path.get(module_path) {
            return id;
        }
        let name = crate::mods::ModuleEdges::name_of(module_path);
        if name.is_empty() {
            self.tree.nodes[0].module_path = module_path.into();
            self.tree
                .by_module_path
                .insert(module_path.into(), ModuleId::ROOT);
            return ModuleId::ROOT;
        }
        let first = self
            .tree
            .nodes
            .iter()
            .enumerate()
            .find(|(_, node)| crate::mods::ModuleEdges::name_of(&node.module_path) == name)
            .map(|(i, _)| ModuleId(i as u32));
        let id = ModuleId(self.tree.nodes.len() as u32);
        self.tree.nodes.push(Node {
            module_path: module_path.into(),
            reexports: BTreeMap::new(),
        });
        self.tree.by_module_path.insert(module_path.into(), id);
        if let Some(first) = first {
            self.tree.doubled.push(DoubledSpelling {
                name: name.into(),
                first,
                second: id,
            });
        }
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

    /// The module's module path — the file's path under `src/`
    /// (`index.rut`, `a/b.rut`, `a/b/index.rut`).
    pub fn module_path(&self, id: ModuleId) -> &str {
        &self.node(id).module_path
    }

    /// The module's name — [`crate::mods::ModuleEdges::name_of`] of its module path
    /// (`""` on the root).
    pub fn name(&self, id: ModuleId) -> String {
        crate::mods::ModuleEdges::name_of(&self.node(id).module_path)
    }

    /// The module's name, split into segments — the export rows' and
    /// host rows' module segments (the root contributes nothing).
    pub fn name_segments(&self, id: ModuleId) -> Vec<String> {
        crate::mods::ModuleEdges::name_segments(&self.node(id).module_path)
            .into_iter()
            .map(str::to_string)
            .collect()
    }

    /// The row a module path names — the direct file-row lookup.
    pub fn row_of_module_path(&self, module_path: &str) -> Option<ModuleId> {
        self.by_module_path.get(module_path).copied()
    }

    /// The row a module NAME (stem) names: the one stem door, probing
    /// the two spellings through [`crate::mods::ModuleEdges::probes`]; `""` is the
    /// root row.
    pub fn row_of_stem(&self, stem: &str) -> Option<ModuleId> {
        if stem.is_empty() {
            return Some(ModuleId::ROOT);
        }
        let (file, barrel) = crate::mods::ModuleEdges::probes(stem);
        self.by_module_path
            .get(file.as_str())
            .or_else(|| self.by_module_path.get(barrel.as_str()))
            .copied()
    }

    /// The doubled module spellings the builder recorded, in lay order.
    pub fn doubled(&self) -> &[DoubledSpelling] {
        &self.doubled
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
                    let stem = path.join("/");
                    let Some(at) = self.row_of_stem(&stem) else {
                        // a name that names no row: the declaring row stands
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
                    let stem = path.join("/");
                    let Some(at) = self.row_of_stem(&stem) else {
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
        let stem = path.join("/");
        let at = self.row_of_stem(&stem)?;
        Some((at, *vis))
    }
}
