//! The collected program graph: the packages of a program in
//! topological order, from the manifests' declared rows. Every `deps`
//! row (and the root's `dev-deps`) is an edge to the package that
//! answers that name, and the prelude is every non-prelude node's
//! virtual dependency. A node IS its package: the manifest `deps`
//! (by key) and, once compiled, its compiled data. Import resolution
//! and compile inputs belong to the package compile; the graph only
//! hands it `CompiledDeps`.

use std::collections::HashSet;

use rut_ast::lexer::diag::Diag;
use rut_ast::lexer::span::Span;

use crate::identity::Spec;
use crate::keyed::PkgCompiledData;
use crate::session::{PackageTable, Pkg};

/// The program as its manifests declare it: the nodes in topological
/// order — everything a node declares precedes it.
pub(crate) struct ProgramGraph<'a> {
    nodes: Vec<Node<'a>>,
    entry_root: Spec,
}

/// One package of the collected program: its loaded tree, its
/// manifest-declared dependency edges (by key) and, once compiled, its
/// compiled data — written once, never replaced.
struct Node<'a> {
    pkg: &'a Pkg,
    deps: Vec<Spec>,
    compiled: Option<Box<PkgCompiledData>>,
}

/// One compiled dependency the graph hands a package compile: its
/// compiled data and how the current unit may reference it.
#[derive(Clone)]
pub(crate) struct ReachedDep<'g> {
    pub(crate) pkg: Spec,
    pub(crate) kind: crate::session::DepKind,
    pub(crate) data: &'g PkgCompiledData,
}

/// What one package compile reads from the graph: its direct
/// manifest-declared dependency data and every compiled package's
/// data in topological order.
pub(crate) struct CompiledDeps<'g> {
    pub(crate) deps: Vec<ReachedDep<'g>>,
    pub(crate) all: Vec<ReachedDep<'g>>,
}

impl CompiledDeps<'_> {
    pub(crate) fn data(&self, pkg: &Spec) -> Option<&PkgCompiledData> {
        self.all.iter().find(|d| d.pkg == *pkg).map(|d| d.data)
    }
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
            collected: HashSet::new(),
            visiting: HashSet::new(),
            diags: Vec::new(),
        };
        for spec in roots {
            if collector.collected.contains(spec) {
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
            nodes: collector.nodes,
            entry_root: entry_root.clone(),
        };
        (graph, diags)
    }

    /// The entry root the walk was asked to compile (the one package
    /// whose `dev-deps` are nameable in a bare import head).
    pub(crate) fn entry_root(&self) -> &Spec {
        &self.entry_root
    }

    /// The packages of the graph, in topological order.
    pub(crate) fn packages(&self) -> impl Iterator<Item = &'a Pkg> + '_ {
        self.nodes.iter().map(|n| n.pkg)
    }

    /// The compiled packages, in topological order.
    pub(crate) fn compiled(&self) -> impl Iterator<Item = (&Spec, &PkgCompiledData)> {
        self.nodes.iter().filter_map(|n| {
            let data = n.compiled.as_deref()?;
            Some((&n.pkg.spec, data))
        })
    }

    pub(crate) fn pkg_at(&self, pkg: &Spec) -> Option<&'a Pkg> {
        self.nodes
            .iter()
            .find(|n| n.pkg.spec == *pkg)
            .map(|n| n.pkg)
    }

    pub(crate) fn data_at(&self, pkg: &Spec) -> Option<&PkgCompiledData> {
        self.nodes
            .iter()
            .find(|n| n.pkg.spec == *pkg)
            .and_then(|n| n.compiled.as_deref())
    }

    /// Store a package's compiled data on its node — once.
    pub(crate) fn store_compiled(&mut self, pkg: &Spec, data: PkgCompiledData) {
        let node = self
            .nodes
            .iter_mut()
            .find(|n| n.pkg.spec == *pkg)
            .expect("a graph node has a package");
        assert!(node.compiled.is_none(), "a package compiles once");
        node.compiled = Some(Box::new(data));
    }

    /// What one package compile reads from the graph: its direct deps
    /// (excluding the prelude) and every compiled package in topological
    /// order.
    pub(crate) fn compiled_deps_of(&self, spec: &Spec) -> CompiledDeps<'_> {
        let node = self
            .nodes
            .iter()
            .find(|n| n.pkg.spec == *spec)
            .expect("a graph node has a package");
        let all: Vec<ReachedDep<'_>> = self
            .nodes
            .iter()
            .filter_map(|n| {
                let pkg = &n.pkg.spec;
                self.data_at(pkg).map(|data| ReachedDep {
                    pkg: pkg.clone(),
                    kind: if self.is_prelude(n.pkg) {
                        crate::session::DepKind::Prelude
                    } else {
                        crate::session::DepKind::Declared
                    },
                    data,
                })
            })
            .collect();
        let deps: Vec<ReachedDep<'_>> = node
            .deps
            .iter()
            .filter_map(|d| all.iter().find(|r| r.pkg == *d).cloned())
            .filter(|d| d.kind != crate::session::DepKind::Prelude)
            .collect();
        CompiledDeps { deps, all }
    }

    fn is_prelude(&self, pkg: &Pkg) -> bool {
        pkg.engine_builtin
    }
}

struct Collector<'a> {
    table: &'a PackageTable,
    entry_root: Spec,
    nodes: Vec<Node<'a>>,
    collected: HashSet<Spec>,
    visiting: HashSet<Spec>,
    diags: Vec<Diag>,
}

impl<'a> Collector<'a> {
    fn collect_spec(&mut self, spec: &Spec) -> bool {
        if self.collected.contains(spec) {
            return true;
        }
        let Ok(pkg) = self.table.resolve(spec) else {
            return false;
        };
        let spec = pkg.spec.clone();
        if self.collected.contains(&spec) {
            return true;
        }
        let label = self.table.label(&spec).into_owned();
        self.visiting.insert(spec.clone());

        let mut deps: Vec<Spec> = Vec::new();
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

        self.nodes.push(Node {
            pkg,
            deps,
            compiled: None,
        });
        self.collected.insert(spec.clone());
        self.visiting.remove(&spec);
        true
    }

    fn add_manifest_edge(&mut self, consumer_label: &str, name: &str, deps: &mut Vec<Spec>) {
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

    fn add_edge_to_spec(&mut self, target: &Spec, deps: &mut Vec<Spec>) {
        if self.visiting.contains(target) {
            let dep_label = self.table.label(target).into_owned();
            self.diags.push(Diag::new(
                Span::new(0, 0),
                format!("cyclic import: `{dep_label}` is already being compiled"),
            ));
            return;
        }
        if self.collect_spec(target) {
            push_dep(deps, target);
        }
    }
}

fn push_dep(deps: &mut Vec<Spec>, spec: &Spec) {
    if !deps.contains(spec) {
        deps.push(spec.clone());
    }
}
