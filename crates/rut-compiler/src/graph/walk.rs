//! The graph walk itself: [`GraphWalk`] compiles every package in the
//! root's use closure, each under its own scope, and routes the
//! owner-anchored instantiation requests into the graph it hands on.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

use crate::filed::InFile;
use crate::session::files::{ModuleFileId, ModuleFiles};
use rut_ast::lexer::diag::Diag;
use rut_ast::lexer::span::Span;
use rut_ast::{ItemRef, Vis};
use rut_ir::program::Program;
use rut_ir::Interner;

use super::{Compiled, Graph, Request};
use crate::identity::Spec;
use crate::module_tree::{ModuleId, ModuleTree, PubMiss, ReexportEdge};
use crate::pkg::{BoundDep, DepDecls, LinkInputs, Seeds};
use crate::session::{DepKind, DepRef, MountTable, Pkg};

/// `validate_uses`'s ok-result: the dep heads to compile, the validated
/// own-uses triples, and the cross-package re-export bindings
/// (`(importing file, leaf, the row's full path)` — law 3 hands a
/// foreign edge to the dependency's exports lane).
struct ValidatedUses {
    dep_heads: Vec<String>,
    own_uses: Vec<(ModuleId, String, ModuleId)>,
    foreign_reexports: Vec<(ModuleId, String, Vec<String>)>,
}

/// one package's collected declaration rows and its problems, filled together
struct DepRows {
    table: BTreeMap<ModuleId, Vec<crate::mods::DeclRow>>,
    problems: Vec<String>,
}

/// Stage 1: every package in the root's use closure compiles.
pub(super) struct GraphWalk<'a> {
    // lent for the walk's life
    table: &'a MountTable,
    names: &'a mut Interner,
    // the walk's own state
    root: Spec,
    next_scope: rut_ir::ScopeId,
    visiting: HashSet<Spec>,
    /// one collection per package, both halves — the walk's memo
    decls: HashMap<Spec, DepRows>,
    // the graph under construction — it leaves through `run`
    programs: Vec<Program>,
    compiled: HashMap<Spec, Compiled>,
    inputs: HashMap<Spec, LinkInputs>,
    requests: Vec<Request>,
    diags: Vec<Diag>,
}

