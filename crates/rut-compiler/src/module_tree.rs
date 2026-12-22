//! The module-tree law: one package's module nodes, their pointer links,
//! and the visibility and re-export walks over them. One home for every
//! lane that asks "what module does this position name, and may this file
//! see that declaration?" — the compiler, the driver, and the editor
//! carry their trees into the same methods.
//!
//! THE NODE LAW: inside the resolver a module is a [`ModuleId`] — a node of
//! its package's [`ModuleTree`]. A module's path text lives in its node
//! names alone and renders through [`ModuleTree::key`]; slash-joined
//! paths exist only at the named boundaries (the loader's rows parsed by
//! [`ModuleTreeBuilder::mount_row`], the host ABI and the LSP stamp
//! parsed by [`ModuleTree::key`]'s reader lanes, and the display record
//! rendered by [`ModuleTree::display_path`]). Ancestry is
//! pointer-following, never string arithmetic.

use std::collections::BTreeMap;

use crate::ModuleFileId;
use rut_ast::Vis;

/// A module of one package — a node of its [`ModuleTree`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ModuleId(u32);

impl ModuleId {
    /// the package root — node 0, present whether the package is flat or not
    pub const ROOT: ModuleId = ModuleId(0);
    /// internal placeholder for an unbound module-file row
    const UNBOUND: ModuleId = ModuleId(u32::MAX);
}

/// One module node: its parent link, its own `mod NAME;` segment, the
/// edge it was declared with, its child edges, its file's non-private
/// `use` rows, and its display record. The root's `name` is `""` and its
/// edge is `Vis::Self_`.
#[derive(Clone, Debug)]
struct Node {
    /// the parent node; `None` on the root only
    parent: Option<ModuleId>,
    /// the `mod NAME;` segment; `""` on the root
    name: Box<str>,
    /// how this module was declared; `Vis::Self_` on the root
    edge: Vis,
    /// `mod NAME;` child edges
    children: BTreeMap<Box<str>, ModuleId>,
    /// this file's non-private `use` rows (`pub use imp::{ G };` → `G` →
    /// `[imp, G]`): the name the module re-exports → the path the row
    /// spells. A private `use` imports only and has no row. rut has no
    /// alias form (`UseNode { path, names }`), so the key is the row's
    /// spelled leaf.
    reexports: BTreeMap<Box<str>, Vec<Box<str>>>,
    /// the display record; `None` = no record (the bare display law)
    file: Option<Box<str>>,
}

/// The module tree one compilation resolves against — a FROZEN value:
/// the package's nodes, the doc bridge (its module-file rows → nodes),
/// and the package's bare name. Construction and mutation live on
/// [`ModuleTreeBuilder`]; this type only reads. It holds no byte
/// geometry: which file a declaration belongs to is the package's
/// module-file map's question (`ModuleFiles::key` over the position's
/// `ModuleFileId`), and the tree is laid ONCE at a package's mount
/// (`Pkg::mount`). The Ctx reads it for every mod-aware lookup.
#[derive(Clone, Debug)]
pub struct ModuleTree {
    /// nodes[0] is the root
    nodes: Vec<Node>,
    /// the doc bridge: the doc's module-file row → its node. Indexed by
    /// `ModuleFileId`; the keys are opaque ordinals, never module paths.
    files: Vec<ModuleId>,
    /// the package's BARE name — the spelling a `use` head can write,
    /// laid once where the tree is built (the own-package arm of
    /// [`ModuleTree::head`]).
    own_name: Box<str>,
}

/// Why a cross-package walk refused an edge — the diagnostic's fork.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PubMiss {
    /// the walked module has no such child
    NotModule,
    /// the child is there but not `pub`
    NotPub,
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
/// overwrites, and freeze. The state is the tree under construction; the
/// row map lives in the builder alone and is dropped by `build()`.
pub struct ModuleTreeBuilder {
    tree: ModuleTree,
    /// row path → node, CONSTRUCTION ONLY — dropped by `build()`
    rows: BTreeMap<Box<str>, ModuleId>,
}

