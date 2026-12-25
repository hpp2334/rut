//! The collected program graph: the packages of a program in
//! topological order, with the import sites of each package and each
//! specifier's verdict. `ProgramGraph::collect` is the only reader of
//! import specifiers and the only asker of the dep door — the gate and
//! the compile pass read this record (Law 7).

use std::collections::{HashMap, HashSet};

use rut_ast::lexer::diag::Diag;
use rut_ast::lexer::span::Span;
use rut_ast::parser::{spec_kind, SpecKind};
use rut_ast::{Handle, ImportNode, ItemRef};

use rut_ir::program::ModuleExports;

use crate::filed::InFile;
use crate::identity::Spec;
use crate::mods::{refusal_msg, ModuleEdges, SpecRefused};
use crate::module_tree::ModuleId;
use crate::pkg::scope::PkgScope;
use crate::session::{PackageTable, Pkg};

use super::walk::label_diags;

/// The program as its `use` lines declare it: the nodes in topological
/// order — everything a node uses precedes it.
pub(crate) struct ProgramGraph<'a> {
    nodes: Vec<Option<Node<'a>>>,
}

/// A package, before and after its compile — one state at a time; the
/// second is never replaced.
pub(crate) enum Node<'a> {
    /// collected: its sites read
    Collected(CollectedPkg<'a>),
    /// compiled once: the parked name world and the export view it laid
    Compiled(Box<CompiledPkg<'a>>),
}

/// One compiled package: the parked name world (the ask's scope) and
/// the export view its compile laid.
pub(crate) struct CompiledPkg<'a> {
    pub(crate) pkg: &'a Pkg,
    pub(crate) scope: PkgScope<'a>,
    pub(crate) exports: ModuleExports,
}

impl<'a> Node<'a> {
    pub(crate) fn pkg(&self) -> &'a Pkg {
        match self {
            Node::Collected(c) => c.pkg,
            Node::Compiled(c) => c.pkg,
        }
    }
}

/// One package of the collected program: its loaded tree, its import
/// sites and the nodes it binds.
pub(crate) struct CollectedPkg<'a> {
    pub(crate) pkg: &'a Pkg,
    pub(crate) imports: Vec<ImportSite>,
    pub(crate) deps: Vec<usize>,
}

/// One import item of one module file, beside its specifier's verdict.
pub(crate) struct ImportSite {
    pub(crate) node: InFile<Handle<ImportNode>>,
    pub(crate) head: Head,
}

/// What one import specifier names — the graph's one classification of
/// it. A head can never be ambiguous: the three shapes are disjoint by
/// construction (`@`/`@/…` and `./`/`../` own, a bare name a dep).
#[derive(Clone)]
pub(crate) enum Head {
    /// a dependency: `nodes[i]`, and `i` is always earlier in `nodes`
    /// than the site's own node
    Dep(usize),
    /// one of this package's own rows: no package edge
    Own(ModuleId),
    /// nothing, an undeclared package, or a cycle — the diagnostic made
    /// at the site
    Unresolved(Diag),
}

impl<'a> ProgramGraph<'a> {
    /// Collect the program once, depth-first from each root. `roots[0]`
    /// is the program root the use-door names (`dev-deps` may be used
    /// there only). Answers the nodes in topological order; `Err` only
    /// when the collection itself cannot proceed (an unresolved root or
    /// the scope budget). A bad use head is a site verdict, reported by
    /// the gate beside every parse panel.
    pub(crate) fn collect(
        table: &'a PackageTable,
        roots: &[Spec],
    ) -> Result<ProgramGraph<'a>, Vec<Diag>> {
        let Some(root) = roots.first() else {
            return Ok(ProgramGraph { nodes: Vec::new() });
        };
        let mut collector = Collector {
            table,
            root: root.clone(),
            nodes: Vec::new(),
            indices: HashMap::new(),
            visiting: HashSet::new(),
        };
        for spec in roots {
            collector.collect_pkg(spec)?;
        }
        Ok(ProgramGraph {
            nodes: collector
                .nodes
                .into_iter()
                .map(|c| Some(Node::Collected(c)))
                .collect(),
        })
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

