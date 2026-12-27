//! The import index: every import leaf of one package, resolved to
//! what it denotes. The graph's per-node `resolve_imports` stage
//! produces it once — reading the node's own loaded trees and
//! already-compiled dependency data — and every later stage walks the
//! same rows.

use rut_ast::lexer::diag::Diag;
use rut_ast::lexer::span::Span;
use rut_ast::parser::{spec_kind, SpecKind};
use rut_ast::{Handle, ImportClause, ImportNode, ItemRef, Name, Vis};
use rut_ir::IdentId;

use crate::filed::InFile;
use crate::identity::Spec;
use crate::keyed::NodeId;
use crate::mods::{refusal_msg, ModuleEdges, SpecRefused};
use crate::module_tree::{ModuleId, ModuleTree, ReexportEdge};
use crate::session::files::{ModuleFileSpan, PkgFiles};
use crate::session::{PackageTable, Pkg};

use super::program::ProgramGraph;

#[derive(Clone)]
pub(crate) struct ImportLeaf {
    pub(crate) node: InFile<Handle<ImportNode>>,
    pub(crate) index: u32,
    pub(crate) file: ModuleId,
    pub(crate) span: ModuleFileSpan,
    pub(crate) kind: LeafKind,
    pub(crate) target: ImportTarget,
    /// the exporting row's capability key when the imported row is gated
    pub(crate) gated: Option<crate::keyed::CapabilityKey>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum LeafKind {
    Decl,
    Namespace,
    Const,
}

#[derive(Clone)]
pub(crate) enum ImportTarget {
    Own {
        target: ModuleId,
        decl: Option<NodeId>,
        alias: IdentId,
    },
    OwnNamespace {
        target: ModuleId,
        alias: IdentId,
    },
    Dep {
        pkg: Spec,
        graph_node: usize,
        module: ModuleId,
        decl: Option<NodeId>,
        namespace: bool,
        alias: IdentId,
    },
}

impl ImportLeaf {
    pub(crate) fn name(&self, files: &PkgFiles) -> Name {
        let d = self.node.get(files);
        d.local_names()
            .nth(self.index as usize)
            .expect("the leaf's index is in range")
    }

    pub(crate) fn text<'a>(&self, files: &'a PkgFiles) -> &'a str {
        files.text(InFile::new(self.file, self.name(files).span))
    }

    pub(crate) fn is_reexport(&self, files: &PkgFiles) -> bool {
        self.node.get(files).vis() != rut_ast::Vis::Self_
    }
}

#[derive(Clone)]
pub(crate) struct ImportIndex {
    rows: Vec<ImportLeaf>,
}

impl ImportIndex {
    pub(crate) fn new(rows: Vec<ImportLeaf>) -> ImportIndex {
        ImportIndex { rows }
    }

    pub(crate) fn empty() -> ImportIndex {
        ImportIndex { rows: Vec::new() }
    }

    pub(crate) fn source_leaves(&self) -> impl Iterator<Item = &ImportLeaf> {
        self.rows.iter()
    }

    pub(crate) fn bindings(&self) -> impl Iterator<Item = &ImportLeaf> {
        self.rows
            .iter()
            .filter(|b| matches!(b.target, ImportTarget::Dep { .. }))
    }

    pub(crate) fn own_namespace_target(
        &self,
        files: &PkgFiles,
        file: ModuleId,
        name: IdentId,
    ) -> Option<ModuleId> {
        self.rows.iter().find_map(|b| {
            if b.file != file || b.kind != LeafKind::Namespace || b.name(files).ident != name {
                return None;
            }
            match &b.target {
                ImportTarget::OwnNamespace { target, .. } | ImportTarget::Own { target, .. } => {
                    Some(*target)
                }
                ImportTarget::Dep { .. } => None,
            }
        })
    }
}

pub(super) enum ImportHead {
    Own(ModuleId),
    Dep(usize),
}

