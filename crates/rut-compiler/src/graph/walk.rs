//! The graph walk itself: [`Walk`] gates and compiles every package of
//! the program in topological order, each over its own tables, and keeps
//! the one structure — the collected [`ProgramGraph`] — as its state.

use rut_ast::lexer::diag::Diag;
use rut_ast::lexer::span::Span;
use rut_ast::{Doc, ItemRef, Vis};
use std::collections::{BTreeMap, HashSet};

use super::program::ProgramGraph;
use crate::filed::InFile;
use crate::key::Spec;
use crate::mods::ModuleEdges;
use crate::module_tree::{ModuleId, ModuleTree};
use crate::session::files::{ModuleFileSpan, PkgFiles};
use crate::session::{PackageTable, Pkg};

/// The walk's own state while it compiles — private fields (the
/// stage-capsule law). It owns the collected graph and drives each
/// package compile it is handed.
pub(crate) struct Walk<'a> {
    table: &'a PackageTable<'a>,
    graph: ProgramGraph<'a>,
    diags: Vec<Diag>,
}

impl<'a> Walk<'a> {
    /// The walk's door (`Walk::compile`): the entrypoint must be offered;
    /// then collect the program from its manifests, gate it, compile each
    /// package in topological order — each package over its own tables,
    /// resolving its own imports — and link.
    pub(crate) fn compile(
        table: &'a PackageTable<'a>,
        root: &Spec,
        bindings: &crate::session::HostBindings,
    ) -> super::CompileOutcome {
        if table.resolve(root).is_err() {
            return super::CompileOutcome {
                diags: vec![Diag::new(
                    Span::new(0, 0),
                    format!(
                        "entrypoint `{}` is not offered — add a package with that key",
                        table.label(root)
                    ),
                )],
                linked: None,
            };
        }
        Walk::collect(table, root).run(bindings)
    }

