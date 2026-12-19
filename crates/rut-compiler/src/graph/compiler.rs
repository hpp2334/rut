//! The graph walk itself: [`GraphCompiler`] compiles every module in
//! the closure under its own scope and routes the owner-anchored
//! instantiation requests.

use std::collections::{BTreeSet, HashMap, HashSet};

use rut_ast::lexer::diag::Diag;
use rut_ir::program::Program;
use rut_ir::sym;
use rut_ir::Interner;

/// `finish`'s decomposed walk: diags, the pushed programs, and the
/// session's name table handed back.
type GraphOut = (Vec<Diag>, Vec<Program>, Interner);
/// `validate_qualified_uses`'s ok-result: the dep heads to compile, the
/// validated own-uses triples, and the cross-package re-export bindings
/// (`(importing file, leaf, the row's full path)` — law 3 hands a
/// foreign edge to the dependency's exports lane).
type IfaceRespell = (
    Vec<String>,
    Vec<(ModId, String, ModId)>,
    Vec<(ModId, String, Vec<String>)>,
);
use rut_ast::lexer::span::Span;

use rut_ast::{ItemRef, ModuleFiles, Vis};

use crate::compile::Seeds;
use crate::identity::Spec;
use crate::module_tree::{ModId, ModuleTree, PubMiss, ReexportEdge};
use crate::session::{Compiler, Pkg};

/// A resolved module: the claim ticket into the walk's tables — the
/// pushed program's index and the unit's scope. One compilation model:
/// every module links.

#[derive(Clone)]
pub(super) struct Unit {
    pub(super) idx: usize,
    pub(super) scope: rut_ir::ScopeId,
}

/// One dep's decl-row table beside its tree.
type DepTableRow<'a> = (
    String,
    &'a ModuleTree,
    std::collections::BTreeMap<ModId, Vec<crate::mods::DeclRow>>,
);

pub(super) struct GraphCompiler<'a> {
    pub(super) session: &'a Compiler,
    pub(super) next_scope: rut_ir::ScopeId,
    /// the SESSION's interner — one table for the whole compilation
    /// (R3): every unit's parse interns here, every dep's exports
    /// carry ids from it, so ids compare across units and nothing
    /// bridges two tables by text. The link stamps it into the merged
    /// record.
    pub(super) names: Interner,
    /// post-order: dependencies precede their users
    pub(super) programs: Vec<Program>,
    pub(super) done: HashMap<Spec, Unit>,
    pub(super) visiting: HashSet<Spec>,
    pub(super) diags: Vec<Diag>,
    /// linked SOURCE units' exact compile inputs — the recompile a
    /// request-heavy owner gets replays them verbatim, seeds aside
    pub(super) unit_src: HashMap<Spec, UnitSrc>,
    /// instantiation requests routed to declaring packages, with the
    /// requesting unit's spec (its program holds the argument rows the
    /// seed blocks copy)
    pub(super) requests: Vec<(Spec, crate::check::InstRequest)>,
    /// accumulated seeds per owner across resolution rounds (a second
    /// recompile must keep the first round's seeds)
    pub(super) seed_pool: HashMap<Spec, Vec<(Spec, crate::check::InstRequest)>>,
    /// request keys already routed to a seed pool: a re-seeded owner's
    /// own mirrors re-emit the same rows every recompile, and feeding
    /// them back would loop the resolution forever
    pub(super) seeded_keys: HashSet<rut_ir::program::InstKey>,
    /// owners that received at least one NEW seed this round — the only
    /// units a resolution round re-resolves
    pub(super) fresh_owners: HashSet<Spec>,
    /// deps' per-module decl rows (phase 3): the use validation's
    /// table, parsed once per spec and shared across consumers
    pub(super) dep_decls:
        HashMap<Spec, std::collections::BTreeMap<ModId, Vec<crate::mods::DeclRow>>>,
    /// the same collection's LOUD half (mount/coherence problems), per
    /// spec — rides the dep-rows cache so `compile_cold` and the use
    /// validation share ONE parse of the pkg
    pub(super) dep_problems: HashMap<Spec, Vec<String>>,
    /// The program root's mount key — the dev arm's key: only the ROOT may
    /// `use` its `dev-deps` heads (D5's allowlist reads it). From
    /// `Compiler::compile`/`compile_units`' `root`.
    pub(super) root: Spec,
}

