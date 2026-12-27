//! The graph walk itself: [`WalkData`] compiles every package of the
//! program in topological order, each over its own tables, and keeps
//! the one structure — the collected [`ProgramGraph`] — as its state.

use rut_ast::lexer::diag::Diag;
use rut_ast::lexer::span::Span;
use rut_ast::{ItemRef, Vis};
use rut_ir::Interner;
use std::collections::{BTreeMap, HashSet};

use super::program::ProgramGraph;
use crate::filed::InFile;
use crate::identity::Spec;
use crate::mods::ModuleEdges;
use crate::module_tree::{ModuleId, ModuleTree};
use crate::session::files::{ModuleFileSpan, PkgFiles};
use crate::session::PackageTable;

/// The walk's own state while it compiles — private fields (the
/// stage-capsule law). It owns the collected graph and drives each
/// package compile it is handed.
pub(super) struct WalkData<'a> {
    graph: ProgramGraph<'a>,
    diags: Vec<Diag>,
}

impl<'a> WalkData<'a> {
    /// The one terminal: check that `root` is offered and every loaded
    /// package's `use` heads resolve, gate the manifest graph (per-node
    /// parse panels, file cycles, doubled spellings), then compile each
    /// node in topological order — each package over its own local
    /// tables — and link the finished program. Every refusal rides the
    /// one diagnostics list; nothing compiles unless it is empty.
    pub(super) fn run(
        table: &'a PackageTable,
        root: &Spec,
        names: &mut Interner,
    ) -> super::GraphOutput {
        if table.resolve(root).is_err() {
            return super::GraphOutput {
                diags: vec![Diag::new(
                    Span::new(0, 0),
                    format!(
                        "entrypoint `{}` is not offered — .pkg(..)/.load(..) it (or offer the walk's root) before .compile()",
                        table.label(root)
                    ),
                )],
                program: None,
            };
        }
        let roots = [root.clone()];
        let (graph, manifest_diags) = ProgramGraph::of_manifests(table, root, &roots);
        let mut walk = WalkData {
            graph,
            diags: manifest_diags,
        };
        walk.gate(table);
        walk.diags.extend(program_check(table, root));
        if !walk.diags.is_empty() {
            return super::GraphOutput {
                diags: walk.diags,
                program: None,
            };
        }
        let labels = super::DiagLabels::of(table);
        for i in 0..walk.graph.node_count() {
            let Some(node) = walk.graph.collected_at(i) else {
                continue;
            };
            let pkg = node.pkg;
            let result = {
                if let Err(rows) = walk.graph.resolve_imports(i, table, &pkg.manifest) {
                    let mut diags = std::mem::take(&mut walk.diags);
                    diags.extend(rows);
                    return super::GraphOutput {
                        diags,
                        program: None,
                    };
                }
                let inputs = walk.graph.inputs_of(i);
                crate::pkg::compile(pkg, inputs, names)
            };
            let data = match result {
                Ok(data) => data,
                Err(owned) => {
                    let mut rows = super::label_owned(owned, &labels);
                    // preserve prior diagnostics beside compile errors
                    let mut diags = std::mem::take(&mut walk.diags);
                    diags.append(&mut rows);
                    return super::GraphOutput {
                        diags,
                        program: None,
                    };
                }
            };
            walk.graph.store_compiled(i, data);
        }
        match crate::link::Linker::link(&walk.graph, root, &labels) {
            Ok(program) => super::GraphOutput {
                diags: Vec::new(),
                program: Some(program),
            },
            Err(diags) => super::GraphOutput {
                diags,
                program: None,
            },
        }
    }

    /// Report the whole program's shape at once: each node's parse
    /// panel and file cycle, beside the manifest graph's C2/C3. Every
    /// package in order. Nothing compiles unless the list is empty.
    fn gate(&mut self, table: &PackageTable) {
        for node in self.graph.nodes() {
            let label = table.label(&node.pkg.spec).into_owned();
            if !node.pkg.files.is_clean() {
                self.diags
                    .extend(label_diags(node.pkg.files.errors(), &label));
            }
            if let Some(diag) = file_import_cycle(node) {
                self.diags.extend(label_diags([diag], &label));
            }
            for doubled in node.pkg.modules.doubled() {
                let first = node.pkg.modules.module_path(doubled.first);
                let second = node.pkg.modules.module_path(doubled.second);
                let diag = node.pkg.files.diag(
                    InFile::new(doubled.second, Span::new(0, 0)),
                    format!(
                        "both `{first}` and `{second}` spell the module `{}` — keep one",
                        doubled.name
                    ),
                );
                self.diags.extend(label_diags([diag], &label));
            }
        }
    }
}

/// The compile's program-check half: every loaded package's import
/// specifiers that resolve nowhere, in graph order, labelled by the
/// consumer package and importing module name. The program root leads
/// the roots list so its `dev-deps` stay nameable; every loaded package
/// is a root so every loaded source's heads are checked.
fn program_check(table: &PackageTable, root: &Spec) -> Vec<Diag> {
    let mut specs = vec![root.clone()];
    for (spec, _) in table.packages() {
        if spec != root {
            specs.push(spec.clone());
        }
    }
    let (graph, _manifest_diags) = ProgramGraph::of_manifests(table, root, &specs);
    let mut diags = Vec::new();
    for (spec, diag) in super::import_head_diags(table, &graph) {
        let label = table.label(&spec);
        diags.extend(label_diags([diag], &label));
    }
    diags
}

/// ONE DFS over a package's resolved own-package IMPORT edges
/// (`Vis::Self_` items only): module-row starts, each file's edges in
/// source order. The first import back edge wins — G7 at the closing
/// edge's specifier span; a diamond visits each file once and reports
/// nothing.
fn file_import_cycle(node: &super::program::CollectedPkg<'_>) -> Option<Diag> {
    let files = &node.pkg.files;
    let modules = &node.pkg.modules;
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

fn import_cycle_dfs(
    files: &PkgFiles,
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