impl ModuleTreeBuilder {
    /// An empty builder — the root alone: a flat tree (no children, no
    /// files). Every module-aware lookup answers the root module.
    #[allow(clippy::new_without_default)] // the builder is the one constructor; a Default would be a second door
    pub fn new() -> ModuleTreeBuilder {
        let root = Node {
            parent: None,
            name: "".into(),
            edge: Vis::Self_,
            children: BTreeMap::new(),
            reexports: BTreeMap::new(),
            file: None,
        };
        ModuleTreeBuilder {
            tree: ModuleTree {
                nodes: vec![root],
                files: Vec::new(),
                own_name: "".into(),
            },
            rows: BTreeMap::new(),
        }
    }

    /// The package's BARE name — the spelling a `use` head can write.
    /// Laid once, where the tree is built.
    pub fn own_name(mut self, name: &str) -> ModuleTreeBuilder {
        self.tree.own_name = name.into();
        self
    }

    /// THE row-path parser — the only code that splits a slash path.
    /// Walks/creates the node chain `a/b/c` (a missing ancestor becomes a
    /// fileless node) and answers the chain's end. A path not mounted
    /// before takes `edge` and `file` — a fileless placeholder created
    /// earlier as an ancestor or a declared child is completed in place;
    /// a path mounted before answers its node unchanged (first mount
    /// wins). `""` is the root.
    pub fn mount_row(&mut self, path: &str, edge: Vis, file: Option<&str>) -> ModuleId {
        if path.is_empty() {
            return ModuleId::ROOT;
        }
        if let Some(&id) = self.rows.get(path) {
            return id;
        }
        let mut cur = ModuleId::ROOT;
        for seg in path.split(['/']) {
            let next = match self.tree.nodes[cur.0 as usize].children.get(seg).copied() {
                Some(id) => id,
                None => self.new_child(cur, seg, Vis::Self_, None),
            };
            cur = next;
        }
        let node = &mut self.tree.nodes[cur.0 as usize];
        node.edge = edge;
        node.file = file.map(Box::from);
        self.rows.insert(path.into(), cur);
        cur
    }

    /// THE doc bridge's write: bind the doc's module-file row to its node.
    pub fn bind_file(&mut self, file: ModuleFileId, id: ModuleId) {
        let i = file.0 as usize;
        if self.tree.files.len() <= i {
            self.tree.files.resize(i + 1, ModuleId::UNBOUND);
        }
        self.tree.files[i] = id;
    }

    /// declare (or re-declare) one `mod NAME;` edge of the file `of`; the
    /// child node is created fileless when missing; its `edge` is
    /// overwritten.
    pub fn add_child(&mut self, of: ModuleId, name: &str, edge: Vis) {
        if let Some(&child) = self.tree.nodes[of.0 as usize].children.get(name) {
            self.tree.nodes[child.0 as usize].edge = edge;
            return;
        }
        self.new_child(of, name, edge, None);
    }

    /// replace all of `of`'s edges — the open buffer is the truth.
    pub fn set_children<'a>(&mut self, of: ModuleId, edges: impl Iterator<Item = (&'a str, Vis)>) {
        let edges: Vec<(Box<str>, Vis)> = edges.map(|(n, v)| (n.into(), v)).collect();
        let old: Vec<(Box<str>, ModuleId)> =
            std::mem::take(&mut self.tree.nodes[of.0 as usize].children)
                .into_iter()
                .collect();
        let mut new = BTreeMap::new();
        for (name, edge) in edges {
            let id = match old.iter().find(|(n, _)| *n == name).map(|(_, id)| *id) {
                Some(id) => {
                    self.tree.nodes[id.0 as usize].edge = edge;
                    id
                }
                None => self.new_child(of, &name, edge, None),
            };
            new.insert(name, id);
        }
        self.tree.nodes[of.0 as usize].children = new;
    }

    /// replace all of `of`'s re-export rows: `(the name the row binds, the
    /// path it spells)`; an empty iterator clears them.
    pub fn set_reexports<'a>(
        &mut self,
        of: ModuleId,
        rows: impl Iterator<Item = (&'a str, Vec<&'a str>)>,
    ) {
        let map = rows
            .map(|(name, path)| {
                (
                    Box::from(name),
                    path.into_iter().map(Box::from).collect::<Vec<_>>(),
                )
            })
            .collect();
        self.tree.nodes[of.0 as usize].reexports = map;
    }

    pub fn set_file(&mut self, id: ModuleId, file: Option<&str>) {
        self.tree.nodes[id.0 as usize].file = file.map(Box::from);
    }

    /// Freeze — move the laid tree out; the builder is consumed and its
    /// row map dropped.
    pub fn build(self) -> ModuleTree {
        self.tree
    }

    /// Create a child node under `parent`, link it, and answer its id.
    fn new_child(
        &mut self,
        parent: ModuleId,
        name: &str,
        edge: Vis,
        file: Option<&str>,
    ) -> ModuleId {
        let id = ModuleId(self.tree.nodes.len() as u32);
        self.tree.nodes.push(Node {
            parent: Some(parent),
            name: name.into(),
            edge,
            children: BTreeMap::new(),
            reexports: BTreeMap::new(),
            file: file.map(Box::from),
        });
        self.tree.nodes[parent.0 as usize]
            .children
            .insert(name.into(), id);
        id
    }
}