    pub(crate) fn compiled_at(&self, idx: usize) -> Option<&CompiledPkg<'a>> {
        match self.nodes.get(idx)?.as_ref()? {
            Node::Compiled(c) => Some(c.as_ref()),
            _ => None,
        }
    }

    pub(crate) fn pkg_at(&self, idx: usize) -> Option<&'a Pkg> {
        self.nodes.get(idx)?.as_ref().map(|n| n.pkg())
    }

    /// The node index whose package key is `spec`, any state — the
    /// Foreign-row lane's answer (a leaf binding through a re-export
    /// row names the dep by its node).
    pub(crate) fn node_of_spec(&self, spec: &Spec) -> Option<usize> {
        self.nodes
            .iter()
            .position(|n| n.as_ref().is_some_and(|n| n.pkg().spec == *spec))
    }

    /// Find the compiled package whose key is `spec`, with its node index.
    pub(crate) fn take_compiled(&mut self, spec: &Spec) -> Option<(usize, CompiledPkg<'a>)> {
        let idx = self
            .nodes
            .iter()
            .position(|n| matches!(n, Some(Node::Compiled(c)) if c.pkg.spec == *spec))?;
        match self.nodes[idx].take()? {
            Node::Compiled(c) => Some((idx, *c)),
            other => {
                self.nodes[idx] = Some(other);
                None
            }
        }
    }

    pub(crate) fn put_node(&mut self, idx: usize, node: Node<'a>) {
        self.nodes[idx] = Some(node);
    }

    pub(crate) fn put_compiled(&mut self, idx: usize, pkg: CompiledPkg<'a>) {
        self.nodes[idx] = Some(Node::Compiled(Box::new(pkg)));
    }
}

struct Collector<'a> {
    table: &'a PackageTable,
    root: Spec,
    nodes: Vec<CollectedPkg<'a>>,
    indices: HashMap<Spec, usize>,
    visiting: HashSet<Spec>,
}