    fn collect(table: &'a PackageTable<'a>, root: &Spec) -> Walk<'a> {
        let roots = [root.clone()];
        let (graph, diags) = ProgramGraph::of_manifests(table, root, &roots);
        Walk {
            table,
            graph,
            diags: Doc::canonical_panel(diags),
        }
    }

    /// Append diagnostics through the one panel canonicalization.
    fn append_diags(&mut self, rows: impl IntoIterator<Item = Diag>) {
        self.diags.extend(rows);
        let rows = std::mem::take(&mut self.diags);
        self.diags = Doc::canonical_panel(rows);
    }

    fn run(mut self, bindings: &crate::session::HostBindings) -> super::CompileOutcome {
        self.gate();
        let check = self.program_check();
        self.append_diags(check);
        if !self.diags.is_empty() {
            return self.stopped();
        }
        let labels = super::DiagLabels::of(self.table);
        let specs: Vec<Spec> = self.graph.packages().map(|pkg| pkg.spec.clone()).collect();
        for spec in &specs {
            if self.compile_node(spec, &labels).is_err() {
                return self.stopped();
            }
        }
        match crate::link::Linker::link(&self.graph, self.graph.entry_root(), &labels, bindings) {
            Ok(program) => super::CompileOutcome {
                diags: Vec::new(),
                linked: Some(program),
            },
            Err(diags) => super::CompileOutcome {
                diags: Doc::canonical_panel(diags),
                linked: None,
            },
        }
    }

    fn stopped(self) -> super::CompileOutcome {
        super::CompileOutcome {
            diags: Doc::canonical_panel(self.diags),
            linked: None,
        }
    }

    /// Compile one package: hand it the graph's compiled dependency data;
    /// the package resolves its own imports and owns its inputs. A
    /// failure's rows join `diags`.
    fn compile_node(&mut self, spec: &Spec, labels: &super::DiagLabels) -> Result<(), ()> {
        let pkg = self.graph.pkg_at(spec).expect("a graph node has a package");
        let compiled = self.graph.compiled_deps_of(spec);
        match crate::pkg::Compile::compile(pkg, self.table, self.graph.entry_root(), compiled) {
            Ok(data) => {
                self.graph.store_compiled(spec, data);
                Ok(())
            }
            Err(owned) => {
                self.append_diags(super::label_owned(owned, labels));
                Err(())
            }
        }
    }

    /// Report the whole program's shape at once: each package's parse
    /// panel and file cycle, beside the manifest graph's C2/C3. Every
    /// package in order. Nothing compiles unless the list is empty.
    fn gate(&mut self) {
        let mut rows = Vec::new();
        for pkg in self.graph.packages() {
            let label = self.table.label(&pkg.spec).into_owned();
            if !pkg.files.is_clean() {
                rows.extend(label_diags(pkg.files.errors(), &label));
            }
            if let Some(diag) = self.file_import_cycle(pkg) {
                rows.extend(label_diags([diag], &label));
            }
            for doubled in pkg.modules.doubled() {
                let first = pkg.modules.module_path(doubled.first);
                let second = pkg.modules.module_path(doubled.second);
                let diag = pkg.files.diag(
                    InFile::new(doubled.second, Span::new(0, 0)),
                    format!(
                        "both `{first}` and `{second}` spell the module `{}` — keep one",
                        doubled.name
                    ),
                );
                rows.extend(label_diags([diag], &label));
            }
        }
        self.append_diags(rows);
    }

    /// The compile's program-check half: every loaded package's import
    /// specifiers that resolve nowhere, in graph order, labelled by the
    /// consumer package and importing module name. The program root leads
    /// the roots list so its `dev-deps` stay nameable; every loaded package
    /// is a root so every loaded source's heads are checked.
    fn program_check(&self) -> Vec<Diag> {
        let root = self.graph.entry_root();
        let mut specs = vec![root.clone()];
        for (spec, _) in self.table.packages() {
            if spec != root {
                specs.push(spec.clone());
            }
        }
        let (graph, _manifest_diags) = ProgramGraph::of_manifests(self.table, root, &specs);
        let mut diags = Vec::new();
        for pkg in graph.packages() {
            let label = self.table.label(&pkg.spec);
            let rows = crate::pkg::ImportHeads::diagnose(pkg, self.table, root);
            diags.extend(label_diags(rows, &label));
        }
        diags
    }

    /// ONE DFS over a package's resolved own-package IMPORT edges
    /// (`Vis::Self_` items only): module-row starts, each file's edges in
    /// source order. The first import back edge wins — G7 at the closing
    /// edge's specifier span; a diamond visits each file once and reports
    /// nothing.
    fn file_import_cycle(&self, pkg: &Pkg<'_>) -> Option<Diag> {
        let files = &pkg.files;
        let modules = &pkg.modules;
        let mut edges: BTreeMap<ModuleId, Vec<(ModuleId, ModuleFileSpan)>> = BTreeMap::new();
        for m in files.modules() {
            if files.is_broken(m) {
                continue;
            }
            let ast = files.ast(m);
            let module_path = modules.module_path(m).to_string();
            for &it in files.items(m) {
                let ItemRef::Import(ih) = it else {
                    continue;
                };
                let d = ih.get(ast);
                if d.vis() != Vis::Self_ {
                    continue;
                }
                let spec_text = &d.spec.text;
                match rut_ast::parser::spec_kind(spec_text) {
                    Ok(rut_ast::parser::SpecKind::Bare) | Err(_) => continue,
                    Ok(_) => {}
                }
                let Ok(stem) = ModuleEdges::resolve(&module_path, spec_text) else {
                    continue;
                };
                let Some(target) = modules.row_of_stem(&stem) else {
                    continue;
                };
                edges
                    .entry(m)
                    .or_default()
                    .push((target, InFile::new(m, d.spec.span)));
            }
        }
        let mut seen: HashSet<ModuleId> = HashSet::new();
        let mut path: Vec<ModuleId> = Vec::new();
        for m in files.modules() {
            if let Some(diag) = import_cycle_dfs(files, modules, &edges, m, &mut path, &mut seen) {
                return Some(diag);
            }
        }
        None
    }
}

fn import_cycle_dfs(
    files: &PkgFiles<'_>,
    modules: &ModuleTree,
    edges: &BTreeMap<ModuleId, Vec<(ModuleId, ModuleFileSpan)>>,
    m: ModuleId,
    path: &mut Vec<ModuleId>,
    seen: &mut HashSet<ModuleId>,
) -> Option<Diag> {
    if !seen.insert(m) {
        return None;
    }
    path.push(m);
    for (target, span) in edges.get(&m).into_iter().flatten() {
        if path.contains(target) {
            let module_path = modules.module_path(*target).to_string();
            return Some(files.diag(
                *span,
                format!("cyclic import: `{module_path}` is already being resolved"),
            ));
        }
        if let Some(diag) = import_cycle_dfs(files, modules, edges, *target, path, seen) {
            return Some(diag);
        }
    }
    path.pop();
    None
}

pub(crate) fn label_diags(diags: impl IntoIterator<Item = Diag>, label: &str) -> Vec<Diag> {
    diags
        .into_iter()
        .map(|d| match d.file.clone() {
            Some(key) => d.in_file(diag_file(label, &key)),
            None => d,
        })
        .collect()
}

pub(crate) fn diag_file(label: &str, key: &str) -> String {
    if key.is_empty() {
        label.to_string()
    } else {
        format!("{label}/{key}")
    }
}
