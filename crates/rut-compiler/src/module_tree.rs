//! The module-tree law: the pure module-path and visibility laws plus
//! the tree builder and the cross-package use walks. One home for
//! every lane that asks "what module does this path name, and may this
//! file see that declaration?" — the compiler, the driver, and the
//! editor carry their trees into the same methods.

use std::collections::BTreeMap;

use rut_ast::Vis;

/// One file module's scope in the package's module tree. `""` is the
/// pkg root (its `mod.rut`); every mounted child carries the parent
/// path it nests under and the `mod NAME;` edges it declares. A flat
/// package carries no scopes at all — every lookup degrades to the
/// flat behavior (the fast path stays flat).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct Scope {
    /// the parent mod path (`""` for the root itself)
    parent: String,
    /// `mod NAME;` edges declared by this file: the child's name →
    /// (its mod path, the edge's visibility)
    children: BTreeMap<String, (String, Vis)>,
}

/// The module tree one compilation resolves against — a FROZEN value:
/// the scope tree the loader mounted and each mounted file's recorded
/// root-relative path, answering the pure mod-path, display, and
/// visibility laws. Construction and mutation live on
/// [`ModuleTreeBuilder`]; this type only reads. It holds no byte
/// geometry: which file a declaration belongs to is the package's
/// module-file map's question (`ModuleFiles::key` over the position's
/// `ModuleFileId`), and the tree is laid ONCE at a package's mount
/// (`Pkg::mount`). The Ctx reads it for every mod-aware lookup.
#[derive(Clone, Debug)]
pub struct ModuleTree {
    /// one scope per mounted file, keyed by mod path (the root's `""`
    /// row is present only when children exist)
    scopes: BTreeMap<String, Scope>,
    /// the mounted file's ROOT-RELATIVE path per mod path — the record
    /// the loader lane laid down where it mounted the file (`imp.rut`,
    /// `m/a/b.rut`, `imp/mod.rut`). `None`/absent = the lane kept no
    /// record, so [`ModuleTree::display`] answers the bare law.
    mod_files: BTreeMap<String, Option<String>>,
    /// the package's BARE name — the spelling a `use` head can write,
    /// laid once where the tree is built (the own-package arm of
    /// [`ModuleTree::head`]).
    own_name: Box<str>,
}

/// Why a cross-package walk refused an edge — the diagnostic's fork.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PubMiss {
    /// the walked module has no such child
    NotModule,
    /// the child is there but not `pub`
    NotPub,
}

/// Where a re-export walk landed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ReexportEdge {
    /// the name is a declaration of this module — no further edge
    Declaring(String),
    /// the path leaves the package at this head (a dependency's name):
    /// nothing follows a path across a package boundary
    Foreign(String),
    /// the walk revisited a `(module, name)` — the module chain it
    /// walked, start through the revisited module
    Cycle(Vec<String>),
}

/// The ONLY constructor of [`ModuleTree`]: assembly, first-wins rows,
/// overwrites, and freeze. The state is the tree under construction; the
/// two maps live in `ModuleTree` once.
pub struct ModuleTreeBuilder {
    tree: ModuleTree,
}

impl ModuleTreeBuilder {
    /// An empty builder — finishes as a flat tree: no files, no scopes,
    /// every module-aware lookup answers the root module `""`.
    #[allow(clippy::new_without_default)] // the builder is the one constructor; a Default would be a second door
    pub fn new() -> ModuleTreeBuilder {
        ModuleTreeBuilder {
            tree: ModuleTree {
                scopes: BTreeMap::new(),
                mod_files: BTreeMap::new(),
                own_name: "".into(),
            },
        }
    }

    /// The package's BARE name — the spelling a `use` head can write.
    /// Laid once, where the tree is built.
    pub fn own_name(mut self, name: &str) -> ModuleTreeBuilder {
        self.tree.own_name = name.into();
        self
    }

