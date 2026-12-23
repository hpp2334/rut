//! The collected program graph: the packages of a program in
//! topological order, with the `use` sites of each package and each
//! head's verdict. `ProgramGraph::collect` is the one reader of `use`
//! heads — the gate and the compile pass read this record (Law 7).

use std::collections::{HashMap, HashSet};

use rut_ast::lexer::diag::Diag;
use rut_ast::lexer::span::Span;
use rut_ast::{Handle, ItemRef, UseNode};
use rut_ir::ScopeId;

use rut_ir::program::Program;

use crate::filed::InFile;
use crate::identity::Spec;
use crate::module_tree::ModuleId;
use crate::pkg::build::Build;
use crate::pkg::scope::PkgScope;
use crate::pkg::state::Types;
use crate::session::{PackageTable, Pkg};

use super::emit::UnitState;

use super::walk::label_diags;

/// The program as its `use` lines declare it: the nodes in topological
/// order — everything a node uses precedes it.
pub(crate) struct ProgramGraph<'a> {
    nodes: Vec<Option<Node<'a>>>,
}

/// A package, before and after its compile — one state at a time; the
/// second is never replaced.
pub(crate) enum Node<'a> {
    /// collected: its scope reserved, its sites read
    Collected(CollectedPkg<'a>),
    /// compiled once: the parked name world, the program, the units
    /// emitted beside it
    Compiled(Box<CompiledPkg<'a>>),
}

/// One compiled package.
pub(crate) struct CompiledPkg<'a> {
    pub(crate) pkg: &'a Pkg,
    pub(crate) scope_id: ScopeId,
    pub(crate) scope: PkgScope<'a>,
    pub(crate) program: Program,
    /// the owner's live type tables, parked beside the scope for the
    /// units emitted after it (`Types::for_unit` reads them)
    pub(crate) parked: Types<'a>,
    /// the owner's sink, parked for the host-row signatures a unit's
    /// body reads
    pub(crate) parked_build: Build<'a>,
    pub(crate) units: Vec<UnitState<'a>>,
}

impl<'a> Node<'a> {
    pub(crate) fn pkg(&self) -> &'a Pkg {
        match self {
            Node::Collected(c) => c.pkg,
            Node::Compiled(c) => c.pkg,
        }
    }
}

/// One package of the collected program: its loaded tree, its scope
/// number (reserved when it was first reached), its `use` sites and the
/// nodes it binds.
pub(crate) struct CollectedPkg<'a> {
    pub(crate) pkg: &'a Pkg,
    pub(crate) scope: ScopeId,
    pub(crate) uses: Vec<UseSite>,
    pub(crate) deps: Vec<usize>,
}

/// One `use` item of one module file, beside its head's verdict.
pub(crate) struct UseSite {
    pub(crate) node: InFile<Handle<UseNode>>,
    pub(crate) head: Head,
}

/// What one `use` head names — the graph's one classification of it.
#[derive(Clone)]
pub(crate) enum Head {
    /// a dependency: `nodes[i]`, and `i` is always earlier in `nodes`
    /// than the site's own node
    Dep(usize),
    /// one of this package's own modules: no package edge
    Own(ModuleId),
    /// nothing, an undeclared package, or a cycle — the diagnostic made
    /// at the site
    Unresolved(Diag),
    /// names both a dependency and an own module — the diagnostic made
    /// at the site
    Ambiguous(Diag),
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
            next_scope: 1,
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

    /// Find the compiled package whose key is `spec`, with its node index.
    pub(crate) fn find_compiled(&self, spec: &Spec) -> Option<(usize, &CompiledPkg<'a>)> {
        self.nodes.iter().enumerate().find_map(|(i, n)| match n {
            Some(Node::Compiled(c)) if c.pkg.spec == *spec => Some((i, c.as_ref())),
            _ => None,
        })
    }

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

    pub(crate) fn take_node(&mut self, idx: usize) -> Option<Node<'a>> {
        self.nodes.get_mut(idx)?.take()
    }

    pub(crate) fn put_node(&mut self, idx: usize, node: Node<'a>) {
        self.nodes[idx] = Some(node);
    }

    pub(crate) fn put_compiled(&mut self, idx: usize, pkg: CompiledPkg<'a>) {
        self.nodes[idx] = Some(Node::Compiled(Box::new(pkg)));
    }

    pub(crate) fn next_scope(&self) -> ScopeId {
        let mut max = 0;
        for n in self.nodes.iter().flatten() {
            let scope = match n {
                Node::Collected(c) => c.scope,
                Node::Compiled(c) => c.scope_id,
            };
            if scope > max {
                max = scope;
            }
        }
        max + 1
    }
}