impl<'a> Collector<'a> {
    fn collect_pkg(&mut self, spec: &Spec) -> Result<usize, Vec<Diag>> {
        if let Some(&idx) = self.indices.get(spec) {
            return Ok(idx);
        }
        let table = self.table;
        let pkg = match table.resolve(spec) {
            Ok(pkg) => pkg,
            Err(e) => return Err(vec![Diag::new(Span::new(0, 0), e.to_string())]),
        };
        let spec = pkg.spec.clone();
        if let Some(&idx) = self.indices.get(&spec) {
            return Ok(idx);
        }
        let label = table.label(&spec).into_owned();
        self.visiting.insert(spec.clone());

        let files = &pkg.files;
        let modules = &pkg.modules;
        let mut imports: Vec<ImportSite> = Vec::new();
        let mut deps: Vec<usize> = Vec::new();
        for m in files.modules() {
            if files.is_broken(m) {
                continue;
            }
            let ast = files.ast(m);
            let record = modules.record(m).to_string();
            for &it in files.items(m) {
                let ItemRef::Import(ih) = it else {
                    continue;
                };
                let d = ih.get(ast);
                let spec_text = d.spec.text.clone();
                let span = InFile::new(m, it.span(ast));
                let head = match spec_kind(&spec_text) {
                    // a bare name: the dep door — the reserved name,
                    // a declared row, or the refusal (the cycle check
                    // keeps the compilation a DAG)
                    Ok(SpecKind::Bare) => match table.resolve_dep(&spec, &spec_text, &self.root) {
                        Err(e) => {
                            Head::Unresolved(one_labelled(files.diag(span, e.to_string()), &label))
                        }
                        Ok(r) => {
                            let dep_spec = r.pkg.spec.clone();
                            if self.visiting.contains(&dep_spec) {
                                let dep_label = table.label(&dep_spec).into_owned();
                                let diag = files.diag(
                                    span,
                                    format!(
                                        "cyclic import: `{dep_label}` is already being compiled"
                                    ),
                                );
                                Head::Unresolved(one_labelled(diag, &label))
                            } else {
                                let idx = self.collect_pkg(&dep_spec)?;
                                push_dep(&mut deps, idx);
                                Head::Dep(idx)
                            }
                        }
                    },
                    // an own-package specifier: the package's rows —
                    // the stem the walk staged, or the refusal's four
                    // sentences at the specifier's span
                    Ok(_) => match ModuleEdges::resolve(&record, &spec_text) {
                        Err(why) => {
                            let stem =
                                ModuleEdges::resolve(&record, &spec_text).unwrap_or_default();
                            let msg = format!(
                                "`{}` — {}",
                                spec_text,
                                refusal_msg(&spec_text, &stem, why)
                            );
                            Head::Unresolved(one_labelled(files.diag(span, msg), &label))
                        }
                        Ok(stem) => match modules.row_of_key(&stem) {
                            Some(id) => Head::Own(id),
                            None => {
                                let msg = format!(
                                    "`{}` — {}",
                                    spec_text,
                                    refusal_msg(&spec_text, &stem, SpecRefused::Missing)
                                );
                                Head::Unresolved(one_labelled(files.diag(span, msg), &label))
                            }
                        },
                    },
                    // a malformed spelling: the grammar refused it at
                    // the literal (P8) and the panel carries the diag —
                    // the site still resolves nowhere
                    Err(_) => Head::Unresolved(Diag::new(Span::new(0, 0), String::new())),
                };
                imports.push(ImportSite {
                    node: InFile::new(m, ih),
                    head,
                });
            }
        }

        // the prelude — the ONE dep collected without a site: the
        // reserved name is a virtual dep every unit references
        if let Some(prelude) = table.prelude() {
            let prelude_spec = prelude.spec.clone();
            if prelude_spec != spec && !deps.iter().any(|&i| self.nodes[i].pkg.spec == prelude_spec)
            {
                if self.visiting.contains(&prelude_spec) {
                    return Err(vec![Diag::new(
                        Span::new(0, 0),
                        format!(
                            "cyclic import: `{}` is already being compiled",
                            table.label(&prelude_spec)
                        ),
                    )]);
                }
                let idx = self.collect_pkg(&prelude_spec)?;
                push_dep(&mut deps, idx);
            }
        }

        // the re-export rows that leave the package: a consumer
        // importing through this package's surface binds from the dep
        // the row names — the dep is in the graph before any compile
        // reads a row of it
        for m in files.modules() {
            for (_, _, target) in modules.reexports(m) {
                let crate::module_tree::ReexportTarget::Foreign(dep_name, _) = target else {
                    continue;
                };
                let Ok(r) = table.resolve_dep(&spec, dep_name, &self.root) else {
                    continue;
                };
                let dep_spec = r.pkg.spec.clone();
                if self.visiting.contains(&dep_spec)
                    || deps.iter().any(|&i| self.nodes[i].pkg.spec == dep_spec)
                {
                    continue;
                }
                let idx = self.collect_pkg(&dep_spec)?;
                push_dep(&mut deps, idx);
            }
        }

        let idx = self.nodes.len();
        self.nodes.push(CollectedPkg { pkg, imports, deps });
        self.indices.insert(spec.clone(), idx);
        self.visiting.remove(&spec);
        Ok(idx)
    }
}

fn push_dep(deps: &mut Vec<usize>, idx: usize) {
    if !deps.contains(&idx) {
        deps.push(idx);
    }
}

fn one_labelled(diag: Diag, label: &str) -> Diag {
    label_diags([diag], label)
        .into_iter()
        .next()
        .expect("one diagnostic in")
}