/// A linked unit's compile inputs that the MOUNT cannot answer,
/// recorded by `compile_cold` for the owner-side recompile
/// (`reseed_owner` replays them verbatim, seeds aside). Everything else
/// the replay needs — the text, the layout, the manifest's gate keys,
/// the engine marker — is read off the mounted package again (the
/// mounted-doc law: one home).
/// Each bound record rides BOTH names: `origin` the exporter's mount
/// key (the owner-anchor spelling — a bundle group's content
/// identity), `head` the head text the consumer's `use` spelled (the
/// per-file binding key — the use row that binds a row of these
/// exports).
pub(super) struct UnitSrc {
    pub(super) bound: Vec<(
        rut_ir::ScopeId,
        rut_ir::program::ModuleExports,
        Spec,
        String,
    )>,
    /// the own-package use bindings the unit validated with — the
    /// replay re-binds the same bare names to their target modules
    pub(super) own_uses: Vec<(ModId, String, ModId)>,
    /// the cross-package re-export hand-offs (`(file, leaf, row path)`)
    /// — the replay binds the same dependency export rows
    pub(super) foreign_uses: Vec<(ModId, String, Vec<String>)>,
}

impl<'a> GraphCompiler<'a> {
    /// Decompose the finished walk: diags and the pushed programs.
    pub(super) fn finish(self) -> GraphOut {
        let GraphCompiler {
            diags,
            programs,
            names,
            ..
        } = self;
        (diags, programs, names)
    }