struct Collector<'a> {
    table: &'a PackageTable,
    root: Spec,
    nodes: Vec<CollectedPkg<'a>>,
    indices: HashMap<Spec, usize>,
    visiting: HashSet<Spec>,
    next_scope: ScopeId,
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
        let scope = self.reserve_scope(&label)?;
        self.visiting.insert(spec.clone());

        let files = &pkg.files;
        let modules = &pkg.modules;
        let mut uses: Vec<UseSite> = Vec::new();
        let mut deps: Vec<usize> = Vec::new();
        for m in files.modules() {
            if files.is_broken(m) {
                continue;
            }
            let ast = files.ast(m);
            for &it in files.items(m) {
                let ItemRef::Use(uh) = it else {
                    continue;
                };
                let un = uh.get(ast);
                let head_name = un.path[0];
                let head_text = files.text(InFile::new(m, head_name.span));
                let span = InFile::new(m, it.span(ast));
                let dep = table.resolve_use(&spec, head_text, &self.root).ok();
                let own = table.own_use_head(&spec, head_text, m);
                let head = match (dep, own) {
                    (None, None) => {
                        let Err(e) = table.resolve_use(&spec, head_text, &self.root) else {
                            unreachable!("the head missed both doors");
                        };
                        let diag = files.diag(span, e.to_string());
                        Head::Unresolved(one_labelled(diag, &label))
                    }
                    (Some(_), Some(target)) => {
                        let what = if target == ModuleId::ROOT {
                            "this package's own name (the root module)".to_string()
                        } else {
                            format!(
                                "this package's own module `{head_text}` ({})",
                                modules.display(target),
                            )
                        };
                        let diag = files.diag(
                            span,
                            format!(
                                "`{head_text}` names both the declared dependency `{head_text}` and {what} — \
                                 the use path is ambiguous; rename one of the two",
                            ),
                        );
                        Head::Ambiguous(one_labelled(diag, &label))
                    }
                    (None, Some(target)) => Head::Own(target),
                    (Some(r), None) => {
                        let dep_spec = r.pkg.spec.clone();
                        if self.visiting.contains(&dep_spec) {
                            let dep_label = table.label(&dep_spec).into_owned();
                            let diag = files.diag(
                                span,
                                format!("cyclic use: `{dep_label}` is already being compiled"),
                            );
                            Head::Unresolved(one_labelled(diag, &label))
                        } else {
                            let idx = self.collect_pkg(&dep_spec)?;
                            push_dep(&mut deps, idx);
                            Head::Dep(idx)
                        }
                    }
                };
                uses.push(UseSite {
                    node: InFile::new(m, uh),
                    head,
                });
            }
        }

        // the dependencies no site names, in today's order: the
        // declared module trees (an already declared dep is bound by its
        // site; a back-edge stays out), then the prelude
        for key in pkg.manifest.deps.keys() {
            let (dep_spec, flat) = match table.resolve_use(&spec, key, &self.root) {
                Ok(r) => (r.pkg.spec.clone(), r.pkg.modules.is_flat()),
                Err(_) => continue,
            };
            if self.visiting.contains(&dep_spec) || flat {
                continue;
            }
            if deps.iter().any(|&i| self.nodes[i].pkg.spec == dep_spec) {
                continue;
            }
            let idx = self.collect_pkg(&dep_spec)?;
            push_dep(&mut deps, idx);
        }
        if let Some(prelude) = table.prelude() {
            let prelude_spec = prelude.spec.clone();
            if prelude_spec != spec && !deps.iter().any(|&i| self.nodes[i].pkg.spec == prelude_spec)
            {
                if self.visiting.contains(&prelude_spec) {
                    return Err(vec![Diag::new(
                        Span::new(0, 0),
                        format!(
                            "cyclic use: `{}` is already being compiled",
                            table.label(&prelude_spec)
                        ),
                    )]);
                }
                let idx = self.collect_pkg(&prelude_spec)?;
                push_dep(&mut deps, idx);
            }
        }

        let idx = self.nodes.len();
        self.nodes.push(CollectedPkg {
            pkg,
            scope,
            uses,
            deps,
        });
        self.indices.insert(spec.clone(), idx);
        self.visiting.remove(&spec);
        Ok(idx)
    }

    fn reserve_scope(&mut self, label: &str) -> Result<ScopeId, Vec<Diag>> {
        if u32::from(self.next_scope) >= rut_ir::id::MAX_SCOPE {
            return Err(vec![Diag::new(
                Span::new(0, 0),
                format!(
                    "the module graph exceeds the scope budget ({}) — `{label}` loads past it",
                    rut_ir::id::MAX_SCOPE
                ),
            )]);
        }
        let scope = self.next_scope;
        self.next_scope += 1;
        Ok(scope)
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
