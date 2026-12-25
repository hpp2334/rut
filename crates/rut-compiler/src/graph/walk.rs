//! The graph walk itself: [`GraphWalk`] compiles every package in the
//! program's packages, each over the ONE table and the ONE sink the
//! walk owns, and keeps the one structure — the collected
//! [`ProgramGraph`] — as its state.

use rut_ast::lexer::diag::Diag;
use rut_ast::{Ast, ImportClause, ItemRef, Vis};
use rut_ir::{IdentId, Interner};
use std::collections::{BTreeMap, BTreeSet, HashSet};

use super::emit::Emitter;
use super::imports::{DepDecl, ImportIndex, ImportLeaf, ImportTarget, LeafKind};
use super::program::{CollectedPkg, Head, ProgramGraph};
use crate::filed::InFile;
use crate::identity::Spec;
use crate::module_tree::{ModuleId, ModuleTree, ReexportEdge};
use crate::pkg::sink::ProgramBuild;
use crate::pkg::state::Types;
use crate::session::files::{ModuleFileSpan, PkgFiles};
use crate::session::PackageTable;

/// The walk's own state while it compiles — private fields (the
/// stage-capsule law). It owns the collected graph and is the `Emitter`
/// every package compile is handed.
pub(super) struct GraphWalk<'a> {
    graph: ProgramGraph<'a>,
    diags: Vec<Diag>,
}

impl<'a> GraphWalk<'a> {
    /// Collect the program, gate it, then compile the nodes in order
    /// over the ONE table and the ONE sink; answer the finished
    /// program as the walk left it.
    pub(super) fn run(
        table: &'a PackageTable,
        root: &Spec,
        names: &mut Interner,
    ) -> super::GraphOutput {
        let roots = [root.clone()];
        let graph = match ProgramGraph::collect(table, &roots) {
            Ok(graph) => graph,
            Err(diags) => {
                return super::GraphOutput {
                    diags,
                    program: None,
                }
            }
        };
        let mut walk = GraphWalk {
            graph,
            diags: Vec::new(),
        };
        if walk.gate(table).is_err() {
            return super::GraphOutput {
                diags: walk.diags,
                program: None,
            };
        }
        let GraphWalk { graph, diags } = walk;
        let mut emitter = Emitter::new(graph, diags, table);
        // the ONE table and the ONE sink — created once by the walk,
        // lent to every package compile and every emission, moved onto
        // the Program at the end (L1)
        let mut types = Types::new();
        let mut program = ProgramBuild::new();
        emitter.compile_all(root, names, &mut types, &mut program);
        emitter.finish(root, types, program)
    }

    /// Report the whole program's shape at once: each node's parse
    /// panel, then the diagnostics its sites carry — every package in
    /// order. Nothing compiles unless the list is empty.
    fn gate(&mut self, table: &PackageTable) -> Result<(), ()> {
        for node in self.graph.nodes() {
            let label = table.label(&node.pkg.spec).into_owned();
            if !node.pkg.files.is_clean() {
                self.diags
                    .extend(label_diags(node.pkg.files.errors(), &label));
            }
            for site in &node.imports {
                if let Head::Unresolved(diag) = &site.head {
                    // a malformed spelling was refused at the literal
                    // (P8) and the panel carries it — the synthetic
                    // empty diag adds nothing
                    if !diag.msg.is_empty() {
                        self.diags.push(diag.clone());
                    }
                }
            }
        }
        if self.diags.is_empty() {
            Ok(())
        } else {
            Err(())
        }
    }
}

/// ONE DFS over a package's resolved own-package IMPORT edges
/// (`Head::Own`, `Vis::Self_` items only): module-row starts, each
/// file's edges in source order. The first import back edge wins —
/// G7 at the closing edge's specifier span; a diamond visits each
/// file once and reports nothing.
fn file_import_cycle(node: &CollectedPkg<'_>) -> Option<Diag> {
    let files = &node.pkg.files;
    let modules = &node.pkg.modules;
    let mut edges: BTreeMap<ModuleId, Vec<(ModuleId, ModuleFileSpan)>> = BTreeMap::new();
    for site in &node.imports {
        let Head::Own(target) = site.head.clone() else {
            continue;
        };
        let m = site.node.file;
        let d = site.node.value.get(files.ast(m));
        if d.vis() != Vis::Self_ {
            continue;
        }
        edges
            .entry(m)
            .or_default()
            .push((target, InFile::new(m, d.spec.span)));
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
            let file = modules.record(*target).to_string();
            return Some(files.diag(
                *span,
                format!("cyclic import: `{file}` is already being resolved"),
            ));
        }
        if let Some(diag) = import_cycle_dfs(files, modules, edges, *target, path, seen) {
            return Some(diag);
        }
    }
    path.pop();
    None
}