    /// One scope row per mounted child path, each edge implied by its
    /// path — the tree a mounted package or a mod-path-keyed file table
    /// spells. The root path `""` contributes no edge (a root has no
    /// parent segment to hang one on); an empty iterator is the flat
    /// tree, where every module-aware lookup answers the root module.
    pub fn from_children<'a>(children: impl Iterator<Item = (&'a str, Vis)>) -> ModuleTreeBuilder {
        let mut builder = ModuleTreeBuilder::new();
        for (path, vis) in children {
            if path.is_empty() {
                continue; // the root's own row — no edge implies it
            }
            let (parent, name) = match path.rsplit_once('/') {
                Some((p, n)) => (p.to_string(), n.to_string()),
                None => (String::new(), path.to_string()),
            };
            builder
                .tree
                .scopes
                .entry(parent.clone())
                .or_default()
                .children
                .insert(name, (path.to_string(), vis));
            builder
                .tree
                .scopes
                .entry(path.to_string())
                .or_default()
                .parent = parent;
        }
        builder
    }

    /// Insert a scope row only when the path has none yet (the editor's
    /// first-mount-wins builder door).
    pub fn ensure_scope(
        &mut self,
        path: &str,
        parent: &str,
        children: BTreeMap<String, (String, Vis)>,
    ) {
        self.tree
            .scopes
            .entry(path.to_string())
            .or_insert_with(|| Scope {
                parent: parent.to_string(),
                children,
            });
    }

    /// Insert or overwrite a scope row.
    pub fn set_scope(
        &mut self,
        path: &str,
        parent: &str,
        children: BTreeMap<String, (String, Vis)>,
    ) {
        self.tree.scopes.insert(
            path.to_string(),
            Scope {
                parent: parent.to_string(),
                children,
            },
        );
    }

    /// Whether a scope row exists for `path` — delegates to
    /// [`ModuleTree::has_scope`] (one law home).
    pub fn has_scope(&self, path: &str) -> bool {
        self.tree.has_scope(path)
    }

    /// Record a mounted file's root-relative path only when the path has
    /// no record yet.
    pub fn ensure_mod_file(&mut self, path: &str, file: Option<String>) {
        self.tree.mod_files.entry(path.to_string()).or_insert(file);
    }

    /// Insert or overwrite a mounted file's root-relative path record.
    pub fn set_mod_file(&mut self, path: &str, file: Option<String>) {
        self.tree.mod_files.insert(path.to_string(), file);
    }

    /// Freeze — move the laid tree out; the builder is consumed.
    pub fn build(self) -> ModuleTree {
        self.tree
    }
}

impl ModuleTree {
    /// Whether a scope row exists for `path`.
    pub fn has_scope(&self, path: &str) -> bool {
        self.scopes.contains_key(path)
    }

    /// True when the compilation has no module structure — every decl
    /// lives in the root module and resolution takes today's flat path.
    pub(crate) fn is_flat(&self) -> bool {
        self.scopes.is_empty()
    }