impl ModuleTree {
    /// The package root node.
    pub fn root(&self) -> ModuleId {
        ModuleId::ROOT
    }

    /// The doc bridge's read: the doc's module-file row → its node.
    pub fn at_file(&self, file: ModuleFileId) -> Option<ModuleId> {
        self.files
            .get(file.0 as usize)
            .copied()
            .filter(|id| *id != ModuleId::UNBOUND)
    }

    /// The doc bridge's inverse: the module node → its module-file row.
    /// A scan over as many entries as the package has files (the bridge
    /// is a Vec, never a second table) — called once per `Ctx::ast()`,
    /// never per node. `None` for a module no file is bound to (a
    /// fileless ancestor, or a tree built with no files).
    pub(crate) fn file_of(&self, id: ModuleId) -> Option<ModuleFileId> {
        self.files
            .iter()
            .position(|&bound| bound == id)
            .map(|i| ModuleFileId(i as u32))
    }

    /// The unit-boundary render door: the module's segments, root first;
    /// the root itself contributes nothing.
    pub fn segments(&self, id: ModuleId) -> Vec<&str> {
        let mut segs: Vec<&str> = Vec::new();
        let mut cur = Some(id);
        while let Some(node_id) = cur {
            let node = &self.nodes[node_id.0 as usize];
            if !node.name.is_empty() {
                segs.push(&node.name);
            }
            cur = node.parent;
        }
        segs.reverse();
        segs
    }

    /// THE render door: the segments joined with `/` (`""` on the root).
    pub fn key(&self, id: ModuleId) -> String {
        self.segments(id).join("/")
    }

    fn node(&self, id: ModuleId) -> &Node {
        &self.nodes[id.0 as usize]
    }

    pub fn parent(&self, id: ModuleId) -> Option<ModuleId> {
        self.node(id).parent
    }

    pub fn name(&self, id: ModuleId) -> &str {
        &self.node(id).name
    }

    pub fn edge(&self, id: ModuleId) -> Vis {
        self.node(id).edge
    }

    /// The declared child node for `name` in module `of`, with its edge
    /// visibility.
    pub fn child(&self, of: ModuleId, name: &str) -> Option<(ModuleId, Vis)> {
        self.node(of).children.get(name).map(|&id| {
            let edge = self.node(id).edge;
            (id, edge)
        })
    }