/// The package's import leaves, indexed once — the ONE classification
/// of an import. The own lane reads the package's own rows (G1, G2, a
/// namespace row binds the row's surface, a re-export row follows
/// `reexport_edge` to the declaring row or a dep row, G5); the dep lane
/// reads the dependency's own tree (G3, G4; a namespace row binds a
/// dep namespace).
pub(super) fn resolve_imports(
    table: &PackageTable,
    graph: &ProgramGraph<'_>,
    node: &CollectedPkg<'_>,
    root: &Spec,
    names: &Interner,
    diags: &mut Vec<Diag>,
) -> Result<ImportIndex, ()> {
    let spec = &node.pkg.spec;
    let pkg = node.pkg;
    let label = table.label(spec).into_owned();
    let files = &pkg.files;
    let modules = &pkg.modules;
    // G7's compile half: an in-memory package may carry a cyclic file
    // set (the loader never staged one). ONE DFS over the resolved
    // own-package IMPORT edges — a back edge diagnoses at its closing
    // specifier's span and the package stops; a re-export edge is not
    // this walk's business (G5 stays its own law).
    if let Some(diag) = file_import_cycle(node) {
        diags.extend(label_diags([diag], &label));
        return Err(());
    }
    let mut ok = true;
    let mut rows: Vec<ImportLeaf> = Vec::new();
    // a cycle is one fact of the re-export graph, not one per import
    // line that walks into it — the first line reports it; the set
    // keys by the walked SPELLING, so every independent cycle is
    // named once (one latch per unit would silence the second)
    let mut cycle_reported: BTreeSet<String> = BTreeSet::new();
    for site in &node.imports {
        let m = site.node.file;
        let ih = site.node.value;
        let ast = files.ast(m);
        let d = ih.get(ast);
        let spec_text = d.spec.text.clone();
        let span = InFile::new(m, ItemRef::Import(ih).span(ast));
        let text_of =
            |n: rut_ast::Name| -> String { files.text(InFile::new(m, n.span)).to_string() };
        match &site.head {
            Head::Unresolved(_) => {
                ok = false;
                continue;
            }
            Head::Own(target) => {
                // ---- the own-package lane ----
                // the specifier named a row of this package: the
                // leaves are decls of the target row, visible from
                // the importing file under the crossing predicate; a
                // namespace clause binds the row's export surface.
                let target_file = modules.record(*target);
                let mut bad: Vec<Diag> = Vec::new();
                match &d.clause {
                    ImportClause::Namespace(_) => {
                        rows.push(ImportLeaf {
                            node: InFile::new(m, ih),
                            index: 0,
                            file: m,
                            span,
                            kind: LeafKind::Namespace,
                            target: ImportTarget::Own { target: *target },
                        });
                    }
                    ImportClause::Named(clause) => {
                        for (i, n) in clause.iter().enumerate() {
                            let text = text_of(n.alias.unwrap_or(n.name));
                            let leaf = ImportLeaf {
                                node: InFile::new(m, ih),
                                index: i as u32,
                                file: m,
                                span,
                                kind: LeafKind::Decl,
                                target: ImportTarget::Own { target: *target },
                            };
                            match pkg.decl_named(*target, n.name.ident) {
                                None => {
                                    // G1: the name may still live in a
                                    // sibling file of this package —
                                    // the hint names it (first hit,
                                    // key order)
                                    let home = pkg
                                        .modules_declaring(n.name.ident)
                                        .find(|&declared| declared != *target)
                                        .map(|declared| modules.record(declared).to_string());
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
                                        *target,
                                        item_vis(decl.value, files.ast(decl.file)),
                                    ) =>
                                {
                                    // G2
                                    bad.push(files.diag(
                                        span,
                                        format!(
                                            "`{text}` is not exported by `{target_file}` — mark it `export(pkg)` there"
                                        ),
                                    ));
                                }
                                // a re-export row NAMES its target:
                                // follow the edge (the one walk) to
                                // the DECLARING row — the binding
                                // consumers then resolve it exactly as
                                // a direct leaf. A cycle refuses; an
                                // edge that leaves the package is the
                                // dep lane's (the dep's exports bind
                                // it).
                                Some(decl) if matches!(decl.value, ItemRef::Import(_)) => {
                                    match modules.reexport_edge(*target, &text) {
                                        ReexportEdge::Declaring(target2) => {
                                            rows.push(ImportLeaf {
                                                target: ImportTarget::Own { target: target2 },
                                                ..leaf
                                            });
                                        }
                                        ReexportEdge::Foreign(dep_name) => {
                                            match foreign_target(
                                                table,
                                                graph,
                                                names,
                                                spec,
                                                root,
                                                &dep_name,
                                                n.name.ident,
                                            ) {
                                                Some((kind, target)) => rows.push(ImportLeaf {
                                                    kind,
                                                    target,
                                                    ..leaf
                                                }),
                                                None => {
                                                    bad.push(files.diag(
                                                        span,
                                                        format!(
                                                            "`{text}` re-exports the dependency `{dep_name}` — declare it in rut.jsonc to import through this edge"
                                                        ),
                                                    ));
                                                }
                                            }
                                        }
                                        ReexportEdge::Cycle(chain) => {
                                            let chain_keys: Vec<String> =
                                                chain.iter().map(|k| modules.key(*k)).collect();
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
                                Some(_) => {
                                    rows.push(leaf);
                                }
                            }
                        }
                    }
                }
                if !bad.is_empty() {
                    // the import's span indexes the module-file map —
                    // attribute it like every compile diag (the
                    // renderer spells `--> file:line:col` off it)
                    diags.extend(label_diags(bad, &label));
                    ok = false;
                }
            }
            Head::Dep(dep_idx) => {
                // ---- the dep lane ----
                // the head is a loaded, declared dep: each leaf must
                // be exported by the dep's barrel — a namespace row
                // binds the dep namespace it names.
                let dep_pkg = graph.pkg_at(*dep_idx).expect("a node's package");
                let is_prelude = table.prelude().is_some_and(|p| p.spec == dep_pkg.spec);
                let dep_files = &dep_pkg.files;
                let dep_modules = &dep_pkg.modules;
                let mut bad: Vec<Diag> = Vec::new();
                match &d.clause {
                    ImportClause::Namespace(_) => {
                        // the dep's root surface, whole — nothing to
                        // validate (its barrel exists by load)
                        rows.push(ImportLeaf {
                            node: InFile::new(m, ih),
                            index: 0,
                            file: m,
                            span,
                            kind: LeafKind::Namespace,
                            target: ImportTarget::Dep {
                                node: *dep_idx,
                                module: Vec::new(),
                                decl: DepDecl::Item,
                            },
                        });
                    }
                    ImportClause::Named(clause) => {
                        for (i, n) in clause.iter().enumerate() {
                            let text = text_of(n.alias.unwrap_or(n.name));
                            let leaf = ImportLeaf {
                                node: InFile::new(m, ih),
                                index: i as u32,
                                file: m,
                                span,
                                kind: LeafKind::Decl,
                                target: ImportTarget::Dep {
                                    node: *dep_idx,
                                    module: Vec::new(),
                                    decl: DepDecl::Item,
                                },
                            };
                            match dep_pkg.decl_named(dep_modules.root(), n.name.ident) {
                                None if is_prelude => {
                                    // G3, the prelude's voice
                                    bad.push(files.diag(
                                        span,
                                        format!("`{text}` is not exported by `builtin`"),
                                    ));
                                }
                                None => {
                                    // G4: the name may live in the
                                    // dep's other files, unreached by
                                    // its barrel
                                    let home = dep_pkg
                                        .modules_declaring(n.name.ident)
                                        .find(|&declared| declared != dep_modules.root())
                                        .map(|declared| dep_modules.record(declared).to_string());
                                    match home {
                                        Some(file) => bad.push(files.diag(
                                            span,
                                            format!(
                                                "`{text}` is not exported by `{spec_text}` — it is declared in \
                                                 `{spec_text}`'s `{file}` but `{spec_text}`'s `index.rut` does not re-export it"
                                            ),
                                        )),
                                        None => bad.push(files.diag(
                                            span,
                                            format!("`{spec_text}` has no `{text}` — unknown import"),
                                        )),
                                    }
                                }
                                // a namespace re-export row of the dep:
                                // the leaf binds a NAMESPACE — the
                                // dep's exports carry the surface rows,
                                // keyed at the row's own module path
                                // (one session interner interned both
                                // spellings — the ids compare)
                                Some(decl)
                                    if matches!(decl.value, ItemRef::Import(h) if {
                                        matches!(
                                            h.get(dep_files.ast(decl.file)).clause,
                                            ImportClause::Namespace(_)
                                        )
                                    }) =>
                                {
                                    let module = dep_ns_module(*dep_idx, graph, n.name.ident)
                                        .map(|row| {
                                            row.module
                                                .iter()
                                                .filter_map(|seg| names.lookup(seg))
                                                .collect::<Vec<IdentId>>()
                                        })
                                        .unwrap_or_default();
                                    rows.push(ImportLeaf {
                                        kind: LeafKind::Namespace,
                                        target: ImportTarget::Dep {
                                            node: *dep_idx,
                                            module,
                                            decl: DepDecl::Item,
                                        },
                                        ..leaf
                                    });
                                }
                                // a re-export row of the dep: follow the
                                // dep's own edge to the DECLARING row —
                                // the leaf's walked module is the row's
                                // target key path (the binder matches the
                                // dep rows spelled there)
                                Some(decl) if matches!(decl.value, ItemRef::Import(_)) => {
                                    // a `export(pkg)` edge stays inside its
                                    // package: a foreign consumer binds nothing
                                    // and the use line names the `export` fix
                                    if item_vis(decl.value, dep_files.ast(decl.file)) != Vis::Pub {
                                        rows.push(ImportLeaf {
                                            target: ImportTarget::Dep {
                                                node: *dep_idx,
                                                module: Vec::new(),
                                                decl: DepDecl::Private,
                                            },
                                            ..leaf
                                        });
                                        continue;
                                    }
                                    match dep_modules.reexport_edge(dep_modules.root(), &text) {
                                        ReexportEdge::Declaring(at) => {
                                            let module: Vec<IdentId> = dep_modules
                                                .segments(at)
                                                .iter()
                                                .filter_map(|seg| names.lookup(seg))
                                                .collect();
                                            let decl2 = dep_pkg
                                                .decl_named(at, n.name.ident)
                                                .map(|dd| dep_decl_of(dd, dep_files))
                                                .unwrap_or(DepDecl::Item);
                                            rows.push(ImportLeaf {
                                                target: ImportTarget::Dep {
                                                    node: *dep_idx,
                                                    module,
                                                    decl: decl2,
                                                },
                                                ..leaf
                                            });
                                        }
                                        ReexportEdge::Foreign(dep_name) => {
                                            match foreign_target(
                                                table,
                                                graph,
                                                names,
                                                &dep_pkg.spec,
                                                root,
                                                &dep_name,
                                                n.name.ident,
                                            ) {
                                                // a re-exported NAMESPACE row
                                                // binds from its declaring
                                                // origin (the surface rows live
                                                // in the origin's exports); a
                                                // declaration binds from the
                                                // re-exporting dep's own copied
                                                // row (target node = `dep_idx`)
                                                Some((LeafKind::Namespace, target)) => {
                                                    rows.push(ImportLeaf {
                                                        kind: LeafKind::Namespace,
                                                        target,
                                                        ..leaf
                                                    })
                                                }
                                                Some(_) => rows.push(ImportLeaf {
                                                    target: ImportTarget::Dep {
                                                        node: *dep_idx,
                                                        module: Vec::new(),
                                                        decl: DepDecl::Item,
                                                    },
                                                    ..leaf
                                                }),
                                                None => {
                                                    bad.push(files.diag(
                                                        span,
                                                        format!(
                                                            "`{text}` re-exports the dependency `{dep_name}` — declare it in rut.jsonc to import through this edge"
                                                        ),
                                                    ));
                                                }
                                            }
                                        }
                                        ReexportEdge::Cycle(chain) => {
                                            let chain_keys: Vec<String> =
                                                chain.iter().map(|k| dep_modules.key(*k)).collect();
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
                                    // an ordinary row: the dep lane's
                                    // own classification (a gated row's
                                    // origin rides the binding)
                                    rows.push(ImportLeaf {
                                        target: ImportTarget::Dep {
                                            node: *dep_idx,
                                            module: Vec::new(),
                                            decl: dep_decl_of(decl, dep_files),
                                        },
                                        ..leaf
                                    });
                                }
                            }
                        }
                    }
                }
                if !bad.is_empty() {
                    diags.extend(label_diags(bad, &label));
                    ok = false;
                }
            }
        }
    }
    if !ok {
        return Err(());
    }
    Ok(ImportIndex::new(rows))
}

/// The dep's namespace re-export row whose name binds the leaf — read
/// off the dep's compiled exports (the namespace rows the snapshot
/// laid; the dep compiled first — topological order). `None` when the
/// dep compiled no such row: the leaf then binds at the dep's root.
fn dep_ns_module<'a, 'b>(
    dep_idx: usize,
    graph: &'b ProgramGraph<'a>,
    id: IdentId,
) -> Option<&'b rut_ir::program::ExportedNamespace> {
    let compiled = graph.compiled_at(dep_idx)?;
    compiled
        .exports
        .namespaces
        .iter()
        .find(|row| row.name == id)
}

/// The dep target a Foreign re-export row names: the dep resolved for
/// the package that OWNS the row (the own lane's own package, the dep
/// lane's imported package — the nameability law holds at the row's
/// own manifest) and its node index in the graph. `None` when that
/// package does not declare the dep — the caller diagnoses.
fn foreign_target(
    table: &PackageTable,
    graph: &ProgramGraph<'_>,
    names: &Interner,
    owner: &Spec,
    root: &Spec,
    dep_name: &str,
    leaf: IdentId,
) -> Option<(LeafKind, ImportTarget)> {
    let r = table.resolve_dep(owner, dep_name, root).ok()?;
    let dep_spec = r.pkg.spec.clone();
    let node = graph.node_of_spec(&dep_spec)?;
    // a re-exported NAMESPACE row of the target dep binds as a
    // namespace at the row's own module path (`export { reflect } from
    // "builtin"` -> builtin's `reflect` namespace row); an ordinary
    // leaf binds as a declaration
    if let Some(ns) = dep_ns_module(node, graph, leaf) {
        // a carried namespace row's surface rows live in its ORIGIN
        // package (the row names the declaring package and the target
        // module's key path there); an own row's origin is the dep itself
        let target_node = Spec::parse(ns.origin.as_ref())
            .ok()
            .and_then(|origin| graph.node_of_spec(&origin))
            .unwrap_or(node);
        let module = ns
            .module
            .iter()
            .filter_map(|seg| names.lookup(seg))
            .collect::<Vec<IdentId>>();
        return Some((
            LeafKind::Namespace,
            ImportTarget::Dep {
                node: target_node,
                module,
                decl: DepDecl::Item,
            },
        ));
    }
    Some((
        LeafKind::Decl,
        ImportTarget::Dep {
            node,
            module: Vec::new(),
            decl: DepDecl::Item,
        },
    ))
}

/// an item's declared visibility, off its own node (the modifier-node
/// law's derived accessor, dispatched over the slot)
fn item_vis(it: ItemRef, ast: &Ast) -> Vis {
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

/// what the dependency's own tree says of a leaf, off the item its
/// `Pkg::decl_named` answered — the must-bind message's arms in their
/// order (a non-exported decl the export fix, an exported async
/// function the async gap, an exported module const the module-const
/// refusal, anything else the bare law)
fn dep_decl_of(decl: InFile<ItemRef>, files: &PkgFiles) -> DepDecl {
    let ast = files.ast(decl.file);
    if item_vis(decl.value, ast) != Vis::Pub {
        return DepDecl::Private;
    }
    match decl.value {
        ItemRef::Fn(h) if h.get(ast).is_async() => DepDecl::AsyncFn,
        ItemRef::ModuleConst(_) => DepDecl::ModuleConst,
        _ => DepDecl::Item,
    }
}

/// A re-export cycle's stable spelling: the closed walk's module chain
/// rotated so its smallest name leads, then joined (`a -> b -> a`).
/// The same cycle reached from either end spells ONE identity — the
/// reported set keys on it, never on the direction the import line
/// happened to walk.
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

/// Tag a compile's diags at the unit-append boundary. A positioned diag
/// arrives keyed with its module file's KEY (born there —
/// `PkgFiles::diag`, or the map's own tagging of the parse rows); the
/// key is spelled into the user-facing file string (`diag_file`: the
/// root module file → the package's label, a child → `label/<mod path>`).
/// A diag with no key has no position to show and stays unattributed.
pub(super) fn label_diags(diags: impl IntoIterator<Item = Diag>, label: &str) -> Vec<Diag> {
    diags
        .into_iter()
        .map(|d| match d.file.clone() {
            Some(key) => d.in_file(diag_file(label, &key)),
            None => d,
        })
        .collect()
}

/// THE DIAG'S FILE STRING — its one spelling, and the key the renderer
/// looks a file's text up by: the package's label for a root file (the
/// key `""`), `label/<mod path>` for a child.
pub(crate) fn diag_file(label: &str, key: &str) -> String {
    if key.is_empty() {
        label.to_string()
    } else {
        format!("{label}/{key}")
    }
}