/// Classify one import specifier: a bare name resolves through the
/// manifest-dep door (the reserved name is the prelude), an
/// own-package specifier resolves against the package's module rows.
#[allow(clippy::too_many_arguments)] // one specifier's own fields; no ambient cursor
pub(super) fn resolve_import_head(
    table: &PackageTable,
    graph: &ProgramGraph<'_>,
    entry_root: &Spec,
    consumer: &Spec,
    module_path: &str,
    spec_text: &str,
    span: ModuleFileSpan,
    files: &PkgFiles,
    modules: &ModuleTree,
) -> Result<ImportHead, Diag> {
    match spec_kind(spec_text) {
        Ok(SpecKind::Bare) => match table.resolve_dep(consumer, spec_text, entry_root) {
            Err(e) => Err(files.diag(span, e.to_string())),
            Ok(r) => Ok(ImportHead::Dep(graph.node_of(&r.pkg.spec))),
        },
        Ok(_) => match ModuleEdges::resolve(module_path, spec_text) {
            Err(why) => {
                let stem = ModuleEdges::resolve(module_path, spec_text).unwrap_or_default();
                let msg = format!("`{}` — {}", spec_text, refusal_msg(spec_text, &stem, why));
                Err(files.diag(span, msg))
            }
            Ok(stem) => match modules.row_of_stem(&stem) {
                Some(id) => Ok(ImportHead::Own(id)),
                None => {
                    let msg = format!(
                        "`{}` — {}",
                        spec_text,
                        refusal_msg(spec_text, &stem, SpecRefused::Missing)
                    );
                    Err(files.diag(span, msg))
                }
            },
        },
        // a malformed spelling: the grammar refused it at the literal
        // (P8) and the panel carries the diag — the site resolves nowhere
        Err(_) => Err(Diag::new(Span::new(0, 0), String::new())),
    }
}