    /// Every mounted child's mod path, ascending — the non-empty
    /// scope keys (a flat package mounts none). "Is this child
    /// mounted" is [`ModuleTree::has_scope`].
    pub fn mounted(&self) -> impl Iterator<Item = &str> + '_ {
        self.scopes
            .range(String::new()..)
            .filter(|(path, _)| !path.is_empty())
            .map(|(path, _)| path.as_str())
    }

    /// The declared child mod path for `name` in module `path`.
    pub(crate) fn child(&self, path: &str, name: &str) -> Option<&str> {
        self.scopes
            .get(path)
            .and_then(|s| s.children.get(name))
            .map(|(p, _)| p.as_str())
    }

    /// The declaring file's display path: the record the loader laid
    /// down for this mod path when it has one, else the bare law
    /// ([`ModuleTree::display_path`]).
    pub(crate) fn display(&self, path: &str) -> String {
        Self::display_path(path, self.mod_files.get(path).and_then(Option::as_deref))
    }

    /// `head` must be a `mod` child of the module `from` or of one of its
    /// ancestors, nearest scope first; else the package's own name names
    /// the root — never in a flat tree, never for an empty own name.
    /// Answers the child's mod path.
    pub fn head(&self, from: &str, head: &str) -> Option<String> {
        let mut cur = from.to_string();
        while let Some(scope) = self.scopes.get(&cur) {
            if let Some((path, _vis)) = scope.children.get(head) {
                return Some(path.clone());
            }
            if scope.parent == cur {
                break;
            }
            cur = scope.parent.clone();
        }
        // the own-package head: the root module (a flat tree has no
        // children, so this only fires where it can mean something —
        // and never in a flat tree, where `pkg.name` was never a legal
        // spelling)
        if !self.is_flat() && !self.own_name.is_empty() && head == &*self.own_name {
            return Some(String::new());
        }
        None
    }

    /// Each of `segs` must be a declared `mod` child of the module the
    /// previous segment resolved to. `Err` carries the first failing
    /// index and the path walked.
    pub fn walk(&self, start: &str, segs: &[&str]) -> Result<String, (usize, String)> {
        let mut cur = start.to_string();
        for (i, seg) in segs.iter().enumerate() {
            let Some(scope) = self.scopes.get(&cur) else {
                return Err((i, cur));
            };
            match scope.children.get(*seg) {
                Some((path, _vis)) => cur = path.clone(),
                None => return Err((i, cur)),
            }
        }
        Ok(cur)
    }

    /// The cross-package use walk: as [`ModuleTree::walk`], and every
    /// edge must be `pub`. `Err` carries the first failing index and why.
    pub(crate) fn walk_pub_detail(
        &self,
        start: &str,
        segs: &[&str],
    ) -> Result<String, (usize, PubMiss)> {
        let mut cur = start.to_string();
        for (i, seg) in segs.iter().enumerate() {
            let Some(scope) = self.scopes.get(&cur) else {
                return Err((i, PubMiss::NotModule));
            };
            match scope.children.get(*seg) {
                Some((path, vis)) if *vis == Vis::Pub => cur = path.clone(),
                Some(_) => return Err((i, PubMiss::NotPub)),
                None => return Err((i, PubMiss::NotModule)),
            }
        }
        Ok(cur)
    }

    /// The cross-package use walk answering the walked module on success.
    pub fn walk_pub(&self, start: &str, segs: &[&str]) -> Option<String> {
        self.walk_pub_detail(start, segs).ok()
    }

    /// The edge walk (law 5): from the walked module `from`, follow
    /// `name`'s re-export rows to the DECLARING module — transitively,
    /// with a seen-set — or stop at a cycle. `row(module, name)` answers
    /// the full re-exported path a `pub use` row spells (`use a::b::{ c }`
    /// → `[a, b, c]`); `None` means the name is not a re-export of that
    /// module, so it is a declaration there. The one home: the compiler's
    /// own lane and the LSP's scope doors carry their rows into THIS walk
    /// (never a second spelling). Paths resolve through the same
    /// [`ModuleTree::head`]/[`ModuleTree::walk`] laws every qualified
    /// path reads.
    pub fn reexport_edge(
        &self,
        row: impl Fn(&str, &str) -> Option<Vec<String>>,
        from: &str,
        name: &str,
    ) -> ReexportEdge {
        let mut cur_mod = from.to_string();
        let mut cur_name = name.to_string();
        let mut seen: Vec<(String, String)> = Vec::new();
        let mut chain: Vec<String> = Vec::new();
        loop {
            if seen.iter().any(|(m, n)| *m == cur_mod && *n == cur_name) {
                chain.push(cur_mod);
                return ReexportEdge::Cycle(chain);
            }
            seen.push((cur_mod.clone(), cur_name.clone()));
            let Some(path) = row(&cur_mod, &cur_name) else {
                return ReexportEdge::Declaring(cur_mod);
            };
            let Some((head, rest)) = path.split_first() else {
                return ReexportEdge::Declaring(cur_mod);
            };
            let Some(mut at) = self.head(&cur_mod, head) else {
                return ReexportEdge::Foreign(head.clone());
            };
            let Some((leaf, interior)) = rest.split_last() else {
                // a path that names only a module: the module itself
                return ReexportEdge::Declaring(at);
            };
            let segs: Vec<&str> = interior.iter().map(String::as_str).collect();
            let Ok(target) = self.walk(&at, &segs) else {
                // the row's interior does not walk (the spelling's own use
                // line owns that refusal) — the walked module is the answer
                return ReexportEdge::Declaring(cur_mod);
            };
            at = target;
            chain.push(cur_mod);
            cur_mod = at;
            cur_name = leaf.clone();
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

    /// A mod path's parent (`"a/b"` → `"a"`, `""`/`"a"` → `""`).
    pub fn parent_of(path: &str) -> &str {
        match path.rsplit_once('/') {
            Some((p, _)) => p,
            None => "",
        }
    }

    /// A child's full mod path (`""` + `layout` → `"layout"`,
    /// `"layout"` + `grid` → `"layout/grid"`).
    pub fn child_path(parent: &str, name: &str) -> String {
        if parent.is_empty() {
            name.to_string()
        } else {
            format!("{parent}/{name}")
        }
    }

    /// The visibility predicate, free-standing (the driver's own-package
    /// use validation rides the same law the checker enforces at use
    /// sites): may `from` see a decl declared in `def_mod` with
    /// visibility `vis`? Paths are pkg-relative, `""` is the root. `Pub`
    /// and `Pkg` pass within the package by construction (`pub` alone
    /// crosses packages — the use-binding gate checks that separately);
    /// `Super` reaches the parent module's subtree; `Self_` reaches the
    /// declaring module and its descendants.
    pub fn vis_crosses(from: &str, def_mod: &str, vis: Vis) -> bool {
        match vis {
            Vis::Pub | Vis::Pkg => true,
            Vis::Super => under(from, Self::parent_of(def_mod)),
            Vis::Self_ => under(from, def_mod),
        }
    }
}

/// Segment-aware subtree test: is `from` `anc` itself or one of its
/// descendants? Plain `starts_with` would read `ab` under `a`.
fn under(from: &str, anc: &str) -> bool {
    if anc.is_empty() {
        return true;
    }
    from == anc || from.starts_with(&format!("{anc}/"))
}