impl<'a> GraphWalk<'a> {
    pub(super) fn new(
        table: &'a MountTable,
        root: &Spec,
        names: &'a mut Interner,
    ) -> GraphWalk<'a> {
        GraphWalk {
            table,
            names,
            root: root.clone(),
            next_scope: 1,
            visiting: HashSet::new(),
            decls: HashMap::new(),
            programs: Vec::new(),
            compiled: HashMap::new(),
            inputs: HashMap::new(),
            requests: Vec::new(),
            diags: Vec::new(),
        }
    }

    /// Walk the root's use closure; answer the graph as the walk left it.
    pub(super) fn run(mut self) -> Graph {
        let ok = self.compiled_pkg(&self.root.clone()).is_some();
        Graph {
            programs: self.programs,
            compiled: self.compiled,
            inputs: self.inputs,
            requests: self.requests,
            diags: self.diags,
            ok,
        }
    }

    /// Compile (or mount) `spec` if needed — every module links. The
    /// bookkeeping keys on the pkg's MOUNT KEY (the canonical
    /// registration name): a bare use head bridging to an
    /// identity-keyed group and a ledger row spelling that identity
    /// converge on one unit, never two compilations of one pkg.
    fn compiled_pkg(&mut self, spec: &Spec) -> Option<Compiled> {
        let table = self.table;
        let module = match table.resolve(spec) {
            Ok(m) => m,
            Err(e) => {
                self.diags.push(Diag::new(Span::new(0, 0), e.to_string()));
                return None;
            }
        };
        let spec = module.spec.clone();
        let label = table.label(&spec).into_owned();
        if let Some(u) = self.compiled.get(&spec) {
            return Some(u.clone());
        }
        if !self.visiting.insert(spec.clone()) {
            self.diags.push(Diag::new(
                Span::new(0, 0),
                format!("cyclic use: `{label}` is already being compiled"),
            ));
            return None;
        }
        // ONE body shape, ONE compile path: every package's body is its
        // root module's source (`src/mod.rut`), host rows included —
        // the rows ride the unit's own compile (the compile law).
        let scope = self.reserve_scope(&label)?;
        self.compile_package(&spec, module, scope)
    }

    /// The declaration-gated compile — the use law at the graph (D5's
    /// compile-side half). The use-door answers the head ONCE with the
    /// typed [`DepRef`]: a declared head (the consumer's manifest names
    /// it) and the reserved head — the prelude, the virtual dep — both
    /// compile here; a mounted-but-undeclared head is D5, diagnosed in
    /// place, the unit fails; an unmounted one is `compiled_pkg`'s own
    /// resolve error (NoModule — the same resolver text either way, so
    /// the miss diagnoses exactly once).
    fn compiled_dep(&mut self, consumer: &Spec, head: &str) -> Option<Compiled> {
        let table = self.table;
        let spec = match table.resolve_use(consumer, head, &self.root) {
            Ok(r) => r.pkg.spec.clone(),
            Err(e) => {
                self.diags.push(Diag::new(Span::new(0, 0), e.to_string()));
                return None;
            }
        };
        self.compiled_pkg(&spec)
    }

    /// Allocate the next module scope — the scope-budget guard (the
    /// id law): `MAX_SCOPE` (4095) is the id pack's budget (twelve
    /// scope bits), one past the largest allocatable scope and never
    /// mounted, so the allocator refuses there. A graph that deep is a
    /// diagnostic, not a silent overrun of the pack's scope bits.
    fn reserve_scope(&mut self, label: &str) -> Option<rut_ir::ScopeId> {
        if u32::from(self.next_scope) >= rut_ir::id::MAX_SCOPE {
            self.diags.push(Diag::new(
                Span::new(0, 0),
                format!(
                    "the module graph exceeds the scope budget ({}) — `{label}` mounts past it",
                    rut_ir::id::MAX_SCOPE
                ),
            ));
            return None;
        }
        let scope = self.next_scope;
        self.next_scope += 1;
        Some(scope)
    }

    /// The compile path: resolve the package's uses, compile the unit,
    /// link it. The unit's text is the package's module-file map — the
    /// one the mount parsed; every decl's origin IS this package, so no origin
    /// map exists. `scope` was assigned by the dispatcher before the
    /// deps compiled. One body shape: every package compiles this way,
    /// host rows included (the rows ride the unit's own compile — the
    /// compile law).
    fn compile_package(
        &mut self,
        spec: &Spec,
        module: &Pkg,
        scope: rut_ir::ScopeId,
    ) -> Option<Compiled> {
        // THE MOUNTED-DOC LAW: every mounted file is a row of the
        // package's `ModuleFiles` map (the root file first, then the
        // children in mod-path order, one byte apart) — parsed ONCE,
        // at mount, into the session's table (the one-way interner law:
        // every source id resolves, and ids compare across units). A
        // decl's module is the module file its position names
        // (`ModuleFiles::key`); the layout beside it is the scope tree.
        // Nothing here joins, copies, or re-parses a file's text.
        let files = &module.files;
        let layout = &module.layout;
        let table = self.table;
        let label = table.label(spec).into_owned();
        // the package's parse panel: its files' panels in file order
        // (the map's own door)
        if !files.is_clean() {
            self.diags.extend(label_diags(files.errors(), &label));
            return None;
        }
        // phase-2 plumbing: collect the pkg's mounted module set —
        // every file (root + children) parses to its own
        // `ItemKind::Module` root, declarations gathered with the mod
        // path attached. Here the collection runs for its LOUD half: a
        // declared child with no mounted module, a mounted module
        // nothing declares, a child that fails to parse — each named,
        // never guessed around. The rows AND problems ride the shared
        // dep cache (`decl_rows_of`'s lane): a consumer's earlier use
        // validation may already have paid the parse.
        if !layout.is_flat() {
            if let Some(problems) = self.decl_rows_of(spec).map(|d| d.problems.clone()) {
                for p in problems {
                    self.diags.push(Diag::new(Span::new(0, 0), p));
                }
            }
        }
        // phase 3: the use statements validate against the DEPS' mounted
        // trees, plus the own-package lane (the intra-package import).
        // Uses are the cross-package door — each dep segment must be a
        // `pub mod` of the dep, the leaf a `pub` decl of the walked
        // module; the own lane walks the consumer's own mod tree and
        // gates its leaves under the crossing predicate. The validated
        // dep heads compile; the own bindings ride the compile.
        let ValidatedUses {
            dep_heads: uses,
            own_uses,
            foreign_reexports,
        } = self.validate_uses(spec, files, layout)?;
        // the pkg-rooted module path (`calc::math::sqrt(x)`) spells NO
        // use — the fully-qualified form is self-sufficient — so a
        // DECLARED dep that mounts a mod tree compiles beside the used
        // heads (its exports are the path's resolution input; the
        // binding stays the tree's own). Flat deps stay lazy: a path
        // can never root inside them, so an unused flat dep never
        // compiles.
        let mut uses = uses;
        let declared_trees: Vec<String> = {
            let mut names: Vec<String> = module.manifest.deps.keys().cloned().collect();
            names.sort();
            names
                .into_iter()
                .filter(|d| {
                    if uses.iter().any(|u| u == d) {
                        return false;
                    }
                    // a back-edge (a dep mid-compile up the stack —
                    // the loose hand-world tables declare both ways)
                    // has no exports to offer yet; the real worlds
                    // are DAGs and never trip this
                    match table.resolve_use(spec, d, &self.root) {
                        Ok(r) => !self.visiting.contains(&r.pkg.spec) && !r.pkg.layout.is_flat(),
                        Err(_) => false,
                    }
                })
                .collect()
        };
        for dep in declared_trees {
            // the compile's own refusals (a loud resolve error) fail the
            // unit; a tree the walk cannot build never reaches here
            self.compiled_dep(spec, &dep)?;
            uses.push(dep);
        }
        // THE VIRTUAL DEP: the prelude rides every unit but itself — the weave mints its `Future<T>`
        // with no source `use` and its `pub` names feed the not-in-scope hints; its names still bind
        // only where a `use` spelled them (the binding loops read each file's use rows).
        if let Some(prelude) = table.prelude() {
            if prelude.spec != *spec && !uses.iter().any(|u| u == prelude.spec.pkg()) {
                uses.push(prelude.spec.pkg().to_string());
            }
        }

        // every dep links; its exports bind into this unit — the
        // use-door answered each head ONCE (the typed answer rides the
        // record below), never re-resolved. Each bound record rides its
        // mount key (`origin`, the owner anchor), the spelled head (the
        // per-file binding key), and the answer itself (`kind`).
        let mut bound: Vec<BoundDep> = Vec::new();
        let mut bound_scopes = HashSet::new();
        for dep in &uses {
            let table = self.table;
            let r = match table.resolve_use(spec, dep, &self.root) {
                Ok(r) => r,
                Err(e) => {
                    self.diags.push(Diag::new(Span::new(0, 0), e.to_string()));
                    return None;
                }
            };
            let dep_spec = r.pkg.spec.clone();
            let kind = r.kind;
            let dep_unit = self.compiled_pkg(&dep_spec)?;
            if bound_scopes.insert(dep_unit.scope) {
                // the exporter's spec rides the binding
                bound.push(BoundDep {
                    scope: dep_unit.scope,
                    exports: self.programs[dep_unit.idx].exports.clone(),
                    origin: dep_spec,
                    head: dep.clone(),
                    kind,
                });
            }
        }

        // the deps' decl rows, keyed by the spelled head (the
        // validated-must-bind classification input): the use-line error
        // reads the dep's vis/kind row to name the fix — a private row
        // its `pub`, a `pub async fn` the async gap. The tables ride the
        // shared cache (validate filled them); a compiled dep's decls
        // ride its binary and classify generically.
        let mut dep_tables: Vec<DepDecls<'_>> = Vec::new();
        for h in &uses {
            let table = self.table;
            let Ok(r) = table.resolve_use(spec, h, &self.root) else {
                continue;
            };
            let dep_spec = r.pkg.spec.clone();
            let dep_layout = &r.pkg.layout;
            if let Some(t) = self.decl_rows_of(&dep_spec).map(|d| d.table.clone()) {
                dep_tables.push(DepDecls {
                    head: h.clone(),
                    tree: dep_layout,
                    rows: t,
                });
            }
        }

        // the module-file map hands straight to the compile — it IS the
        // parse (the artifact carries the tree and each module file's
        // own text). The mount answers the world; the link inputs are
        // one record.
        let inputs = LinkInputs {
            deps: bound,
            own_uses,
            foreign_uses: foreign_reexports,
        };
        let out = crate::pkg::PkgCompiler::compile(
            module,
            scope,
            self.names,
            &inputs,
            &Seeds::none(),
            &dep_tables,
        );
        for r in &out.requests {
            self.requests.push(Request {
                requester: spec.clone(),
                instantiation: r.clone(),
            });
        }
        if !out.diags.is_empty() || out.program.is_none() {
            self.diags.extend(label_diags(out.diags, &label));
            if out.program.is_none() && self.diags.is_empty() {
                self.diags.push(Diag::new(
                    Span::new(0, 0),
                    format!("module `{label}` produced no program"),
                ));
            }
            return None;
        }
        let program = out.program.unwrap();
        // the replay's own inputs, for the owner-side recompile a
        // consumer request triggers (seeds aside, the replay is
        // verbatim — the same export bindings; text, layout, and the
        // manifest's keys are the mount's, read again at the replay)
        self.inputs.insert(spec.clone(), inputs);
        let idx = self.programs.len();
        self.programs.push(program);
        let compiled = Compiled { idx, scope };
        self.compiled.insert(spec.clone(), compiled.clone());
        Some(compiled)
    }
}

