//! The collected program graph: the packages of a program in
//! topological order, from the manifests' declared rows. Every `deps`
//! row (and the root's `dev-deps`) is an edge to the package that
//! answers that name, and the prelude is every non-prelude node's
//! virtual dependency. The graph's `resolve_imports` resolves each
//! node's leaves once, after its dependencies have compiled (Law 7).

use std::collections::{HashMap, HashSet};

use rut_ast::lexer::diag::Diag;
use rut_ast::lexer::span::Span;

use crate::identity::Spec;
use crate::manifest::Manifest;
use crate::session::{PackageTable, Pkg};

/// The program as its manifests declare it: the nodes in topological
/// order — everything a node declares precedes it.
pub(crate) struct ProgramGraph<'a> {
    nodes: Vec<Option<Node<'a>>>,
    entry_root: Spec,
}

/// A package, before and after its compile — one state at a time; the
/// second is never replaced.
pub(crate) enum Node<'a> {
    /// collected: its imports resolve before it compiles
    Collected(CollectedPkg<'a>),
    /// compiled once: its compiled data
    Compiled(Box<CompiledNode<'a>>),
}

/// One compiled package: its compiled data (the name world is local to
/// its compile and dies with it).
pub(crate) struct CompiledNode<'a> {
    pub(crate) pkg: &'a Pkg,
    pub(crate) data: crate::keyed::PkgCompiledData,
}

impl<'a> Node<'a> {
    pub(crate) fn pkg(&self) -> &'a Pkg {
        match self {
            Node::Collected(c) => c.pkg,
            Node::Compiled(c) => c.pkg,
        }
    }
}

/// One package of the collected program: its loaded tree, its
/// manifest-declared dependency edges and its resolved import index.
pub(crate) struct CollectedPkg<'a> {
    pub(crate) pkg: &'a Pkg,
    pub(crate) deps: Vec<usize>,
    pub(crate) imports: Option<crate::graph::ImportIndex>,
}

impl<'a> ProgramGraph<'a> {
    /// Build the program graph from the manifests: from each root,
    /// every `deps` row (plus the entry root's `dev-deps`) is an edge,
    /// and the prelude is every non-prelude node's virtual dependency.
    /// C2 (an unresolvable manifest row) and C3 (a package cycle) ride
    /// beside the graph for the one gate — never a pre-gate `Err`.
    pub(crate) fn of_manifests(
        table: &'a PackageTable,
        entry_root: &Spec,
        roots: &[Spec],
    ) -> (ProgramGraph<'a>, Vec<Diag>) {
        let mut collector = Collector {
            table,
            entry_root: entry_root.clone(),
            nodes: Vec::new(),
            indices: HashMap::new(),
            visiting: HashSet::new(),
            diags: Vec::new(),
        };
        for spec in roots {
            if collector.indices.contains_key(spec) {
                continue;
            }
            if let Err(e) = collector.table.resolve(spec) {
                collector
                    .diags
                    .push(Diag::new(Span::new(0, 0), e.to_string()));
                continue;
            }
            let _ = collector.collect_spec(spec);
        }
        let diags = collector.diags;
        let graph = ProgramGraph {
            nodes: collector
                .nodes
                .into_iter()
                .map(|c| Some(Node::Collected(c)))
                .collect(),
            entry_root: entry_root.clone(),
        };
        (graph, diags)
    }

    /// The entry root the walk was asked to compile (the one package
    /// whose `dev-deps` are nameable in a bare import head).
    pub(crate) fn entry_root(&self) -> &Spec {
        &self.entry_root
    }