/// The node's import leaves, indexed once — read from its own loaded
/// trees and each dependency's compiled data (surfaces and decls).
pub(super) fn resolve_node(
    table: &PackageTable,
    graph: &ProgramGraph<'_>,
    node_idx: usize,
    label: &str,
) -> Result<ImportIndex, Vec<Diag>> {
    let node = graph.collected_at(node_idx).expect("collected node");
    let spec = &node.pkg.spec;
    let pkg = node.pkg;
    let files = &pkg.files;
    let modules = &pkg.modules;
    let mut ok = true;
    let mut rows: Vec<ImportLeaf> = Vec::new();
    let mut diags: Vec<Diag> = Vec::new();
    let mut cycle_reported: std::collections::BTreeSet<String> = std::collections::BTreeSet::new();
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
            let spec_text = d.spec.text.clone();
            let span = InFile::new(m, ItemRef::Import(ih).span(ast));
            let text_of = |n: Name| -> String { files.text(InFile::new(m, n.span)).to_string() };
            let head = resolve_import_head(
                table,
                graph,
                graph.entry_root(),
                spec,
                &module_path,
                &spec_text,
                span,
                files,
                modules,
            );
            match head {
                Err(diag) => {
                    if !diag.msg.is_empty() {
                        diags.push(diag);
                    }
                    ok = false;
                }
                Ok(ImportHead::Own(target)) => {
                    let target_file = modules.module_path(target).to_string();
                    let mut bad: Vec<Diag> = Vec::new();
                    match &d.clause {
                        ImportClause::Namespace(n) => {
                            rows.push(ImportLeaf {
                                node: InFile::new(m, ih),
                                index: 0,
                                file: m,
                                span,
                                kind: LeafKind::Namespace,
                                target: ImportTarget::OwnNamespace {
                                    target,
                                    alias: n.ident,
                                },
                                gated: None,
                            });
                        }
                        ImportClause::Named(clause) => {
                            for (i, n) in clause.iter().enumerate() {
                                let local = n.alias.unwrap_or(n.name);
                                let text = text_of(local);
                                let leaf_text = text_of(n.name);
                                let mut leaf = ImportLeaf {
                                    node: InFile::new(m, ih),
                                    index: i as u32,
                                    file: m,
                                    span,
                                    kind: LeafKind::Decl,
                                    target: ImportTarget::Own {
                                        target,
                                        decl: None,
                                        alias: local.ident,
                                    },
                                    gated: None,
                                };
                                match pkg.decl_named(target, n.name.ident) {
                                    None => {
                                        let home = pkg
                                            .modules_declaring(n.name.ident)
                                            .find(|&declared| declared != target)
                                            .map(|declared| {
                                                modules.module_path(declared).to_string()
                                            });
                                        let hint = match home {
                                            Some(h) => format!(" (declared in `{h}`)"),
                                            None => String::new(),
                                        };
                                        bad.push(files.diag(
                                            span,
                                            format!(
                                                "`{target_file}` has no `{text}` — unknown import{hint}"
                                            ),
                                        ));
                                    }
                                    Some(decl)
                                        if !modules.vis_crosses(
                                            m,
                                            target,
                                            item_vis(decl.value, files.ast(decl.file)),
                                        ) =>
                                    {
                                        bad.push(files.diag(
                                            span,
                                            format!(
                                                "`{text}` is not exported by `{target_file}` — mark it `export(pkg)` there"
                                            ),
                                        ));
                                    }
                                    Some(decl) if matches!(decl.value, ItemRef::Import(_)) => {
                                        match modules.reexport_edge(target, &text) {
                                            ReexportEdge::Declaring(target2) => {
                                                let node_id = pkg
                                                    .decl_named(target2, n.name.ident)
                                                    .map(|dd| NodeId {
                                                        kind: dd.value.any().kind,
                                                        idx: dd.value.any().idx,
                                                    });
                                                leaf.target = ImportTarget::Own {
                                                    target: target2,
                                                    decl: node_id,
                                                    alias: local.ident,
                                                };
                                                rows.push(leaf);
                                            }
                                            ReexportEdge::Foreign(dep_name) => {
                                                match foreign_target_dep(
                                                    table,
                                                    graph,
                                                    spec,
                                                    graph.entry_root(),
                                                    &dep_name,
                                                    &leaf_text,
                                                    local.ident,
                                                ) {
                                                    Ok((target, kind)) => {
                                                        leaf.target = target;
                                                        leaf.kind = kind;
                                                        rows.push(leaf);
                                                    }
                                                    Err(ForeignTargetErr::Missing) => {
                                                        bad.push(files.diag(
                                                            span,
                                                            format!(
                                                                "`{text}` re-exports the dependency `{dep_name}` — declare it in rut.jsonc to import through this edge"
                                                            ),
                                                        ));
                                                    }
                                                    Err(ForeignTargetErr::NotExported) => {
                                                        bad.push(files.diag(
                                                            span,
                                                            format!(
                                                                "`{text}` is not exported by `{dep_name}` — mark it `export` there"
                                                            ),
                                                        ));
                                                    }
                                                    Err(ForeignTargetErr::ConstNotCrossable) => {
                                                        bad.push(files.diag(
                                                            span,
                                                            format!(
                                                                "`{text}` is a module const — a module const does not cross packages; it binds only inside its own package"
                                                            ),
                                                        ));
                                                    }
                                                }
                                            }
                                            ReexportEdge::Cycle(chain) => {
                                                let chain_keys: Vec<String> = chain
                                                    .iter()
                                                    .map(|k| modules.name(*k))
                                                    .collect();
                                                let spelling = cycle_spelling(&chain_keys);
                                                if cycle_reported.insert(spelling) {
                                                    let through = chain_keys
                                                        .iter()
                                                        .map(|k| format!("`{k}`"))
                                                        .collect::<Vec<_>>()
                                                        .join(" -> ");
                                                    bad.push(files.diag(
                                                        span,
                                                        format!(
                                                            "cyclic re-export — `{text}` re-exports itself through {through}"
                                                        ),
                                                    ));
                                                }
                                            }
                                        }
                                    }
                                    Some(decl) => {
                                        leaf.target = ImportTarget::Own {
                                            target,
                                            decl: Some(NodeId {
                                                kind: decl.value.any().kind,
                                                idx: decl.value.any().idx,
                                            }),
                                            alias: local.ident,
                                        };
                                        rows.push(leaf);
                                    }
                                }
                            }
                        }
                    }
                    if !bad.is_empty() {
                        diags.extend(bad);
                        ok = false;
                    }
                }
                Ok(ImportHead::Dep(dep_idx)) => {
                    let dep_pkg = graph.pkg_at(dep_idx).expect("a node's package");
                    let Some(dep_data) = graph.data_at(dep_idx) else {
                        ok = false;
                        continue;
                    };
                    let is_prelude = table.prelude().is_some_and(|p| p.spec == dep_pkg.spec);
                    let mut bad: Vec<Diag> = Vec::new();
                    match &d.clause {
                        ImportClause::Namespace(n) => {
                            rows.push(ImportLeaf {
                                node: InFile::new(m, ih),
                                index: 0,
                                file: m,
                                span,
                                kind: LeafKind::Namespace,
                                target: ImportTarget::Dep {
                                    pkg: dep_pkg.spec.clone(),
                                    graph_node: dep_idx,
                                    module: ModuleId(0),
                                    decl: None,
                                    namespace: true,
                                    alias: n.ident,
                                },
                                gated: None,
                            });
                        }
                        ImportClause::Named(clause) => {
                            for (i, n) in clause.iter().enumerate() {
                                let local = n.alias.unwrap_or(n.name);
                                let text = text_of(local);
                                let row = dep_data
                                    .surface(ModuleId(0))
                                    .iter()
                                    .find(|e| e.name.text.as_ref() == text_of(n.name));
                                let leaf_gated = row.and_then(|r| r.gated.clone());
                                let mut leaf = ImportLeaf {
                                    node: InFile::new(m, ih),
                                    index: i as u32,
                                    file: m,
                                    span,
                                    kind: LeafKind::Decl,
                                    target: ImportTarget::Dep {
                                        pkg: dep_pkg.spec.clone(),
                                        graph_node: dep_idx,
                                        module: ModuleId(0),
                                        decl: None,
                                        namespace: true,
                                        alias: local.ident,
                                    },
                                    gated: leaf_gated,
                                };
                                match row {
                                    None => {
                                        if is_prelude {
                                            bad.push(files.diag(
                                                span,
                                                format!("`{text}` is not exported by `builtin`"),
                                            ));
                                        } else if let Some(decl) =
                                            dep_data.decls.iter().find(|de| {
                                                de.name.text.as_ref() == text_of(n.name)
                                                    && de.key.module != ModuleId(0)
                                            })
                                        {
                                            let file = dep_data.module_path(decl.key.module);
                                            bad.push(files.diag(span, format!(
                                                "`{text}` is not exported by `{spec_text}` — it is declared in `{spec_text}`'s `{file}` but `{spec_text}`'s `index.rut` does not re-export it"
                                            )));
                                        } else if let Some(decl) =
                                            dep_data.decls.iter().find(|de| {
                                                de.name.text.as_ref() == text_of(n.name)
                                                    && de.key.module == ModuleId(0)
                                            })
                                        {
                                            bad.push(files.diag(span, format!(
                                                "`{text}` is not exported by `{spec_text}` — mark it `export` there"
                                            )));
                                            let _ = decl;
                                        } else {
                                            bad.push(files.diag(
                                                span,
                                                format!(
                                                    "`{spec_text}` has no `{text}` — unknown import"
                                                ),
                                            ));
                                        }
                                    }
                                    Some(row) if row.vis != Vis::Pub => {
                                        bad.push(files.diag(span, format!(
                                            "`{text}` is not exported by `{spec_text}` — mark it `export` there"
                                        )));
                                    }
                                    Some(row) => match &row.target {
                                        crate::keyed::ExportTarget::Namespace(mref) => {
                                            let node = graph.node_of(&mref.pkg);
                                            leaf.kind = LeafKind::Namespace;
                                            leaf.target = ImportTarget::Dep {
                                                pkg: mref.pkg.clone(),
                                                graph_node: node,
                                                module: mref.module,
                                                decl: None,
                                                namespace: true,
                                                alias: local.ident,
                                            };
                                            rows.push(leaf);
                                        }
                                        crate::keyed::ExportTarget::Decl(key) => {
                                            let node = graph.node_of(&key.pkg);
                                            let Some(target_data) = graph.data_at(node) else {
                                                ok = false;
                                                continue;
                                            };
                                            let Some(entry) = target_data.decl(key) else {
                                                bad.push(files.diag(span, format!(
                                                    "`{text}` is not exported by `{spec_text}` — mark it `export` there"
                                                )));
                                                continue;
                                            };
                                            if let crate::keyed::DeclSpec::Const { ty, value } =
                                                &entry.kind
                                            {
                                                if !crate::keyed::const_crossable(ty, value) {
                                                    bad.push(files.diag(span, format!(
                                                        "`{text}` is a module const — a module const does not cross packages; it binds only inside its own package"
                                                    )));
                                                    continue;
                                                }
                                                leaf.kind = LeafKind::Const;
                                            }
                                            leaf.target = ImportTarget::Dep {
                                                pkg: key.pkg.clone(),
                                                graph_node: node,
                                                module: key.module,
                                                decl: Some(key.node),
                                                namespace: false,
                                                alias: local.ident,
                                            };
                                            rows.push(leaf);
                                        }
                                    },
                                }
                            }
                        }
                    }
                    if !bad.is_empty() {
                        diags.extend(bad);
                        ok = false;
                    }
                }
            }
        }
    }
    if !ok {
        return Err(super::walk::label_diags(diags, label));
    }
    Ok(ImportIndex::new(rows))
}