    /// Compile `spec` unless it is already compiled — the walk's one
    /// memoized, cycle-checked door: every caller reaches a unit through
    /// it, directly or through [`Self::compile_use`]. The bookkeeping
    /// keys on the pkg's MOUNT KEY (the canonical registration name): a
    /// bare use head bridging to an identity-keyed group and a ledger
    /// row spelling that identity converge on one unit, never two
    /// compilations of one pkg.
    pub(super) fn compile(&mut self, spec: &Spec) -> Option<Unit> {
        let session = self.session;
        let module = match session.resolve(spec) {
            Ok(m) => m,
            Err(e) => {
                self.diags.push(Diag::new(Span::new(0, 0), e.to_string()));
                return None;
            }
        };
        let spec = module.spec.clone();
        let label = session.label(&spec).into_owned();
        if let Some(u) = self.done.get(&spec) {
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
        let scope = self.alloc_scope(&label)?;
        self.compile_cold(&spec, module, scope)
    }

    /// The declaration-gated door — [`Self::compile`] reached through a
    /// `use` head: the use law at the graph (D5's compile-side half), the
    /// compile-side twin of the session's `resolve` / `resolve_use` pair.
    /// Consumer `consumer` may compile and bind only the heads its
    /// manifest declares (`deps` plus the program root's `dev-deps`;
    /// `builtin` rides unconditionally): a mounted-but-undeclared head is
    /// D5, diagnosed in place, the unit fails; an unmounted one is
    /// [`Self::compile`]'s own resolve error (NoModule — the same
    /// resolver text either way, so the miss diagnoses exactly once).
    fn compile_use(&mut self, consumer: &Spec, head: &str) -> Option<Unit> {
        let session = self.session;
        let spec = match session.resolve_use(consumer, head, &self.root) {
            Ok(pkg) => pkg.spec.clone(),
            Err(e) => {
                self.diags.push(Diag::new(Span::new(0, 0), e.to_string()));
                return None;
            }
        };
        self.compile(&spec)
    }

    /// Allocate the next module scope — the sentinel-scope guard (the
    /// id law): scope `MAX_SCOPE` (4095) is the RESERVED sentinel scope
    /// (`HOST_BOX_TID`'s unreachable home), never mounted, so the
    /// allocator refuses there. A graph that deep is a diagnostic, not
    /// a silent collision with the sentinel.
    fn alloc_scope(&mut self, label: &str) -> Option<rut_ir::ScopeId> {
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

    /// The cold path — the FIRST compile of a package, reached only from
    /// [`Self::compile`] on a done-miss: resolve the package's uses,
    /// compile the unit, link it. Its replay is `reseed_owner` (the
    /// owner-side recompile a consumer's instantiation request triggers).
    /// The unit's text is the package's module-file map — the one the
    /// mount parsed; every decl's origin IS this package, so no origin
    /// map exists. `scope` was assigned by [`Self::compile`] before the
    /// deps compiled. One body shape: every package compiles this way,
    /// host rows included (the rows ride the unit's own compile — the
    /// compile law).
    fn compile_cold(&mut self, spec: &Spec, module: &Pkg, scope: rut_ir::ScopeId) -> Option<Unit> {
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
        let session = self.session;
        let label = session.label(spec).into_owned();
        if !files.ast().is_clean() {
            self.diags
                .extend(attribute_diags(files.ast().errors().to_vec(), &label));
            return None;
        }
        // phase-2 plumbing: collect the pkg's mounted module set —
        // every file (root + children) parses to its own
        // `ItemKind::Module` root, declarations gathered with the mod
        // path attached. Here the collection runs for its LOUD half: a
        // declared child with no mounted module, a mounted module
        // nothing declares, a child that fails to parse — each named,
        // never guessed around. The rows AND problems ride the shared
        // dep cache (`dep_mod_table`'s lane): a consumer's earlier use
        // validation may already have paid the parse.
        if !layout.is_flat() {
            if let Some(problems) = self.dep_mount_problems(spec) {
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
        let (uses, own_uses, foreign_reexports) =
            self.validate_qualified_uses(spec, files, layout)?;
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
                    match session.resolve_use(spec, d, &self.root) {
                        Ok(m) => !self.visiting.contains(&m.spec) && !m.layout.is_flat(),
                        Err(_) => false,
                    }
                })
                .collect()
        };
        for dep in declared_trees {
            // `compile_use`'s own refusals (a loud resolve error) fail the
            // unit; a tree the walk cannot build never reaches here
            self.compile_use(spec, &dep)?;
            uses.push(dep);
        }
        // the mounted builtin tree rides every compilation unit: the name
        // prelude is exactly the primitive items, so primitive names
        // need no `use` (a `use builtin::{ .. }` statement stays legal but
        // redundant for them), while builtin's `pub` names bind only when
        // the module's use named them — the binding loops read each
        // row's ambient bit.
        if spec.pkg() != rut_ir::sym::ENGINE_PKG
            && self.session.resolve_head(rut_ir::sym::ENGINE_PKG).is_ok()
            && !uses.iter().any(|u| u == rut_ir::sym::ENGINE_PKG)
        {
            uses.push(rut_ir::sym::ENGINE_PKG.to_string());
        }

        // every dep links; its exports bind into this unit — the use
        // law gates each head first (declared, not merely mounted).
        // Each bound record rides its mount key (`origin`, the owner
        // anchor) AND the spelled head (the per-file binding key).
        let mut bound: Vec<(
            rut_ir::ScopeId,
            rut_ir::program::ModuleExports,
            Spec,
            String,
        )> = Vec::new();
        let mut bound_scopes = HashSet::new();
        for dep in &uses {
            let dep_unit = self.compile_use(spec, dep)?;
            // the binding's origin IS the resolved package's own mount key
            let origin = {
                let session = self.session;
                session
                    .resolve_use(spec, dep, &self.root)
                    .map(|m| m.spec.clone())
                    .expect("compile_use resolved the head")
            };
            if bound_scopes.insert(dep_unit.scope) {
                // the exporter's spec rides the binding
                bound.push((
                    dep_unit.scope,
                    self.programs[dep_unit.idx].exports.clone(),
                    origin,
                    dep.clone(),
                ));
            }
        }

        // the deps' decl rows, keyed by the spelled head (the
        // validated-must-bind classification input): the use-line error
        // reads the dep's vis/kind row to name the fix — a private row
        // its `pub`, a `pub async fn` the async gap. The tables ride the
        // shared cache (validate filled them); a compiled dep's decls
        // ride its binary and classify generically.
        let mut dep_tables: Vec<DepTableRow<'_>> = Vec::new();
        for h in &uses {
            let session = self.session;
            let Ok(m) = session.resolve_use(spec, h, &self.root) else {
                continue;
            };
            let dep_spec = m.spec.clone();
            let dep_layout = &m.layout;
            if let Some(t) = self.dep_mod_table(&dep_spec).cloned() {
                dep_tables.push((h.clone(), dep_layout, t));
            }
        }

        // the module-file map hands straight to the compile — it IS the
        // parse (the artifact carries the tree and each module file's
        // own text)
        let declared_keys = module.manifest.builtin.declared_keys();
        let out = crate::compile::UnitCompiler::new(
            files,
            &mut self.names,
            spec,
            scope,
            &bound,
            true,
            &Seeds::none(),
            layout,
            &own_uses,
            &foreign_reexports,
            &dep_tables,
            // the manifest gate's per-pkg key: read off THIS unit's own
            // manifest
            module.manifest.builtin.reflect,
            // the declared keys beside it: the declaring side reads
            // them at the export lay (the gated origin)
            &declared_keys,
            // the exemption marker: THIS unit is the engine's
            // `builtin` tree (the identity the engine-only gates key on)
            module.engine_builtin,
        )
        .compile();
        for r in &out.requests {
            self.requests.push((spec.clone(), r.clone()));
        }
        if !out.diags.is_empty() || out.program.is_none() {
            self.diags.extend(attribute_diags(out.diags, &label));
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
        self.unit_src.insert(
            spec.clone(),
            UnitSrc {
                bound,
                own_uses,
                foreign_uses: foreign_reexports,
            },
        );
        let idx = self.programs.len();
        self.programs.push(program);
        let unit = Unit { idx, scope };
        self.done.insert(spec.clone(), unit.clone());
        Some(unit)
    }

    /// The reachable descriptor closure of `args` in `prog`'s table, as
    /// one sparse block per scope: rows at their exact locals (padding
    /// shells fill gaps), so the owner registering the block reproduces
    /// the requester's id space — the two sides spell every argument the
    /// same way. Boot rows pass through and carry no descriptor. Rows
    /// under `owner_scope` skip entirely: those are the owner's OWN
    /// types as the requester spelled them — the owner's recompile
    /// re-derives them from its own source at the same locals, and a
    /// seed copy would collide with the fresh rows (same scope number).
    pub(super) fn desc_closure(
        prog: &Program,
        args: &[rut_ir::types::TypeId],
        owner_scope: rut_ir::ScopeId,
    ) -> std::collections::BTreeMap<(rut_ir::ScopeId, u32), rut_ir::types::RutType> {
        let mut out = std::collections::BTreeMap::new();
        let mut stack: Vec<rut_ir::types::TypeId> = args.to_vec();
        while let Some(id) = stack.pop() {
            if id == rut_ir::types::HOST_BOX_TID {
                continue;
            }
            let s = id.scope_id();
            if s == owner_scope {
                continue;
            }
            if s == rut_ir::BOOT_SCOPE {
                continue;
            }
            let l = id.local_id();
            if out.contains_key(&(s, l)) {
                continue;
            }
            let Some(row) = prog.types.try_type_at(id) else {
                continue;
            };

            out.insert((s, l), row.clone());
            // a carried instantiation's structural identity names its
            // base template row and its arguments: the owner's
            // structural re-spell reads them off the mounted block, so
            // the closure must carry them — a base left uncarried lands
            // on the mount's pad shell and the owner's ledger key
            // diverges from the requester's (the mirror's claim never
            // lands, and the bodyless stub ships)
            if let Some(inst) = &row.inst {
                stack.push(inst.base);
                stack.extend(inst.args.iter().copied());
            }
            match &row.kind {
                rut_ir::types::TyKind::Array { elem } | rut_ir::types::TyKind::Opt { elem } => {
                    stack.push(*elem)
                }
                rut_ir::types::TyKind::Map { key, val } => {
                    stack.push(*key);
                    stack.push(*val);
                }
                // record cells: a frame's fields reach the ckpt enum,
                // the answer type, the child frames — the walk must
                // reach them or the link drops rows
                rut_ir::types::TyKind::Struct { fields }
                | rut_ir::types::TyKind::AsyncFrame { fields, .. } => {
                    for f in fields {
                        stack.push(f.ty);
                    }
                }
                rut_ir::types::TyKind::Fn { params, ret } => {
                    stack.extend_from_slice(params);
                    stack.push(*ret);
                }
                _ => {}
            }
        }
        out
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
pub(crate) fn dep_use_heads(
    session: &Compiler,
    spec: &Spec,
    root: &Spec,
    files: &ModuleFiles,
    layout: &ModuleTree,
) -> Vec<(String, String)> {
    let ast = files.ast();
    let broken: HashSet<&str> = files.broken_files().collect();
    // the `mod NAME;` edges each file DECLARES, by the file's module
    // node: a declared edge whose module did not mount is the
    // intra-package lane's miss — the compile names it, never the
    // package-closure check (the source zip's child-miss policy: the
    // unbound use is the normal NoModule diag)
    let mut mod_decls: HashMap<ModId, Vec<&str>> = HashMap::new();
    for it in ast.root().items(ast) {
        if let ItemRef::ModDecl(h) = it {
            let from = layout
                .at_file(it.module_file_span(ast).module_file)
                .expect("every file of the package is a mounted row of its tree");
            mod_decls
                .entry(from)
                .or_default()
                .push(files.text(h.get(ast).name.module_file_span()));
        }
    }
    let mut out: Vec<(String, String)> = Vec::new();
    for it in ast.root().items(ast) {
        let ItemRef::Use(uh) = it else {
            continue;
        };
        let u = uh.get(ast);
        let span = it.module_file_span(ast);
        let from = files.key(span.module_file);
        if broken.contains(from) {
            continue; // a file beside syntax diags stays out of the check
        }
        let from_mod = layout
            .at_file(span.module_file)
            .expect("every file of the package is a mounted row of its tree");
        let head = files.text(u.path[0].module_file_span());
        if session.resolve_use(spec, head, root).is_err()
            && (session.own_use_head(spec, head, from_mod).is_some()
                || mod_decls
                    .get(&from_mod)
                    .is_some_and(|names| names.contains(&head)))
        {
            continue; // the intra-package lane — no package behind it
        }
        if !out.iter().any(|(h, _)| h == head) {
            out.push((head.to_string(), from.to_string()));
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
pub(super) fn attribute_diags(diags: impl IntoIterator<Item = Diag>, label: &str) -> Vec<Diag> {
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

impl GraphCompiler<'_> {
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
    fn validate_qualified_uses(
        &mut self,
        spec: &Spec,
        files: &ModuleFiles,
        layout: &ModuleTree,
    ) -> Option<IfaceRespell> {
        let ast = files.ast();
        let session = self.session;
        let label = session.label(spec).into_owned();
        let mut dep_heads: Vec<String> = dep_use_heads(session, spec, &self.root, files, layout)
            .into_iter()
            .map(|(head, _)| head)
            .collect();
        let mut ok = true;
        let mut own_uses: Vec<(ModId, String, ModId)> = Vec::new();
        // law 3's cross-package hand-off: an own module's `pub use` of a
        // DEPENDENCY name is an export row of the re-exporter; a
        // consumer in the same package binds it from the dependency's
        // exports (the row's path names the target's exporting spelling,
        // never a path to chase across the boundary)
        let mut foreign_reexports: Vec<(ModId, String, Vec<String>)> = Vec::new();
        // a cycle is one fact of the re-export graph, not one per use
        // line that walks into it — the first use line reports it; the
        // set keys by the walked SPELLING, so every independent cycle
        // is named once (one latch per unit would silence the second)
        let mut cycle_reported: BTreeSet<String> = BTreeSet::new();
        for it in ast.root().items(ast).to_vec() {
            let ItemRef::Use(uh) = it else {
                continue;
            };
            let un = uh.get(ast);
            let (path, names) = (&un.path, &un.names);
            let head_text = files.text(path[0].module_file_span()).to_string();
            let span = it.module_file_span(ast);
            // the importing file's module node — the own walk starts here
            let from = layout
                .at_file(span.module_file)
                .expect("every file of the package is a mounted row of its tree");
            // the head's two namespaces: the mounted+declared dep
            // (today's law) and the own package. Neither answers →
            // today's resolve shapes; both → the loud ambiguity.
            let dep = session.resolve_use(spec, &head_text, &self.root).ok();
            let own_head = session.own_use_head(spec, &head_text, from);
            if dep.is_none() && own_head.is_none() {
                let e = session
                    .resolve_use(spec, &head_text, &self.root)
                    .unwrap_err();
                // the use's own span: the refusal is written at the
                // line it was spelled (the ambiguity branch's shape)
                self.diags.extend(attribute_diags(
                    vec![files.diag(span, e.to_string())],
                    &label,
                ));
                ok = false;
                continue;
            }
            if let (Some(_), Some(target)) = (&dep, &own_head) {
                let what = if *target == ModId::ROOT {
                    "this package's own name (the root module)".to_string()
                } else {
                    format!(
                        "this package's own module `{head_text}` ({})",
                        layout.display(*target),
                    )
                };
                // the use statement's span indexes the module-file map
                // — attribute it like every compile diag
                self.diags.extend(attribute_diags(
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
            let Some(pkg) = dep else {
                // ---- the own-package lane ----
                // the interior segments walk child mods (`ModuleTree::walk` —
                // the compiler's own qualified walk; edges are
                // intra-package namespaces, the LEAF visibility-gates)
                let start = own_head.expect("own lane checked above");
                let segs_txt: Vec<&str> = path[1..]
                    .iter()
                    .map(|seg| files.text(seg.module_file_span()))
                    .collect();
                let at = match layout.walk(start, &segs_txt) {
                    Ok(at) => at,
                    Err((i, cur)) => {
                        // attributed like every compile diag: the
                        // arrow names the use line
                        let cur_label = if cur == ModId::ROOT {
                            head_text.clone()
                        } else {
                            layout.key(cur)
                        };
                        self.diags.extend(attribute_diags(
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
                let walked_name = |at: ModId| -> String {
                    if at == ModId::ROOT {
                        session.label(spec).into_owned()
                    } else {
                        layout.key(at).replace('/', "::")
                    }
                };
                let mut bad: Vec<Diag> = Vec::new();
                {
                    let Some(table) = self.dep_mod_table(spec) else {
                        continue;
                    };
                    let Some(rows) = table.get(&at) else { continue };
                    for n in names {
                        let text = files.text(n.module_file_span());
                        match rows.iter().find(|d| d.name == text) {
                            None => {
                                // the name may still live in a sibling
                                // module of this package — the hint
                                // names it (first hit, mod-path order)
                                let home = table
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
                                    fix.push_str(files.text(seg.module_file_span()));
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
                                match layout.reexport_edge(at, text) {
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
                    self.diags.extend(attribute_diags(bad, &label));
                    ok = false;
                }
                continue;
            };
            // the dep lane: the head is a mounted, declared dep — the
            // nameability gate already answered above
            let dep_name = head_text;
            let dep_spec = pkg.spec.clone();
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
                    let Some(table) = self.dep_mod_table(&dep_spec) else {
                        continue;
                    };
                    let Some(rows) = table.get(&ModId::ROOT) else {
                        continue;
                    };
                    for n in names {
                        let text = files.text(n.module_file_span());
                        match rows.iter().find(|d| d.name == text) {
                            None if dep_name == sym::ENGINE_PKG => {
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
                            // `gated_origin` flag — the bind gate reads
                            // it at the binding, never the spelling
                            Some(_) => {}
                        }
                    }
                }
                if !bad.is_empty() {
                    // the use statement's span indexes the module-file
                    // map — attribute it like every compile diag (the
                    // renderer spells `--> file:line:col` off it)
                    self.diags.extend(attribute_diags(bad, &label));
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
            let dep_tree = &pkg.layout;
            let segs_txt: Vec<&str> = path[1..]
                .iter()
                .map(|seg| files.text(seg.module_file_span()))
                .collect();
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
                let Some(table) = self.dep_mod_table(&dep_spec) else {
                    continue;
                };
                let Some(rows) = table.get(&at) else { continue };
                for n in names {
                    let text = files.text(n.module_file_span());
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
                        // `gated_origin` flag — the bind gate reads it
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
        if !ok {
            return None;
        }
        Some((dep_heads, own_uses, foreign_reexports))
    }

    /// The dep's per-module decl rows (parsed once per spec — the
    /// consumers share it). Every dep is source: the collection reads
    /// the root body + mounted tree, so a qualified-use leaf naming a
    /// host row validates against the path-carrying rows.
    fn dep_mod_table(
        &mut self,
        spec: &Spec,
    ) -> Option<&std::collections::BTreeMap<ModId, Vec<crate::mods::DeclRow>>> {
        if !self.dep_decls.contains_key(spec) {
            let session = self.session;
            let pkg = session.resolve(spec).ok()?;
            let label = session.label(spec);
            let (set, problems) = crate::mods::collect_module_set(&label, pkg);
            let table: std::collections::BTreeMap<ModId, Vec<crate::mods::DeclRow>> =
                set.units.into_iter().map(|u| (u.module, u.decls)).collect();
            self.dep_problems.insert(spec.clone(), problems);
            self.dep_decls.insert(spec.clone(), table);
        }
        self.dep_decls.get(spec)
    }

    /// The dep collection's loud half for `spec` — the same single
    /// parse `dep_mod_table` pays for (the table rides the same cache),
    /// so a compiled unit and its consumers never parse the pkg twice
    /// for the same rows.
    fn dep_mount_problems(&mut self, spec: &Spec) -> Option<Vec<String>> {
        if self.dep_decls.contains_key(spec) {
            return self.dep_problems.get(spec).cloned();
        }
        // fill both halves in one collection (the quiet-table path
        // re-derives nothing)
        let session = self.session;
        let pkg = session.resolve(spec).ok()?;
        let label = session.label(spec);
        let (set, problems) = crate::mods::collect_module_set(&label, pkg);
        let table: std::collections::BTreeMap<ModId, Vec<crate::mods::DeclRow>> =
            set.units.into_iter().map(|u| (u.module, u.decls)).collect();
        self.dep_problems.insert(spec.clone(), problems.clone());
        self.dep_decls.insert(spec.clone(), table);
        Some(problems)
    }
}