    /// This file's `mod NAME;` edges, ascending by name.
    pub fn children(&self, of: ModuleId) -> impl Iterator<Item = (&str, ModuleId, Vis)> + '_ {
        self.node(of).children.iter().map(move |(name, &id)| {
            let edge = self.nodes[id.0 as usize].edge;
            (name.as_ref(), id, edge)
        })
    }

    /// The files of the doc (module-file rows bound to a node), in row
    /// order; the root excluded.
    pub fn mounted(&self) -> impl Iterator<Item = ModuleId> + '_ {
        self.files
            .iter()
            .copied()
            .filter(|id| *id != ModuleId::ROOT && *id != ModuleId::UNBOUND)
    }

    /// True when the compilation has no module structure — the root has
    /// no children and every decl lives in the root module.
    pub(crate) fn is_flat(&self) -> bool {
        self.nodes[0].children.is_empty()
    }

    /// `name` must be a `mod` child of the module `from` or of one of its
    /// ancestors, nearest scope first; else the package's own name names
    /// the root — never in a flat tree, never for an empty own name.
    pub fn head(&self, from: ModuleId, name: &str) -> Option<ModuleId> {
        let mut cur = Some(from);
        while let Some(id) = cur {
            if let Some((child, _)) = self.child(id, name) {
                return Some(child);
            }
            cur = self.parent(id);
        }
        (!self.is_flat() && !self.own_name.is_empty() && name == &*self.own_name)
            .then_some(ModuleId::ROOT)
    }

    /// Each of `segs` must be a declared `mod` child of the module the
    /// previous segment resolved to. `Err` carries the first failing
    /// index and the node walked.
    pub fn walk(&self, start: ModuleId, segs: &[&str]) -> Result<ModuleId, (usize, ModuleId)> {
        let mut cur = start;
        for (i, seg) in segs.iter().enumerate() {
            match self.child(cur, seg) {
                Some((child, _)) => cur = child,
                None => return Err((i, cur)),
            }
        }
        Ok(cur)
    }

    /// The cross-package walk: as [`ModuleTree::walk`], and every edge
    /// must be `pub`. `Err` carries the first failing index and why.
    pub fn walk_pub(&self, start: ModuleId, segs: &[&str]) -> Result<ModuleId, (usize, PubMiss)> {
        let mut cur = start;
        for (i, seg) in segs.iter().enumerate() {
            match self.child(cur, seg) {
                Some((child, Vis::Pub)) => cur = child,
                Some(_) => return Err((i, PubMiss::NotPub)),
                None => return Err((i, PubMiss::NotModule)),
            }
        }
        Ok(cur)
    }

    /// is `from` `of` itself or one of its descendants?
    pub fn within(&self, from: ModuleId, of: ModuleId) -> bool {
        let mut cur = Some(from);
        while let Some(id) = cur {
            if id == of {
                return true;
            }
            cur = self.parent(id);
        }
        false
    }

    /// The visibility predicate: may `from` see a decl declared in
    /// `def_mod` with visibility `vis`? `Pub` and `Pkg` pass within the
    /// package by construction; `Super` reaches the parent module's
    /// subtree; `Self_` reaches the declaring module and its descendants.
    pub fn vis_crosses(&self, from: ModuleId, def: ModuleId, vis: Vis) -> bool {
        match vis {
            Vis::Pub | Vis::Pkg => true,
            Vis::Super => self.parent(def).is_none_or(|p| self.within(from, p)),
            Vis::Self_ => self.within(from, def),
        }
    }

    /// follow `name`'s re-export rows to the DECLARING module — the rows
    /// are the nodes' own; no caller data rides in.
    pub fn reexport_edge(&self, from: ModuleId, name: &str) -> ReexportEdge {
        let (mut cur, mut name) = (from, name);
        let mut seen: Vec<(ModuleId, &str)> = Vec::new();
        let mut chain: Vec<ModuleId> = Vec::new();
        loop {
            if seen.contains(&(cur, name)) {
                chain.push(cur);
                return ReexportEdge::Cycle(chain);
            }
            seen.push((cur, name));
            let Some(path) = self.node(cur).reexports.get(name) else {
                return ReexportEdge::Declaring(cur);
            };
            let Some((head, rest)) = path.split_first() else {
                return ReexportEdge::Declaring(cur);
            };
            let Some(mut at) = self.head(cur, head) else {
                return ReexportEdge::Foreign(head.to_string());
            };
            let Some((leaf, interior)) = rest.split_last() else {
                return ReexportEdge::Declaring(at);
            };
            let segs: Vec<&str> = interior.iter().map(|s| s.as_ref()).collect();
            let Ok(target) = self.walk(at, &segs) else {
                return ReexportEdge::Declaring(cur);
            };
            at = target;
            chain.push(cur);
            cur = at;
            name = leaf;
        }
    }

    /// the file name a diagnostic prints: the node's record, else the
    /// bare law.
    pub fn display(&self, id: ModuleId) -> String {
        match &self.node(id).file {
            Some(f) => f.to_string(),
            None => Self::display_path(&self.key(id), None),
        }
    }

    /// THE DISPLAY-PATH LAW — one home for every diagnostic that names a
    /// module's file: the path RELATIVE TO THE PACKAGE'S ROOT-FILE
    /// DIRECTORY (`imp.rut`, `m/a/b.rut`, `imp/mod.rut`). A lane that
    /// mounted the file hands its record in (`file`); the bare law is the
    /// directory-form guess (`""` → `mod.rut`, `p` → `p/mod.rut`) for the
    /// lanes that keep none.
    pub fn display_path(path: &str, file: Option<&str>) -> String {
        match file {
            Some(f) => f.to_string(),
            None if path.is_empty() => "mod.rut".to_string(),
            None => format!("{path}/mod.rut"),
        }
    }
}