/// The compile's program-check half: every loaded node's import
/// specifiers that resolve nowhere, in graph order — the head check
/// the one-shot `Compiler::compile` runs beside the graph gate.
/// Labeled by the caller with the consumer's label and importing
/// module name.
pub(crate) fn import_head_diags(
    table: &PackageTable,
    graph: &ProgramGraph<'_>,
) -> Vec<(Spec, Diag)> {
    let mut out = Vec::new();
    for node in graph.nodes() {
        let pkg: &Pkg = node.pkg;
        let files = &pkg.files;
        let modules = &pkg.modules;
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
                let span = InFile::new(m, ItemRef::Import(ih).span(ast));
                if let Err(diag) = resolve_import_head(
                    table,
                    graph,
                    graph.entry_root(),
                    &pkg.spec,
                    &module_path,
                    &d.spec.text,
                    span,
                    files,
                    modules,
                ) {
                    if !diag.msg.is_empty() {
                        out.push((pkg.spec.clone(), diag));
                    }
                }
            }
        }
    }
    out
}

enum ForeignTargetErr {
    Missing,
    NotExported,
    ConstNotCrossable,
}

fn foreign_target_dep(
    table: &PackageTable,
    graph: &ProgramGraph<'_>,
    owner: &Spec,
    root: &Spec,
    dep_name: &str,
    leaf: &str,
    alias: IdentId,
) -> Result<(ImportTarget, LeafKind), ForeignTargetErr> {
    let r = table
        .resolve_dep(owner, dep_name, root)
        .map_err(|_| ForeignTargetErr::Missing)?;
    let dep_spec = r.pkg.spec.clone();
    let node = graph.node_of(&dep_spec);
    let data = graph.data_at(node).ok_or(ForeignTargetErr::Missing)?;
    let row = data
        .surface(ModuleId(0))
        .iter()
        .find(|e| e.name.text.as_ref() == leaf)
        .ok_or(ForeignTargetErr::NotExported)?;
    if row.vis != Vis::Pub {
        return Err(ForeignTargetErr::NotExported);
    }
    match &row.target {
        crate::keyed::ExportTarget::Namespace(mref) => {
            let target_node = graph.node_of(&mref.pkg);
            Ok((
                ImportTarget::Dep {
                    pkg: mref.pkg.clone(),
                    graph_node: target_node,
                    module: mref.module,
                    decl: None,
                    namespace: true,
                    alias,
                },
                LeafKind::Namespace,
            ))
        }
        crate::keyed::ExportTarget::Decl(key) => {
            let target_node = graph.node_of(&key.pkg);
            let target_data = graph
                .data_at(target_node)
                .ok_or(ForeignTargetErr::NotExported)?;
            let entry = target_data.decl(key).ok_or(ForeignTargetErr::NotExported)?;
            let kind = match &entry.kind {
                crate::keyed::DeclSpec::Const { ty, value } => {
                    if crate::keyed::const_crossable(ty, value) {
                        LeafKind::Const
                    } else {
                        return Err(ForeignTargetErr::ConstNotCrossable);
                    }
                }
                _ => LeafKind::Decl,
            };
            Ok((
                ImportTarget::Dep {
                    pkg: key.pkg.clone(),
                    graph_node: target_node,
                    module: key.module,
                    decl: Some(key.node),
                    namespace: false,
                    alias,
                },
                kind,
            ))
        }
    }
}

/// an item's declared visibility, off its own node.
fn item_vis(it: ItemRef, ast: &rut_ast::Ast) -> Vis {
    match it {
        ItemRef::Import(h) => h.get(ast).vis(),
        ItemRef::Alias(h) => h.get(ast).vis(),
        ItemRef::ModuleConst(h) => h.get(ast).vis(),
        ItemRef::Enum(h) => h.get(ast).vis(),
        ItemRef::Struct(h) => h.get(ast).vis(),
        ItemRef::Interface(h) => h.get(ast).vis(),
        ItemRef::Fn(h) => h.get(ast).vis(),
        _ => Vis::Self_,
    }
}

fn cycle_spelling(chain: &[String]) -> String {
    let body = &chain[..chain.len().saturating_sub(1)];
    let Some(start) = body
        .iter()
        .enumerate()
        .min_by(|(_, a), (_, b)| a.as_str().cmp(b.as_str()))
        .map(|(i, _)| i)
    else {
        return chain.join(" -> ");
    };
    let mut rotated: Vec<&str> = body[start..].iter().map(String::as_str).collect();
    rotated.extend(body[..start].iter().map(String::as_str));
    let first = rotated[0];
    rotated.push(first);
    rotated.join(" -> ")
}
