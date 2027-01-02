//! The import index: every import leaf of one package, resolved to
//! what it denotes. Package-owned import resolution through
//! `ImportHeads` (the head check) and `ImportResolver` (one package's
//! leaves against its own trees and its dependencies' compiled data) —
//! called by `Compile::compile` and the walk's program check, not a
//! graph stage. Every later stage walks the same rows.

use std::collections::BTreeSet;

use rut_ast::lexer::diag::Diag;
use rut_ast::lexer::span::Span;
use rut_ast::parser::{spec_kind, SpecKind};
use rut_ast::IdentId;
use rut_ast::{Handle, ImportClause, ImportNode, ItemRef, Name, Vis};

use crate::filed::InFile;
use crate::graph::CompiledDeps;
use crate::key::Spec;
use crate::keyed::NodeId;
use crate::mods::{refusal_msg, ModuleEdges, SpecRefused};
use crate::module_tree::{ModuleId, ReexportEdge};
use crate::session::files::{ModuleFileSpan, PkgFiles};
use crate::session::{PackageTable, Pkg};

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
    Const,
}

#[derive(Clone)]
pub(crate) enum ImportTarget {
    Own {
        target: ModuleId,
        decl: NodeId,
        alias: IdentId,
    },
    OwnNamespace {
        target: ModuleId,
        alias: IdentId,
    },
    Dep {
        pkg: Spec,
        module: ModuleId,
        decl: Option<NodeId>,
        namespace: bool,
        alias: IdentId,
    },
}

impl ImportLeaf {
    pub(crate) fn name(&self, files: &PkgFiles<'_>) -> Name {
        let d = self.node.get(files);
        d.local_names()
            .nth(self.index as usize)
            .expect("the leaf's index is in range")
    }

    pub(crate) fn text<'a>(&self, files: &'a PkgFiles<'_>) -> &'a str {
        files.text(InFile::new(self.file, self.name(files).span))
    }

    pub(crate) fn is_reexport(&self, files: &PkgFiles<'_>) -> bool {
        self.node.get(files).vis() != rut_ast::Vis::Self_
    }

    /// A namespace leaf binds a module's export surface — an own
    /// namespace row (star clause or by name) or a dep row through its
    /// barrel. The target alone says it: one fact, one home.
    pub(crate) fn is_namespace(&self) -> bool {
        matches!(
            &self.target,
            ImportTarget::OwnNamespace { .. }
                | ImportTarget::Dep {
                    namespace: true,
                    ..
                }
        )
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

    pub(crate) fn source_leaves(&self) -> impl Iterator<Item = &ImportLeaf> {
        self.rows.iter()
    }

    /// THE per-file binding door: what this file's `import` bound under
    /// `name`. Every per-file import question reads it — no lane scans
    /// `source_leaves()` for a leaf by file and name again.
    pub(crate) fn leaf_in(
        &self,
        files: &PkgFiles<'_>,
        file: ModuleId,
        name: IdentId,
    ) -> Option<&ImportLeaf> {
        self.rows
            .iter()
            .find(|b| b.file == file && b.name(files).ident == name)
    }

    pub(crate) fn bindings(&self) -> impl Iterator<Item = &ImportLeaf> {
        self.rows
            .iter()
            .filter(|b| matches!(b.target, ImportTarget::Dep { .. }))
    }

    pub(crate) fn own_namespace_target(
        &self,
        files: &PkgFiles<'_>,
        file: ModuleId,
        name: IdentId,
    ) -> Option<ModuleId> {
        self.leaf_in(files, file, name)
            .filter(|b| b.is_namespace())
            .and_then(|b| match &b.target {
                ImportTarget::OwnNamespace { target, .. } => Some(*target),
                _ => None,
            })
    }
}

enum ImportHead {
    Own(ModuleId),
    Dep(Spec),
}

/// One package's import heads: classify every specifier as an
/// own-package module row or a dependency key, scanning one package's
/// files/items for its diagnostics.
pub(crate) struct ImportHeads<'a> {
    pkg: &'a Pkg<'a>,
    table: &'a PackageTable<'a>,
    entry_root: &'a Spec,
}

impl<'a> ImportHeads<'a> {
    /// The program-check half: every import specifier of `pkg` that
    /// resolves nowhere, in file/item order; labelled by the caller with
    /// the consumer's label and importing module name.
    pub(crate) fn diagnose(
        pkg: &'a Pkg<'a>,
        table: &'a PackageTable<'a>,
        entry_root: &'a Spec,
    ) -> Vec<Diag> {
        ImportHeads::new(pkg, table, entry_root).run()
    }