    /// The collected nodes, in topological order.
    pub(crate) fn nodes(&self) -> impl Iterator<Item = &CollectedPkg<'a>> {
        self.nodes.iter().filter_map(|n| match n {
            Some(Node::Collected(c)) => Some(c),
            _ => None,
        })
    }

    pub(crate) fn node_count(&self) -> usize {
        self.nodes.len()
    }

    pub(crate) fn collected_at(&self, idx: usize) -> Option<&CollectedPkg<'a>> {
        match self.nodes.get(idx)?.as_ref()? {
            Node::Collected(c) => Some(c),
            _ => None,
        }
    }

    pub(crate) fn compiled_at(&self, idx: usize) -> Option<&CompiledNode<'a>> {
        match self.nodes.get(idx)?.as_ref()? {
            Node::Compiled(c) => Some(c.as_ref()),
            _ => None,
        }
    }

    pub(crate) fn data_at(&self, idx: usize) -> Option<&crate::keyed::PkgCompiledData> {
        self.compiled_at(idx).map(|c| &c.data)
    }

    pub(crate) fn pkg_at(&self, idx: usize) -> Option<&'a Pkg> {
        self.nodes.get(idx)?.as_ref().map(|n| n.pkg())
    }

    /// The node index whose package key is `spec`, any state.
    pub(crate) fn node_of(&self, pkg: &Spec) -> usize {
        self.nodes
            .iter()
            .position(|n| n.as_ref().is_some_and(|n| n.pkg().spec == *pkg))
            .unwrap_or_else(|| panic!("package `{pkg}` is not a graph node"))
    }

    /// The compiled packages, in topological order.
    pub(crate) fn compiled(&self) -> impl Iterator<Item = (&Spec, &crate::keyed::PkgCompiledData)> {
        self.nodes.iter().filter_map(|n| match n {
            Some(Node::Compiled(c)) => Some((&c.pkg.spec, &c.data)),
            _ => None,
        })
    }

    fn set_imports(&mut self, idx: usize, imports: crate::graph::ImportIndex) {
        if let Some(Node::Collected(c)) = self.nodes.get_mut(idx).and_then(|n| n.as_mut()) {
            c.imports = Some(imports);
        }
    }

    /// Resolve one node's import leaves once, after all of its
    /// dependencies have compiled and before the node compiles. Reads
    /// the node's own loaded trees and every reached owner's compiled
    /// data from the graph node directly.
    pub(crate) fn resolve_imports(
        &mut self,
        node: usize,
        table: &PackageTable,
        _manifest: &Manifest,
    ) -> Result<(), Vec<Diag>> {
        let label = self
            .pkg_at(node)
            .map(|pkg| table.label(&pkg.spec).into_owned())
            .expect("a graph node has a package");
        let imports = super::imports::resolve_node(table, self, node, &label)?;
        self.set_imports(node, imports);
        Ok(())
    }

    /// Store a package's compiled data on its node.
    pub(crate) fn store_compiled(&mut self, node: usize, data: crate::keyed::PkgCompiledData) {
        let pkg = self
            .nodes
            .get(node)
            .and_then(|n| n.as_ref())
            .map(|n| n.pkg())
            .expect("compiled node exists");
        self.nodes[node] = Some(Node::Compiled(Box::new(CompiledNode { pkg, data })));
    }

    /// What one graph node reaches: direct deps, the reference closure
    /// over already-compiled data, and the resolved import index — all
    /// borrowed from the graph, re-minted by the compile at the crossing
    /// (`Reached::in_names`).
    pub(crate) fn reached_of(&self, node: usize) -> crate::graph::Reached<'_> {
        let collected = self.collected_at(node).expect("collected node");
        let imports = collected
            .imports
            .clone()
            .unwrap_or_else(crate::graph::ImportIndex::empty);
        let mut all: Vec<super::inputs::ReachedDep<'_>> = self
            .nodes
            .iter()
            .enumerate()
            .filter_map(|(i, n)| match n {
                Some(Node::Compiled(c)) => Some(super::inputs::ReachedDep {
                    graph_node: i,
                    pkg: c.pkg.spec.clone(),
                    kind: if self.is_prelude(c.pkg) {
                        crate::session::DepKind::Prelude
                    } else {
                        crate::session::DepKind::Declared
                    },
                    data: &c.data,
                }),
                _ => None,
            })
            .collect();
        all.sort_by_key(|d| d.graph_node);
        let mut deps: Vec<super::inputs::ReachedDep<'_>> = Vec::new();
        for &j in &collected.deps {
            if let Some(d) = all.iter().find(|d| d.graph_node == j).cloned() {
                if d.kind != crate::session::DepKind::Prelude {
                    deps.push(d);
                }
            }
        }
        let root_spec = collected.pkg.spec.clone();
        let closure = super::inputs::closure_from(&deps, &imports, &all, &root_spec);
        crate::graph::Reached {
            deps,
            closure,
            imports,
        }
    }

    fn is_prelude(&self, pkg: &Pkg) -> bool {
        pkg.engine_builtin
    }
}

struct Collector<'a> {
    table: &'a PackageTable,
    entry_root: Spec,
    nodes: Vec<CollectedPkg<'a>>,
    indices: HashMap<Spec, usize>,
    visiting: HashSet<Spec>,
    diags: Vec<Diag>,
}

impl<'a> Collector<'a> {
    fn collect_spec(&mut self, spec: &Spec) -> Option<usize> {
        if let Some(&idx) = self.indices.get(spec) {
            return Some(idx);
        }
        let Ok(pkg) = self.table.resolve(spec) else {
            return None;
        };
        let spec = pkg.spec.clone();
        if let Some(&idx) = self.indices.get(&spec) {
            return Some(idx);
        }
        let label = self.table.label(&spec).into_owned();
        self.visiting.insert(spec.clone());

        let mut deps: Vec<usize> = Vec::new();
        let dep_names: Vec<String> = pkg.manifest.deps.keys().cloned().collect();
        for name in &dep_names {
            self.add_manifest_edge(&label, name, &mut deps);
        }
        if spec == self.entry_root {
            let dev_names: Vec<String> = pkg.manifest.dev_deps.keys().cloned().collect();
            for name in &dev_names {
                self.add_manifest_edge(&label, name, &mut deps);
            }
        }
        // the prelude — the virtual dep of every non-prelude node
        if let Some(prelude_spec) = self.table.prelude().map(|p| p.spec.clone()) {
            if prelude_spec != spec {
                self.add_edge_to_spec(&prelude_spec, &mut deps);
            }
        }

        let idx = self.nodes.len();
        self.nodes.push(CollectedPkg {
            pkg,
            deps,
            imports: None,
        });
        self.indices.insert(spec.clone(), idx);
        self.visiting.remove(&spec);
        Some(idx)
    }

    fn add_manifest_edge(&mut self, consumer_label: &str, name: &str, deps: &mut Vec<usize>) {
        let target = match self.table.resolve_head(name) {
            Ok(pkg) => pkg.spec.clone(),
            Err(_) => {
                self.diags.push(Diag::new(
                    Span::new(0, 0),
                    format!(
                        "`{consumer_label}` declares dependency `{name}` — nothing loaded answers it"
                    ),
                ));
                return;
            }
        };
        self.add_edge_to_spec(&target, deps);
    }

    fn add_edge_to_spec(&mut self, target: &Spec, deps: &mut Vec<usize>) {
        if self.visiting.contains(target) {
            let dep_label = self.table.label(target).into_owned();
            self.diags.push(Diag::new(
                Span::new(0, 0),
                format!("cyclic import: `{dep_label}` is already being compiled"),
            ));
            return;
        }
        if let Some(idx) = self.collect_spec(target) {
            push_dep(deps, idx);
        }
    }
}

fn push_dep(deps: &mut Vec<usize>, idx: usize) {
    if !deps.contains(&idx) {
        deps.push(idx);
    }
}
