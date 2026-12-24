//! The graph walk itself: [`GraphWalk`] compiles every package in the
//! program's packages, each over the ONE table and the ONE sink the
//! walk owns, and keeps the one structure — the collected
//! [`ProgramGraph`] — as its state.

use rut_ast::lexer::diag::Diag;
use rut_ast::lexer::span::Span;
use rut_ast::{Ast, ItemRef, Vis};
use rut_ir::{IdentId, Interner};
use std::collections::BTreeSet;

use super::emit::Emitter;
use super::program::{CollectedPkg, Head, ProgramGraph};
use super::uses::{DepDecl, UseIndex, UseLeaf, UseTarget};
use crate::filed::InFile;
use crate::identity::Spec;
use crate::module_tree::{ModuleId, PubMiss, ReexportEdge};
use crate::pkg::sink::ProgramBuild;
use crate::pkg::state::Types;
use crate::session::files::PkgFiles;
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
            for site in &node.uses {
                match &site.head {
                    Head::Unresolved(diag) | Head::Ambiguous(diag) => {
                        self.diags.push(diag.clone());
                    }
                    Head::Dep(_) | Head::Own(_) => {}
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

pub(super) fn resolve_uses(
    table: &PackageTable,
    graph: &ProgramGraph<'_>,
    node: &CollectedPkg<'_>,
    diags: &mut Vec<Diag>,
) -> Result<UseIndex, ()> {
    let spec = &node.pkg.spec;
    let pkg = node.pkg;
    let label = table.label(spec).into_owned();
    let files = &pkg.files;
    let modules = &pkg.modules;
    let mut ok = true;
    let mut rows: Vec<UseLeaf> = Vec::new();
    let mut heads: Vec<IdentId> = Vec::new();
    // a cycle is one fact of the re-export graph, not one per use
    // line that walks into it — the first use line reports it; the
    // set keys by the walked SPELLING, so every independent cycle
    // is named once (one latch per unit would silence the second)
    let mut cycle_reported: BTreeSet<String> = BTreeSet::new();
    for site in &node.uses {
        let m = site.node.file;
        let uh = site.node.value;
        let ast = files.ast(m);
        let un = uh.get(ast);
        let (path, names) = (&un.path, &un.names);
        let text_of =
            |n: rut_ast::Name| -> String { files.text(InFile::new(m, n.span)).to_string() };
        let span = InFile::new(m, ItemRef::Use(uh).span(ast));
        let head_text = text_of(path[0]);
        // the item's head joins the index — the item-level fact
        // the set of packages this unit's `use` statements name
        // reads off (a names-empty item has no leaf, and its
        // head still names a package)
        heads.push(path[0].ident);
        match &site.head {
            Head::Unresolved(_) | Head::Ambiguous(_) => {
                ok = false;
                continue;
            }
            Head::Own(target) => {
                // ---- the own-package lane ----
                // the interior segments walk child mods (`ModuleTree::walk` —
                // the compiler's own qualified walk; edges are
                // intra-package namespaces, the LEAF visibility-gates)
                let start = *target;
                let seg_texts: Vec<String> = path[1..].iter().map(|seg| text_of(*seg)).collect();
                let segs_txt: Vec<&str> = seg_texts.iter().map(String::as_str).collect();
                let at = match modules.walk(start, &segs_txt) {
                    Ok(at) => at,
                    Err((i, cur)) => {
                        // attributed like every compile diag: the
                        // arrow names the use line
                        let cur_label = if cur == ModuleId::ROOT {
                            head_text.clone()
                        } else {
                            modules.key(cur)
                        };
                        diags.extend(label_diags(
                            vec![files.diag(
                                span,
                                format!(
                                    "`{}` is not a module under `{}` — only `mod` children \
                                     extend a qualified path",
                                    segs_txt[i], cur_label,
                                ),
                            )],
                            &label,
                        ));
                        ok = false;
                        continue;
                    }
                };
                // the leaves: decls of the walked module, visible from
                // the importing file under the crossing predicate. The
                // texts spell the fix: a miss reads the walked module
                // the way the use spelled it (plus where the name does
                // live, when it lives in this package); a visibility
                // refusal names the importing file and the declaring
                // file's recorded path; a module name names the walk.
                let walked_name = |at: ModuleId| -> String {
                    if at == ModuleId::ROOT {
                        table.label(spec).into_owned()
                    } else {
                        modules.key(at).replace('/', "::")
                    }
                };
                let mut bad: Vec<Diag> = Vec::new();
                for (i, n) in names.iter().enumerate() {
                    let text = text_of(*n);
                    let leaf = UseLeaf {
                        node: InFile::new(m, uh),
                        index: i as u32,
                        file: m,
                        span,
                        // the target fills per arm below
                        target: UseTarget::Own { target: at },
                    };
                    match pkg.decl_named(at, n.ident) {
                        None => {
                            // the name may still live in a sibling
                            // module of this package — the hint
                            // names it (first hit, mod-path order)
                            let home = pkg
                                .modules_declaring(n.ident)
                                .find(|&declared| declared != at)
                                .map(walked_name);
                            let hint = match home {
                                Some(h) => format!(" (declared in module `{h}`)"),
                                None => String::new(),
                            };
                            bad.push(files.diag(
                                span,
                                format!(
                                    "`{}` has no `{text}` — unknown import{hint}",
                                    walked_name(at),
                                ),
                            ));
                        }
                        Some(decl) if matches!(decl.value, ItemRef::ModDecl(_)) => {
                            let mut fix = String::new();
                            for seg in path {
                                fix.push_str(&text_of(*seg));
                                fix.push_str("::");
                            }
                            bad.push(files.diag(
                                span,
                                format!(
                                    "`{text}` is a module of this package — a module is not \
                                     imported; walk it: `use {fix}{text}::{{ .. }}`"
                                ),
                            ));
                        }
                        Some(decl)
                            if !modules.vis_crosses(
                                m,
                                at,
                                item_vis(decl.value, files.ast(decl.file)),
                            ) =>
                        {
                            bad.push(files.diag(
                                span,
                                format!(
                                    "`{text}` is not visible from `{}` — mark it `pub` \
                                     (or `pub(pkg)`) in `{}`",
                                    modules.display(m),
                                    modules.display(at),
                                ),
                            ));
                        }
                        // a re-export row NAMES its target: follow
                        // the edge (law 5's one walk) to the
                        // DECLARING module — the six binding
                        // consumers then resolve it exactly as a
                        // direct leaf. A cycle refuses; an edge
                        // that leaves the package is the exports'
                        // (law 3: the dep's exports bind it).
                        Some(decl) if matches!(decl.value, ItemRef::Use(_)) => {
                            match modules.reexport_edge(at, &text) {
                                ReexportEdge::Declaring(target) => {
                                    rows.push(UseLeaf {
                                        target: UseTarget::Own { target },
                                        ..leaf
                                    });
                                }
                                ReexportEdge::Foreign(_) => {
                                    // the row's full path is the target's
                                    // exporting spelling: its head is the
                                    // dependency, its interior the walked
                                    // module, its leaf the name — the
                                    // exports lane binds it; `via` is the
                                    // re-exporting module (the head's
                                    // spelling lives in its file)
                                    let ItemRef::Use(rh) = decl.value else {
                                        unreachable!("the arm matched a use row");
                                    };
                                    let d = rh.get(files.ast(decl.file));
                                    let mut hand: Vec<IdentId> =
                                        d.path.iter().map(|seg| seg.ident).collect();
                                    hand.push(n.ident);
                                    rows.push(UseLeaf {
                                        target: UseTarget::HandOff { path: hand },
                                        ..leaf
                                    });
                                }
                                ReexportEdge::Cycle(chain) => {
                                    let chain_keys: Vec<String> =
                                        chain.iter().map(|m| modules.key(*m)).collect();
                                    let spelling = cycle_spelling(&chain_keys);
                                    if cycle_reported.insert(spelling) {
                                        let through = chain_keys
                                            .iter()
                                            .map(|m| format!("`{m}`"))
                                            .collect::<Vec<_>>()
                                            .join(" -> ");
                                        bad.push(files.diag(
                                            span,
                                            format!(
                                                "cyclic `pub use` — `{text}` re-exports \
                                                 itself through {through}"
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
                if !bad.is_empty() {
                    // the use statement's span indexes the module-file
                    // map — attribute it like every compile diag (the
                    // renderer spells `--> file:line:col` off it)
                    diags.extend(label_diags(bad, &label));
                    ok = false;
                }
            }
            Head::Dep(dep_idx) => {
                // the dep lane: the head is a loaded, declared dep
                let dep_pkg = graph.pkg_at(*dep_idx).expect("a node's package");
                let dep_name = head_text;
                let is_prelude = table.prelude().is_some_and(|p| p.spec == dep_pkg.spec);
                let dep_files = &dep_pkg.files;
                if path.len() < 2 {
                    // the flat spelling — each leaf must be a decl of the
                    // dep's root module: a fn/const/type/struct row binds
                    // flat, a `mod` row binds the MODULE name (the
                    // qualified forms `math::sqrt(x)`/`math::PI` resolve
                    // through it). The gate names only what the dep never
                    // declared: visibility stays the binding's business
                    // exactly as today — a private row keeps importing, and
                    // what the exports never carried keeps failing at its
                    // use site.
                    let mut bad: Vec<Diag> = Vec::new();
                    for (i, n) in names.iter().enumerate() {
                        let text = text_of(*n);
                        match dep_pkg.decl_named(ModuleId::ROOT, n.ident) {
                            None if is_prelude => {
                                bad.push(
                                    files.diag(
                                        span,
                                        format!("`{text}` is not exported by `builtin`"),
                                    ),
                                );
                            }
                            None => bad.push(files.diag(
                                span,
                                format!("`{dep_name}` has no `{text}` — unknown import"),
                            )),
                            // a re-export row's origin is the row's own
                            // `gated` capability — the bind gate reads
                            // it at the binding, never the spelling
                            Some(decl) => {
                                rows.push(UseLeaf {
                                    target: UseTarget::Dep {
                                        module: None,
                                        decl: dep_decl_of(decl, dep_files),
                                    },
                                    node: InFile::new(m, uh),
                                    index: i as u32,
                                    file: m,
                                    span,
                                });
                            }
                        }
                    }
                    if !bad.is_empty() {
                        // the use statement's span indexes the module-file
                        // map — attribute it like every compile diag (the
                        // renderer spells `--> file:line:col` off it)
                        diags.extend(label_diags(bad, &label));
                        ok = false;
                    }
                    continue;
                }
                // the nameability gate already answered: the head
                // is the declared dep. Mod-path resolution walks
                // only declared heads.
                // walk the mod path, one `pub mod` edge per segment — the
                // shared law [`crate::ModuleTree::walk_pub`] is the one
                // home (the dep's scope tree rides in; `Err` names the
                // failing index and WHY, the walked path rebuilding from
                // the segments before it)
                let dep_modules = &dep_pkg.modules;
                let seg_texts: Vec<String> = path[1..].iter().map(|seg| text_of(*seg)).collect();
                let segs_txt: Vec<&str> = seg_texts.iter().map(String::as_str).collect();
                let at = match dep_modules.walk_pub(dep_modules.root(), &segs_txt) {
                    Ok(at) => at,
                    Err((i, miss)) => {
                        let seg_text = segs_txt[i];
                        let walked = dep_modules
                            .walk(dep_modules.root(), &segs_txt[..i])
                            .expect("the prefix before the failing edge walks");
                        match miss {
                            PubMiss::NotModule if dep_modules.is_flat() => {
                                diags.push(Diag::new(
                                    Span::new(0, 0),
                                    format!(
                                        "`{seg_text}` is not a module of `{dep_name}` — `{dep_name}` is a flat package; \
                                         its names bind flat: `use {dep_name}::{{ .. }}`"
                                    ),
                                ));
                            }
                            PubMiss::NotModule => {
                                diags.push(Diag::new(
                                    Span::new(0, 0),
                                    format!(
                                        "`{seg_text}` is not a module of `{dep_name}` — no `mod {seg_text};` under {} \
                                         (`use {dep_name}::..` walks the dep's `mod` tree)",
                                        dep_modules.display(walked),
                                    ),
                                ));
                            }
                            PubMiss::NotPub => {
                                diags.push(Diag::new(
                                    Span::new(0, 0),
                                    format!(
                                        "`{seg_text}` is not visible from outside the package (`mod`, not `pub mod`) — \
                                         spell `pub mod {seg_text};` in `{dep_name}`'s {} to widen it",
                                        dep_modules.display(walked),
                                    ),
                                ));
                            }
                        }
                        ok = false;
                        continue;
                    }
                };
                let at_key = dep_modules.key(at);
                // the leaf names: each must be a `pub` decl of the walked
                // module — every body is source, every dep's rows are
                // readable, the leaf gate always runs
                let mut verdicts: Vec<Option<String>> = Vec::new();
                for (i, n) in names.iter().enumerate() {
                    let text = text_of(*n);
                    match dep_pkg.decl_named(at, n.ident) {
                            None => verdicts.push(Some(format!(
                                "`{text}` is not declared in `{dep_name}`'s module `{at_key}` ({})",
                                dep_modules.display(at),
                            ))),
                            Some(decl)
                                if item_vis(decl.value, dep_files.ast(decl.file)) != Vis::Pub =>
                            {
                                verdicts.push(Some(format!(
                                    "`{text}` in `{dep_name}::{}` is not `pub` — only `pub` names cross packages",
                                    at_key.replace('/', "::"),
                                )))
                            }
                            // a re-export row's origin is the row's own
                            // `gated` capability — the bind gate reads it
                            // at the binding, never the spelling (same as
                            // the flat lane's)
                            Some(decl) => {
                                rows.push(UseLeaf {
                                    target: UseTarget::Dep {
                                        module: Some(at),
                                        decl: dep_decl_of(decl, dep_files),
                                    },
                                    node: InFile::new(m, uh),
                                    index: i as u32,
                                    file: m,
                                    span,
                                });
                                verdicts.push(None);
                            }
                        }
                }
                for msg in verdicts.into_iter().flatten() {
                    diags.push(Diag::new(Span::new(0, 0), msg));
                    ok = false;
                }
            }
        }
    }
    if !ok {
        return Err(());
    }
    Ok(UseIndex::new(rows, heads))
}

/// an item's declared visibility, off its own node (the modifier-node
/// law's derived accessor, dispatched over the slot)
fn item_vis(it: ItemRef, ast: &Ast) -> Vis {
    match it {
        ItemRef::ModDecl(h) => h.get(ast).vis(),
        ItemRef::Use(h) => h.get(ast).vis(),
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
/// `Pkg::decl_named` answered — the must-bind message's four arms in
/// their order (a non-`pub` decl the `pub` fix, a `pub async fn` the
/// async gap, a `pub` module const the module-const refusal, anything
/// else the bare law), beside the module lane's fact: a `mod` row — any
/// vis — is the module lane's, read before any message
fn dep_decl_of(decl: InFile<ItemRef>, files: &PkgFiles) -> DepDecl {
    let ast = files.ast(decl.file);
    if matches!(decl.value, ItemRef::ModDecl(_)) {
        return DepDecl::Module;
    }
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
/// reported set keys on it, never on the direction the use line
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