    fn new(pkg: &'a Pkg<'a>, table: &'a PackageTable<'a>, entry_root: &'a Spec) -> ImportHeads<'a> {
        ImportHeads {
            pkg,
            table,
            entry_root,
        }
    }

    fn run(&self) -> Vec<Diag> {
        let pkg = self.pkg;
        let files = &pkg.files;
        let modules = &pkg.modules;
        let mut out = Vec::new();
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
                if let Err(diag) = self.resolve_head(&module_path, &d.spec.text, span) {
                    if !diag.message.is_empty() {
                        out.push(diag);
                    }
                }
            }
        }
        out
    }

    /// Classify one import specifier: a bare name resolves through the
    /// manifest-dep door (the reserved name is the prelude), an
    /// own-package specifier resolves against the package's module rows.
    fn resolve_head(
        &self,
        module_path: &str,
        spec_text: &str,
        span: ModuleFileSpan,
    ) -> Result<ImportHead, Diag> {
        let files = &self.pkg.files;
        let modules = &self.pkg.modules;
        match spec_kind(spec_text) {
            Ok(SpecKind::Bare) => {
                match self
                    .table
                    .resolve_dep(&self.pkg.spec, spec_text, self.entry_root)
                {
                    Err(e) => Err(files.diag(span, e.to_string())),
                    Ok(r) => Ok(ImportHead::Dep(r.pkg.spec.clone())),
                }
            }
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
}

/// One package's import resolution: accumulates the resolved leaves and
/// diagnostics of `pkg`'s own files against its own trees and its
/// already-compiled dependency data.
pub(crate) struct ImportResolver<'a, 'g> {
    heads: ImportHeads<'a>,
    pkg: &'a Pkg<'a>,
    compiled: &'a CompiledDeps<'g>,
    rows: Vec<ImportLeaf>,
    diags: Vec<Diag>,
    cycle_reported: BTreeSet<String>,
    ok: bool,
}

impl<'a, 'g> ImportResolver<'a, 'g> {
    /// Resolve one package's import leaves once, after all of its
    /// dependencies have compiled and before the package compiles. Raw
    /// diagnostics are returned unlabelled; `Compile::compile` keys them.
    pub(crate) fn resolve(
        pkg: &'a Pkg<'a>,
        table: &'a PackageTable<'a>,
        entry_root: &'a Spec,
        compiled: &'a CompiledDeps<'g>,
    ) -> Result<ImportIndex, Vec<Diag>> {
        ImportResolver::new(pkg, table, entry_root, compiled).run()
    }

    fn new(
        pkg: &'a Pkg<'a>,
        table: &'a PackageTable<'a>,
        entry_root: &'a Spec,
        compiled: &'a CompiledDeps<'g>,
    ) -> ImportResolver<'a, 'g> {
        ImportResolver {
            heads: ImportHeads::new(pkg, table, entry_root),
            pkg,
            compiled,
            rows: Vec::new(),
            diags: Vec::new(),
            cycle_reported: BTreeSet::new(),
            ok: true,
        }
    }

    fn run(mut self) -> Result<ImportIndex, Vec<Diag>> {
        let pkg = self.pkg;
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
                let head = self.heads.resolve_head(&module_path, &d.spec.text, span);
                match head {
                    Err(diag) => {
                        if !diag.message.is_empty() {
                            self.diags.push(diag);
                        }
                        self.ok = false;
                    }
                    Ok(ImportHead::Own(target)) => {
                        self.resolve_own(m, ih, d, span, target);
                    }
                    Ok(ImportHead::Dep(dep_spec)) => {
                        self.resolve_dep(m, ih, d, span, &dep_spec);
                    }
                }
            }
        }
        if !self.ok {
            return Err(self.diags);
        }
        Ok(ImportIndex::new(self.rows))
    }

    /// Resolve one own-package import site's leaves against the package's
    /// own declarations and re-export edges.
    fn resolve_own(
        &mut self,
        m: ModuleId,
        ih: Handle<ImportNode>,
        d: &ImportNode,
        span: ModuleFileSpan,
        target: ModuleId,
    ) {
        let pkg = self.pkg;
        let files = &pkg.files;
        let modules = &pkg.modules;
        let target_file = modules.module_path(target).to_string();
        let text_of = |n: Name| -> String { files.text(InFile::new(m, n.span)).to_string() };
        // the one unknown-import refusal, spelled once: the None arm and
        // a broken re-export chain's miss share it
        let unknown_import = |span: ModuleFileSpan, id: IdentId, text: &str| -> Diag {
            let home = pkg
                .modules_declaring(id)
                .find(|&declared| declared != target)
                .map(|declared| modules.module_path(declared).to_string());
            let hint = match home {
                Some(h) => format!(" (declared in `{h}`)"),
                None => String::new(),
            };
            files.diag(
                span,
                format!("`{target_file}` has no `{text}` — unknown import{hint}"),
            )
        };
        let mut bad: Vec<Diag> = Vec::new();
        match &d.clause {
            ImportClause::Namespace(n) => {
                self.rows.push(ImportLeaf {
                    node: InFile::new(m, ih),
                    index: 0,
                    file: m,
                    span,
                    kind: LeafKind::Decl,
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
                    match pkg.decl_named(target, n.name.ident) {
                        None => {
                            bad.push(unknown_import(span, n.name.ident, &text));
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
                            // the walk reads the imported name; the binding
                            // spells the local one
                            match modules.reexport_edge(target, &leaf_text) {
                                ReexportEdge::Namespace(at) => {
                                    self.rows.push(ImportLeaf {
                                        node: InFile::new(m, ih),
                                        index: i as u32,
                                        file: m,
                                        span,
                                        kind: LeafKind::Decl,
                                        target: ImportTarget::OwnNamespace {
                                            target: at,
                                            alias: local.ident,
                                        },
                                        gated: None,
                                    });
                                }
                                ReexportEdge::Declaring { module, name } => {
                                    let walked = pkg.names.lookup(&name).expect(
                                        "a re-export row's leaf name is interned in the package table",
                                    );
                                    match pkg.decl_named(module, walked) {
                                        Some(dd) => {
                                            self.rows.push(ImportLeaf {
                                                node: InFile::new(m, ih),
                                                index: i as u32,
                                                file: m,
                                                span,
                                                kind: LeafKind::Decl,
                                                target: ImportTarget::Own {
                                                    target: module,
                                                    decl: NodeId {
                                                        kind: dd.value.any().kind,
                                                        idx: dd.value.any().idx,
                                                    },
                                                    alias: local.ident,
                                                },
                                                gated: None,
                                            });
                                        }
                                        None => {
                                            // a broken chain is diagnosed at
                                            // the hop that broke it and at the
                                            // import that reached for it —
                                            // never a leaf that binds nothing
                                            bad.push(unknown_import(span, n.name.ident, &text));
                                        }
                                    }
                                }
                                ReexportEdge::Foreign(dep_name) => {
                                    match self.foreign_target(&dep_name, &leaf_text, local.ident) {
                                        Ok((dep_target, kind)) => {
                                            self.rows.push(ImportLeaf {
                                                node: InFile::new(m, ih),
                                                index: i as u32,
                                                file: m,
                                                span,
                                                kind,
                                                target: dep_target,
                                                gated: None,
                                            });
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
                                            bad.push(
                                                files.diag(span, const_not_crossable_msg(&text)),
                                            );
                                        }
                                    }
                                }
                                ReexportEdge::Cycle(chain) => {
                                    let chain_keys: Vec<String> =
                                        chain.iter().map(|k| modules.name(*k)).collect();
                                    let spelling = cycle_spelling(&chain_keys);
                                    if self.cycle_reported.insert(spelling) {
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
                            self.rows.push(ImportLeaf {
                                node: InFile::new(m, ih),
                                index: i as u32,
                                file: m,
                                span,
                                kind: LeafKind::Decl,
                                target: ImportTarget::Own {
                                    target,
                                    decl: NodeId {
                                        kind: decl.value.any().kind,
                                        idx: decl.value.any().idx,
                                    },
                                    alias: local.ident,
                                },
                                gated: None,
                            });
                        }
                    }
                }
            }
        }
        if !bad.is_empty() {
            self.diags.extend(bad);
            self.ok = false;
        }
    }

    /// Resolve one dependency import site's leaves against the
    /// dependency's compiled surface and declaration rows.
    fn resolve_dep(
        &mut self,
        m: ModuleId,
        ih: Handle<ImportNode>,
        d: &ImportNode,
        span: ModuleFileSpan,
        dep_spec: &Spec,
    ) {
        let pkg = self.pkg;
        let files = &pkg.files;
        let compiled = self.compiled;
        let text_of = |n: Name| -> String { files.text(InFile::new(m, n.span)).to_string() };
        let Some(dep_data) = compiled.data(dep_spec) else {
            self.ok = false;
            return;
        };
        let is_prelude = self
            .heads
            .table
            .prelude()
            .is_some_and(|p| p.spec == *dep_spec);
        let spec_text = &d.spec.text;
        let mut bad: Vec<Diag> = Vec::new();
        match &d.clause {
            ImportClause::Namespace(n) => {
                self.rows.push(ImportLeaf {
                    node: InFile::new(m, ih),
                    index: 0,
                    file: m,
                    span,
                    kind: LeafKind::Decl,
                    target: ImportTarget::Dep {
                        pkg: dep_spec.clone(),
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
                            pkg: dep_spec.clone(),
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
                                bad.push(
                                    files.diag(
                                        span,
                                        format!("`{text}` is not exported by `builtin`"),
                                    ),
                                );
                            } else if let Some(decl) = dep_data.decls.iter().find(|de| {
                                de.name.text.as_ref() == text_of(n.name)
                                    && de.key.module != ModuleId(0)
                            }) {
                                let file = dep_data.module_path(decl.key.module);
                                bad.push(files.diag(span, format!(
                                    "`{text}` is not exported by `{spec_text}` — it is declared in `{spec_text}`'s `{file}` but `{spec_text}`'s `index.rut` does not re-export it"
                                )));
                            } else if let Some(decl) = dep_data.decls.iter().find(|de| {
                                de.name.text.as_ref() == text_of(n.name)
                                    && de.key.module == ModuleId(0)
                            }) {
                                bad.push(files.diag(span, format!(
                                    "`{text}` is not exported by `{spec_text}` — mark it `export` there"
                                )));
                                let _ = decl;
                            } else {
                                bad.push(files.diag(
                                    span,
                                    format!("`{spec_text}` has no `{text}` — unknown import"),
                                ));
                            }
                        }
                        Some(row) if row.vis != Vis::Pub => {
                            bad.push(files.diag(
                                span,
                                format!(
                                "`{text}` is not exported by `{spec_text}` — mark it `export` there"
                            ),
                            ));
                        }
                        Some(row) => match &row.target {
                            crate::keyed::ExportTarget::Namespace(mref) => {
                                leaf.target = ImportTarget::Dep {
                                    pkg: mref.pkg.clone(),
                                    module: mref.module,
                                    decl: None,
                                    namespace: true,
                                    alias: local.ident,
                                };
                                self.rows.push(leaf);
                            }
                            crate::keyed::ExportTarget::Decl(key) => {
                                let Some(target_data) = compiled.data(&key.pkg) else {
                                    self.ok = false;
                                    continue;
                                };
                                let Some(entry) = target_data.decl(key) else {
                                    bad.push(files.diag(span, format!(
                                        "`{text}` is not exported by `{spec_text}` — mark it `export` there"
                                    )));
                                    continue;
                                };
                                if let crate::keyed::DeclSpec::Const { ty, value } = &entry.kind {
                                    if !crate::keyed::const_crossable(ty, value) {
                                        bad.push(files.diag(span, const_not_crossable_msg(&text)));
                                        continue;
                                    }
                                    leaf.kind = LeafKind::Const;
                                }
                                leaf.target = ImportTarget::Dep {
                                    pkg: key.pkg.clone(),
                                    module: key.module,
                                    decl: Some(key.node),
                                    namespace: false,
                                    alias: local.ident,
                                };
                                self.rows.push(leaf);
                            }
                        },
                    }
                }
            }
        }
        if !bad.is_empty() {
            self.diags.extend(bad);
            self.ok = false;
        }
    }

    /// Follow one re-export edge into a dependency: find its export row
    /// in the compiled data by source spelling and name its owner `Spec`.
    fn foreign_target(
        &self,
        dep_name: &str,
        leaf: &str,
        alias: IdentId,
    ) -> Result<(ImportTarget, LeafKind), ForeignTargetErr> {
        let table = self.heads.table;
        let root = self.heads.entry_root;
        let compiled = self.compiled;
        let r = table
            .resolve_dep(&self.pkg.spec, dep_name, root)
            .map_err(|_| ForeignTargetErr::Missing)?;
        let dep_spec = r.pkg.spec.clone();
        let data = compiled.data(&dep_spec).ok_or(ForeignTargetErr::Missing)?;
        let row = data
            .surface(ModuleId(0))
            .iter()
            .find(|e| e.name.text.as_ref() == leaf)
            .ok_or(ForeignTargetErr::NotExported)?;
        if row.vis != Vis::Pub {
            return Err(ForeignTargetErr::NotExported);
        }
        match &row.target {
            crate::keyed::ExportTarget::Namespace(mref) => Ok((
                ImportTarget::Dep {
                    pkg: mref.pkg.clone(),
                    module: mref.module,
                    decl: None,
                    namespace: true,
                    alias,
                },
                LeafKind::Decl,
            )),
            crate::keyed::ExportTarget::Decl(key) => {
                let target_data = compiled
                    .data(&key.pkg)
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
}

enum ForeignTargetErr {
    Missing,
    NotExported,
    ConstNotCrossable,
}

/// The one diagnostic for a module const that does not cross packages:
/// the import leaf and the re-export edge refuse with the same sentence.
fn const_not_crossable_msg(name: &str) -> String {
    format!(
        "`{name}` is a module const — it does not cross packages; only a `float64` float module const crosses — bind it inside its own package or expose it through a function"
    )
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