impl GraphWalk<'_> {
    /// The use statements validate against the DEPS' mounted trees
    /// (phase 3): `use dep::a::b::{C}` walks `a::b` — each segment must
    /// be a `pub mod` of the dep (a plain `mod` is invisible from
    /// outside the package), and each leaf name must be a `pub` decl of
    /// the walked module. Flat uses (`use dep::{A,B}` / `use dep::A;`)
    /// validate each leaf against the dep's ROOT module — the exports
    /// the flat binding walks — at the use line: a typo'd import is
    /// rejected where it is written, not at a call site that may never
    /// be written. The OWN-PACKAGE lane rides beside them: a head that
    /// is no declared dep may name the consumer's own package — its
    /// spec naming the root module, or a `mod` edge walked from the
    /// importing file's mod path (`use imp::{TodoList}` beside
    /// `mod imp;`); each leaf must be a decl of the walked module,
    /// visible from the importing file under the crossing predicate
    /// (import is no visibility bypass), and a module name is not an
    /// import — walk it. The leaf texts spell the fix at the walked
    /// module: a miss is the dep lanes' unknown-import shape (plus the
    /// module the name does live in, when it lives in the package), a
    /// visibility refusal names the importing file and the declaring
    /// file's recorded path, a module name names the walk. A head that
    /// names BOTH a declared dep and an own mod edge is the loud
    /// ambiguity (mounts and mod edges are different namespaces; silence
    /// here would be a trap). Answers the dep heads to compile plus the
    /// validated own bindings (`(importing file, name)` → target
    /// module) — `None` = diagnosed, the unit fails.
    fn validate_uses(
        &mut self,
        spec: &Spec,
        files: &ModuleFiles,
        layout: &ModuleTree,
    ) -> Option<ValidatedUses> {
        let table = self.table;
        let label = table.label(spec).into_owned();
        let mut dep_heads: Vec<String> = used_dep_heads(table, spec, &self.root, files, layout)
            .into_iter()
            .map(|(head, _)| head)
            .collect();
        let mut ok = true;
        let mut own_uses: Vec<(ModuleId, String, ModuleId)> = Vec::new();
        // law 3's cross-package hand-off: an own module's `pub use` of a
        // DEPENDENCY name is an export row of the re-exporter; a
        // consumer in the same package binds it from the dependency's
        // exports (the row's path names the target's exporting spelling,
        // never a path to chase across the boundary)
        let mut foreign_reexports: Vec<(ModuleId, String, Vec<String>)> = Vec::new();
        // a cycle is one fact of the re-export graph, not one per use
        // line that walks into it — the first use line reports it; the
        // set keys by the walked SPELLING, so every independent cycle
        // is named once (one latch per unit would silence the second)
        let mut cycle_reported: BTreeSet<String> = BTreeSet::new();
        // one file at a time — each file's `use` rows validate in THEIR
        // file (the importing file is the loop's)
        for (i, _) in files.keys().enumerate() {
            let file = ModuleFileId(i as u32);
            let ast = files.ast(file);
            // the name join: a name of THIS file's tree, sliced out of
            // its own text (the span×src join)
            let spell =
                |n: rut_ast::Name| -> String { files.text(InFile::new(file, n.span)).to_string() };
            for it in ast.root().items(ast).to_vec() {
                let ItemRef::Use(uh) = it else {
                    continue;
                };
                let un = uh.get(ast);
                let (path, names) = (&un.path, &un.names);
                let head_text = spell(path[0]);
                let span = InFile::new(file, it.span(ast));
                // the importing file's module node — the own walk starts here
                let from = layout
                    .at_file(file)
                    .expect("every file of the package is a mounted row of its tree");
                // the head's two namespaces: the mounted+declared dep
                // (today's law) and the own package. Neither answers →
                // today's resolve shapes; both → the loud ambiguity.
                let dep: Option<DepRef> = table.resolve_use(spec, &head_text, &self.root).ok();
                let own_head = table.own_use_head(spec, &head_text, from);
                if dep.is_none() && own_head.is_none() {
                    let Err(e) = table.resolve_use(spec, &head_text, &self.root) else {
                        unreachable!("the head missed above");
                    };
                    // the use's own span: the refusal is written at the
                    // line it was spelled (the ambiguity branch's shape)
                    self.diags
                        .extend(label_diags(vec![files.diag(span, e.to_string())], &label));
                    ok = false;
                    continue;
                }
                if let (Some(_), Some(target)) = (&dep, &own_head) {
                    let what = if *target == ModuleId::ROOT {
                        "this package's own name (the root module)".to_string()
                    } else {
                        format!(
                            "this package's own module `{head_text}` ({})",
                            layout.display(*target),
                        )
                    };
                    // the use statement's span indexes the module-file map
                    // — attribute it like every compile diag
                    self.diags.extend(label_diags(
                    vec![files.diag(
                        span,
                        format!(
                            "`{head_text}` names both the declared dependency `{head_text}` and {what} — \
                             the use path is ambiguous; rename one of the two",
                        ),
                    )],
                    &label,
                ));
                    ok = false;
                    continue;
                }
                let Some(r) = dep else {
                    // ---- the own-package lane ----
                    // the interior segments walk child mods (`ModuleTree::walk` —
                    // the compiler's own qualified walk; edges are
                    // intra-package namespaces, the LEAF visibility-gates)
                    let start = own_head.expect("own lane checked above");
                    let seg_texts: Vec<String> = path[1..].iter().map(|seg| spell(*seg)).collect();
                    let segs_txt: Vec<&str> = seg_texts.iter().map(String::as_str).collect();
                    let at = match layout.walk(start, &segs_txt) {
                        Ok(at) => at,
                        Err((i, cur)) => {
                            // attributed like every compile diag: the
                            // arrow names the use line
                            let cur_label = if cur == ModuleId::ROOT {
                                head_text.clone()
                            } else {
                                layout.key(cur)
                            };
                            self.diags.extend(label_diags(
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
                            layout.key(at).replace('/', "::")
                        }
                    };
                    let mut bad: Vec<Diag> = Vec::new();
                    {
                        let Some(dep) = self.decl_rows_of(spec) else {
                            continue;
                        };
                        let Some(rows) = dep.table.get(&at) else {
                            continue;
                        };
                        for n in names {
                            let text = spell(*n);
                            match rows.iter().find(|d| d.name == text) {
                                None => {
                                    // the name may still live in a sibling
                                    // module of this package — the hint
                                    // names it (first hit, mod-path order)
                                    let home = dep
                                        .table
                                        .iter()
                                        .filter(|(m, _)| **m != at)
                                        .find(|(_, rows)| rows.iter().any(|d| d.name == text))
                                        .map(|(m, _)| walked_name(*m));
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
                                Some(d) if d.kind == crate::mods::DeclKind::Mod => {
                                    let mut fix = String::new();
                                    for seg in path {
                                        fix.push_str(&spell(*seg));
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
                                Some(d) if !layout.vis_crosses(from, at, d.vis) => {
                                    bad.push(files.diag(
                                        span,
                                        format!(
                                            "`{text}` is not visible from `{}` — mark it `pub` \
                                         (or `pub(pkg)`) in `{}`",
                                            layout.display(from),
                                            layout.display(at),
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
                                Some(d) if d.kind == crate::mods::DeclKind::Use => {
                                    match layout.reexport_edge(at, &text) {
                                        ReexportEdge::Declaring(target) => {
                                            own_uses.push((from, text.to_string(), target));
                                        }
                                        ReexportEdge::Foreign(head) => {
                                            // the row's full path is the target's
                                            // exporting spelling: its head is the
                                            // dependency, its interior the walked
                                            // module — the exports lane binds it
                                            let path = d.path.clone().unwrap_or_else(|| {
                                                vec![head.clone(), text.to_string()]
                                            });
                                            if !dep_heads.contains(&head) {
                                                dep_heads.push(head);
                                            }
                                            foreign_reexports.push((from, text.to_string(), path));
                                        }
                                        ReexportEdge::Cycle(chain) => {
                                            let chain_keys: Vec<String> =
                                                chain.iter().map(|m| layout.key(*m)).collect();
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
                                    own_uses.push((from, text.to_string(), at));
                                }
                            }
                        }
                    }
                    if !bad.is_empty() {
                        // the use statement's span indexes the module-file
                        // map — attribute it like every compile diag (the
                        // renderer spells `--> file:line:col` off it)
                        self.diags.extend(label_diags(bad, &label));
                        ok = false;
                    }
                    continue;
                };
                // the dep lane: the head is a mounted, declared dep — the
                // nameability gate already answered above
                let dep_name = head_text;
                let dep_spec = r.pkg.spec.clone();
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
                    {
                        let Some(collected) = self.decl_rows_of(&dep_spec) else {
                            continue;
                        };
                        let Some(rows) = collected.table.get(&ModuleId::ROOT) else {
                            continue;
                        };
                        for n in names {
                            let text = spell(*n);
                            match rows.iter().find(|d| d.name == text) {
                                None if dep
                                    .as_ref()
                                    .is_some_and(|r| r.kind == DepKind::Prelude) =>
                                {
                                    bad.push(files.diag(
                                        span,
                                        format!("`{text}` is not exported by `builtin`"),
                                    ));
                                }
                                None => bad.push(files.diag(
                                    span,
                                    format!("`{dep_name}` has no `{text}` — unknown import"),
                                )),
                                // a re-export row's origin is the row's own
                                // `gated` capability — the bind gate reads
                                // it at the binding, never the spelling
                                Some(_) => {}
                            }
                        }
                    }
                    if !bad.is_empty() {
                        // the use statement's span indexes the module-file
                        // map — attribute it like every compile diag (the
                        // renderer spells `--> file:line:col` off it)
                        self.diags.extend(label_diags(bad, &label));
                        ok = false;
                    }
                    continue;
                }
                // the nameability gate already answered: `pkg` is the
                // declared dep the head resolved to. Mod-path validation
                // walks only declared heads.
                // walk the mod path, one `pub mod` edge per segment — the
                // shared law [`crate::ModuleTree::walk_pub`] is the one
                // home (the dep's scope tree rides in; `Err` names the
                // failing index and WHY, the walked path rebuilding from
                // the segments before it)
                // the dep's mounted scope tree — laid once at its mount
                let dep_tree = &r.pkg.layout;
                let seg_texts: Vec<String> = path[1..].iter().map(|seg| spell(*seg)).collect();
                let segs_txt: Vec<&str> = seg_texts.iter().map(String::as_str).collect();
                let at = match dep_tree.walk_pub(dep_tree.root(), &segs_txt) {
                    Ok(at) => at,
                    Err((i, miss)) => {
                        let seg_text = segs_txt[i];
                        let walked = dep_tree
                            .walk(dep_tree.root(), &segs_txt[..i])
                            .expect("the prefix before the failing edge walks");
                        match miss {
                            PubMiss::NotModule if dep_tree.is_flat() => {
                                self.diags.push(Diag::new(
                                Span::new(0, 0),
                                format!(
                                    "`{seg_text}` is not a module of `{dep_name}` — `{dep_name}` is a flat package; \
                                     its names bind flat: `use {dep_name}::{{ .. }}`"
                                ),
                            ));
                            }
                            PubMiss::NotModule => {
                                self.diags.push(Diag::new(
                                Span::new(0, 0),
                                format!(
                                    "`{seg_text}` is not a module of `{dep_name}` — no `mod {seg_text};` under {} \
                                     (`use {dep_name}::..` walks the dep's mounted `mod` tree)",
                                    dep_tree.display(walked),
                                ),
                            ));
                            }
                            PubMiss::NotPub => {
                                self.diags.push(Diag::new(
                                Span::new(0, 0),
                                format!(
                                    "`{seg_text}` is not visible from outside the package (`mod`, not `pub mod`) — \
                                     spell `pub mod {seg_text};` in `{dep_name}`'s {} to widen it",
                                    dep_tree.display(walked),
                                ),
                            ));
                            }
                        }
                        ok = false;
                        continue;
                    }
                };
                let at_key = dep_tree.key(at);
                // the leaf names: each must be a `pub` decl of the walked
                // module — every body is source, every dep's rows are
                // readable, the leaf gate always runs
                let mut verdicts: Vec<Option<String>> = Vec::new();
                {
                    let Some(dep) = self.decl_rows_of(&dep_spec) else {
                        continue;
                    };
                    let Some(rows) = dep.table.get(&at) else {
                        continue;
                    };
                    for n in names {
                        let text = spell(*n);
                        match rows.iter().find(|d| d.name == text) {
                        None => verdicts.push(Some(format!(
                            "`{text}` is not declared in `{dep_name}`'s module `{at_key}` ({})",
                            dep_tree.display(at),
                        ))),
                        Some(d) if d.vis != Vis::Pub => verdicts.push(Some(format!(
                            "`{text}` in `{dep_name}::{}` is not `pub` — only `pub` names cross packages",
                            at_key.replace('/', "::"),
                        ))),
                        // a re-export row's origin is the row's own
                        // `gated` capability — the bind gate reads it
                        // at the binding, never the spelling (same as
                        // the flat lane's)
                        Some(_) => verdicts.push(None),
                    }
                    }
                }
                for msg in verdicts.into_iter().flatten() {
                    self.diags.push(Diag::new(Span::new(0, 0), msg));
                    ok = false;
                }
            }
        }
        if !ok {
            return None;
        }
        Some(ValidatedUses {
            dep_heads,
            own_uses,
            foreign_reexports,
        })
    }

    /// The package's per-module decl rows and their problems (parsed once
    /// per spec — the consumers share it). Every dep is source: the
    /// collection reads the root body + mounted tree, so a qualified-use
    /// leaf naming a host row validates against the path-carrying rows.
    fn decl_rows_of(&mut self, spec: &Spec) -> Option<&DepRows> {
        if !self.decls.contains_key(spec) {
            let table = self.table;
            let pkg = table.resolve(spec).ok()?;
            let label = table.label(spec);
            let (set, problems) = crate::mods::collect_module_set(&label, pkg);
            self.decls.insert(
                spec.clone(),
                DepRows {
                    table: set.units.into_iter().map(|u| (u.module, u.decls)).collect(),
                    problems,
                },
            );
        }
        self.decls.get(spec)
    }
}

/// The dep heads one mounted package's `use` statements name, in source
/// order, deduped — each beside the KEY of the file it was written in
/// (the closure check's miss names that file; the own walk starts
/// there). `path[0]` is the package — the dep the graph compiles and
/// binds; the mod-path segments behind it are the qualified-use lanes'
/// (validation walks the dep's tree, the binding composes them onto the
/// host mod rows). The OWN-PACKAGE lane is excluded: a head the
/// consumer's own package claims (its spec, or a `mod` edge
/// visible-walked from the use's file) is the intra-package import — no
/// package to compile or declare; the compile binds it through the
/// layout. A file that did not parse contributes nothing (the compile's
/// validation owns the diagnostics). Silent: this is the compile-list /
/// closure-check split. Reads the module-file map — no parse.
pub(crate) fn used_dep_heads(
    table: &MountTable,
    spec: &Spec,
    root: &Spec,
    files: &ModuleFiles,
    layout: &ModuleTree,
) -> Vec<(String, String)> {
    let broken: HashSet<&str> = files.broken_files().collect();
    // one file at a time — a file's `use` heads are its own, and the
    // key beside each head is the file's
    let mut out: Vec<(String, String)> = Vec::new();
    for (i, key) in files.keys().enumerate() {
        let file = ModuleFileId(i as u32);
        let ast = files.ast(file);
        // the name join: a name of THIS file's tree, sliced out of its
        // own text (the span×src join)
        let spell =
            |n: rut_ast::Name| -> String { files.text(InFile::new(file, n.span)).to_string() };
        // the `mod NAME;` edges this file DECLARES, by its module
        // node: a declared edge whose module did not mount is the
        // intra-package lane's miss — the compile names it, never the
        // package-closure check (the source zip's child-miss policy: the
        // unbound use is the normal NoModule diag)
        let mut mod_decls: Vec<String> = Vec::new();
        for it in ast.root().items(ast) {
            if let ItemRef::ModDecl(h) = it {
                mod_decls.push(spell(h.get(ast).name));
            }
        }
        if broken.contains(key) {
            continue; // a file beside syntax diags stays out of the check
        }
        let from_mod = layout
            .at_file(file)
            .expect("every file of the package is a mounted row of its tree");
        for it in ast.root().items(ast) {
            let ItemRef::Use(uh) = it else {
                continue;
            };
            let u = uh.get(ast);
            let head = spell(u.path[0]);
            if table.resolve_use(spec, &head, root).is_err()
                && (table.own_use_head(spec, &head, from_mod).is_some()
                    || mod_decls.contains(&head))
            {
                continue; // the intra-package lane — no package behind it
            }
            if !out.iter().any(|(h, _)| *h == head) {
                out.push((head, key.to_string()));
            }
        }
    }
    out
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
/// `ModuleFiles::diag`, or the map's own tagging of the parse rows); the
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
