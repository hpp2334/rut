//! The graph walk itself: [`GraphCompiler`] ensures every module in
//! the closure, compiles each under its own scope, and routes the
//! owner-anchored instantiation requests.

use std::collections::{BTreeSet, HashMap, HashSet};

use rut_core::binary::Program;
use rut_lexer::diag::Diag;

/// `finish`'s decomposed walk: diags, pushed programs, and the
/// linked-units index (spec → program + scope index).
type GraphOut = (
    Vec<Diag>,
    Vec<Program>,
    HashMap<String, (usize, rut_core::ScopeId)>,
);
/// `validate_qualified_uses`'s ok-result: the dep heads to ensure, the
/// validated own-uses triples, and the cross-package re-export bindings
/// (`(importing file, leaf, the row's full path)` — law 3 hands a
/// foreign edge to the dependency's surface lane).
type IfaceRespell = (
    Vec<String>,
    Vec<(String, String, String)>,
    Vec<(String, String, Vec<String>)>,
);
use rut_ast::parser::{parse_with_recover, Mode};
use rut_lexer::span::Span;

use rut_ast::{Ast, ItemRef, Vis};

use crate::compile::{Seeds, CORE_HOST_ROWS_MSG, REFLECT_GATE_MSG};
use crate::session::{MountedBody, Session};

/// A resolved module: the claim ticket into the walk's tables — the
/// pushed program's index and the unit's scope. One compilation model:
/// every module links.

#[derive(Clone)]
pub(super) struct Unit {
    pub(super) idx: usize,
    pub(super) scope: rut_core::ScopeId,
}

pub(super) struct GraphCompiler<'a> {
    pub(super) session: &'a Session,
    pub(super) next_scope: rut_core::ScopeId,
    /// post-order: dependencies precede their users
    pub(super) programs: Vec<Program>,
    pub(super) done: HashMap<String, Unit>,
    pub(super) visiting: HashSet<String>,
    pub(super) diags: Vec<Diag>,
    /// linked SOURCE units' exact compile inputs — the recompile a
    /// request-heavy owner gets replays them verbatim, seeds aside
    pub(super) unit_src: HashMap<String, UnitSrc>,
    /// specs mid-`ensure` (a chain can nest several) → the scope their
    /// unit will carry. A compiled module mounted while its CONSUMER is
    /// still being compiled maps the consumer's packed block forward
    /// through this — the requester's rows travel inside the owner's
    /// binary (the seeded instantiations reference them).
    pub(super) in_flight: HashMap<String, rut_core::ScopeId>,
    /// how each ensured spec is mounted (source / compiled / host) —
    /// the request resolution reads it to pick the owner arm
    pub(super) body_kind: HashMap<String, u8>,
    /// instantiation requests routed to declaring packages, with the
    /// requesting unit's spec (its program holds the argument rows the
    /// seed blocks copy)
    pub(super) requests: Vec<(String, rut_lir::check::InstRequest)>,
    /// accumulated seeds per owner across resolution rounds (a second
    /// recompile must keep the first round's seeds)
    pub(super) seed_pool: HashMap<String, Vec<(String, rut_lir::check::InstRequest)>>,
    /// request keys already routed to a seed pool: a re-seeded owner's
    /// own mirrors re-emit the same rows every recompile, and feeding
    /// them back would loop the resolution forever
    pub(super) seeded_keys: HashSet<String>,
    /// owners that received at least one NEW seed this round — the only
    /// units a resolution round re-resolves
    pub(super) fresh_owners: HashSet<String>,
    /// deps' per-module decl rows (phase 3): the use validation's
    /// table, parsed once per spec and shared across consumers
    pub(super) dep_decls:
        HashMap<String, std::collections::BTreeMap<String, Vec<crate::mods::DeclRow>>>,
    /// the same collection's LOUD half (mount/coherence problems), per
    /// spec — rides the dep-rows cache so `ensure_source` and the use
    /// validation share ONE parse of the pkg
    pub(super) dep_problems: HashMap<String, Vec<String>>,
    /// the exported generics whose templates could not lower as
    /// instantiation-independent bodies — `(owner, decl, construct)`.
    /// FATAL at pack (the pinned stability law).
    pub(super) template_failures: Vec<(String, String, String)>,
    /// the IR lane's staged scope blocks, per (owner spec, requester
    /// scope): the requester scope number the seed args spell → the
    /// FRESH scope the staged block lives under in the owner's table.
    /// Fresh per staging: the requester's number may be a ghost (a
    /// carried block from a replaced mount), may BE the owner's own
    /// scope, and one requester's rows stage into several owners — one
    /// coordinate system per staged block, mapped at link by the
    /// staged-scope sweep.
    pub(super) staged_scopes: HashMap<(String, rut_core::ScopeId), rut_core::ScopeId>,
    /// THE ARCHIVE LANE's gate: the graph mounts a compiled archive or
    /// feeds the packer's emission — the identity law (the staged-copy
    /// claims, the seed-block fold) applies ONLY here. A one-session
    /// source world's link maps every scope it compiles, the identity
    /// probes stay consistent within it, and the law's redirects would
    /// only re-arrange rows the world already spells consistently.
    pub(super) will_pack: bool,
    /// The program root's spec — the dev arm's key: only the ROOT may
    /// `use` its `dev-deps` heads (D5's allowlist reads it). From
    /// `compile_graph`/`compile_units`' `root_spec`.
    pub(super) root: String,
}

/// A linked source unit's compile inputs, recorded for the owner-side
/// recompile (`ensure_source` replays them verbatim, seeds aside).
/// Each bound surface rides BOTH names: `origin` the exporter's mount
/// key (the owner-anchor spelling — a bundle group's content
/// identity), `head` the head text the consumer's `use` spelled (the
/// per-file binding key — the use row that binds a row of this
/// surface).
pub(super) struct UnitSrc {
    pub(super) text: String,
    pub(super) is_decl: bool,
    pub(super) bound: Vec<(rut_core::ScopeId, rut_core::binary::Surface, String, String)>,
    /// the file-module layout the unit compiled with (phase 3) — the
    /// replay must reassemble the same module tree
    pub(super) layout: rut_lir::check::ModInputs,
    /// the own-package use bindings the unit validated with — the
    /// replay re-binds the same bare names to their target modules
    pub(super) own_uses: Vec<(String, String, String)>,
    /// the cross-package re-export hand-offs (`(file, leaf, row path)`)
    /// — the replay binds the same dependency surface rows
    pub(super) foreign_uses: Vec<(String, String, Vec<String>)>,
    /// the manifest gate's per-pkg key this unit compiled with — the
    /// replay re-reads the same gate
    pub(super) builtin_reflect: bool,
    /// whether this unit IS the engine-mounted core tree — the
    /// exemption marker replayed with the rest
    pub(super) engine_core: bool,
}

impl<'a> GraphCompiler<'a> {
    /// Decompose the finished walk: diags, pushed programs, and the
    /// linked-units index (spec → program + scope).
    pub(super) fn finish(self) -> GraphOut {
        let GraphCompiler {
            diags,
            programs,
            done,
            ..
        } = self;
        let mut linked = HashMap::new();
        for (spec, unit) in done {
            linked.insert(spec, (unit.idx, unit.scope));
        }
        (diags, programs, linked)
    }

    /// Compile (or mount) `spec` if needed — every module links. The
    /// bookkeeping keys on the pkg's MOUNT KEY (the canonical
    /// registration name): a bare use head bridging to an
    /// identity-keyed group and a ledger row spelling that identity
    /// converge on one unit, never two compilations of one pkg.
    pub(super) fn ensure(&mut self, spec: &str) -> Option<Unit> {
        let spec = match self.session.resolve(spec) {
            Ok(m) => m.spec.clone(),
            Err(e) => {
                self.diags.push(Diag::new(Span::new(0, 0), e.to_string()));
                return None;
            }
        };
        if let Some(u) = self.done.get(&spec) {
            return Some(u.clone());
        }
        if !self.visiting.insert(spec.clone()) {
            self.diags.push(Diag::new(
                Span::new(0, 0),
                format!("cyclic use: `{spec}` is already being compiled"),
            ));
            return None;
        }
        let module = match self.session.resolve(&spec) {
            Ok(m) => m,
            Err(e) => {
                self.diags.push(Diag::new(Span::new(0, 0), e.to_string()));
                return None;
            }
        };
        match &module.body {
            // a decoded `.rutc` (a compiled bundle's payload): no
            // compilation, no binding — ensure its deps (the pack-time
            // scope ledger names them), assign a fresh scope, rebase
            // the packed ids, push. `inline` is a source-shape flag and
            // does not reach here: a compiled module already linked.
            MountedBody::Compiled(prog) => {
                self.body_kind.insert(spec.clone(), 1);
                // the unit's scope is assigned BEFORE its deps ensure,
                // same law as the source arm: a dep's carried seed rows
                // may reference THIS unit's packed block (a requester's
                // rows riding the owner's binary — `Vec<Shape>` with the
                // element interface the requester declared), and the
                // mid-compile bind needs the number now
                let scope = self.next_scope;
                self.next_scope += 1;
                self.in_flight.insert(spec.clone(), scope);
                let out = self.ensure_compiled(&spec, prog, scope, &module.bundle_scopes);
                self.in_flight.remove(&spec);
                out
            }
            MountedBody::Host { .. } => {
                self.body_kind.insert(spec.clone(), 2);
                self.ensure_host(&spec)
            }
            MountedBody::Source { text, is_decl } => {
                self.body_kind.insert(spec.clone(), 0);
                // the unit's scope is assigned BEFORE its deps ensure: a
                // compiled dep's binary may carry this unit's packed rows
                // (the seeds it was packed with reference its consumer),
                // and the forward mapping needs the number now
                let scope = self.next_scope;
                self.next_scope += 1;
                self.in_flight.insert(spec.clone(), scope);
                let out = self.ensure_source(&spec, module, text, *is_decl, scope);
                self.in_flight.remove(&spec);
                out
            }
        }
    }

    /// The declaration-gated ensure — the use law at the graph (D5's
    /// compile-side half). Consumer `spec` may ensure and bind only
    /// the heads its manifest declares (`deps` plus the
    /// program root's `dev-deps`; `core` rides unconditionally): a
    /// mounted-but-undeclared head is D5, diagnosed in place, the unit
    /// fails; an unmounted one is `ensure`'s own resolve error
    /// (NoModule — the same resolver text either way, so the miss
    /// diagnoses exactly once).
    fn ensure_use(&mut self, spec: &str, dep: &str) -> Option<Unit> {
        if let Err(e) = self.session.resolve_use(spec, dep, &self.root) {
            self.diags.push(Diag::new(Span::new(0, 0), e.to_string()));
            return None;
        }
        self.ensure(dep)
    }

    /// The native-module path: no rut body — synthesize
    /// a placeholder program whose bodyless funcs the embedder
    /// implements. Intrinsics (compiler-lowered) ride the same
    /// surface. `core` rides it too: no funcs, just the native
    /// type/trait/fn names of the prelude.
    fn ensure_host(&mut self, spec: &str) -> Option<Unit> {
        let module = self.session.resolve(spec).ok()?;
        let MountedBody::Host {
            host_funcs,
            root_surface: _,
        } = &module.body
        else {
            return None;
        };
        // the collection's loud half, the same consult the source lane
        // spells (`ensure_source`'s dep-cache arm): the host pkg's
        // `mod.d.rut` set is collected for the use validation anyway
        // (`dep_mod_table`'s cache pays for it once), and its problems —
        // a mounted child nothing declares, a child that fails to
        // parse — join the graph diags here, never stay cached-only.
        // The use-line walk stays the loud half it is; the collection
        // problems join it.
        if !module.mods.is_empty() {
            if let Some(problems) = self.dep_mount_problems(spec) {
                for p in problems {
                    self.diags.push(Diag::new(Span::new(0, 0), p));
                }
            }
        }
        {
            use rut_core::binary::{FuncCode, Program};
            // the host-fn registration scope IS the package NAME (the
            // registration naming has no override) — the bare name
            // half of a mount key, so an identity-keyed group (a
            // `deps/` group) registers under the same rows the
            // embedder's registry spells
            let host_scope = crate::bundle::mount_name(spec);
            // host functions obey the same crossing rule as `entry fn`
            //
            let boot_tt = rut_core::types::TypeTable::boot();
            // a fresh interner answers the row names: every boot row
            // carries a well-known symbol, and the named-vs-tuple
            // question only arises for `Data` rows — a boot signature
            // spells the fixed crossing table, never a record
            let names = rut_core::Interner::default();
            for row in host_funcs {
                let bad = row
                    .params
                    .iter()
                    .any(|p| !boot_tt.crosses_boundary(&names, *p))
                    || !boot_tt.crosses_boundary(&names, row.ret);
                if bad {
                    self.diags.push(Diag::new(
                        Span::new(0, 0),
                        format!(
                            "host function `{}`: only primitives, `str`, `nil`, `bytes`, `?T` over those, anonymous tuples of crossable types, and `opaque` cross the host boundary",
                            row.full_name(host_scope),
                        ),
                    ));
                    return None;
                }
            }
            let scope = self.next_scope;
            self.next_scope += 1;
            let mut surface = rut_core::binary::Surface::default();
            let mut funcs = Vec::new();
            for (i, row) in host_funcs.iter().enumerate() {
                // the registration name: `pkg::path::name` through the
                // row's own full_name — the ONE source (flat rows are
                // the `path = ""` case, spelling today's shape)
                let host = row.full_name(host_scope);
                // the surface name: the row's mod-path-qualified
                // spelling (`net::connect`) — the qualified-use binding
                // composes the consumer's use path against it; root
                // rows stay bare (`connect`), the flat byte-identical
                // shape
                let qual = row.rel_name();
                // the checker-facing signature is the VALUE parameters:
                // the leading `u32` per declared type parameter is the
                // compiler's own lane (the call site prepends the ids),
                // never a value the caller passes
                let value_params = row.params[row.type_params..].to_vec();
                surface.funcs.push(rut_core::binary::SurfaceFn {
                    name: surface.names.intern(&qual),
                    params: value_params,
                    ret: row.ret,
                    local: i as u32,
                    scope: None,
                    is_async: row.is_async,
                    type_params: row.type_params as u32,
                    gated_origin: false,
                    // the registration name rides the surface: the
                    // importer derives the minted row family's host ids
                    // from it, so `register_async!`'s one literal stays
                    // the source of truth on both sides
                    host: Some(surface.names.intern(&host)),
                });
                funcs.push(FuncCode {
                    name: surface.names.intern(&qual),
                    params: row.params.clone(),
                    ret: row.ret,
                    n_captures: 0,
                    regs: vec![],
                    argv: vec![],
                    labels: vec![],
                    code: vec![],
                    spans: vec![],
                    pos: vec![],
                    host_id: Some(surface.names.intern(&host)),
                });
            }
            let interner = surface.names.clone();
            let program = Program {
                name: spec.to_string(),
                scope,
                interner,
                surface,
                funcs,
                ..Default::default()
            };
            let idx = self.programs.len();
            self.programs.push(program);
            let unit = Unit { idx, scope };
            self.done.insert(spec.to_string(), unit.clone());
            Some(unit)
        }
    }

    /// The compiled-bundle path: a decoded program's ids spell its
    /// pack-time scopes — its own, and the scopes of every module its
    /// compiled units bound (the engine host mounts it called through,
    /// and the linked deps whose surfaces it bound). The mount must not
    /// assume pack-time and load-time numbering agree: ensure each
    /// referenced module (in ascending pack-scope order, which replays
    /// the pack walk's post-order), map every scope half to its
    /// load-time value, rebase, push. A scope naming a unit that is
    /// being compiled RIGHT NOW (the requester whose seeded rows travel
    /// in this binary) maps forward through `in_flight`.
    fn ensure_compiled(
        &mut self,
        spec: &str,
        prog: &Program,
        scope: rut_core::ScopeId,
        ledger: &[(rut_core::id::ScopeId, String)],
    ) -> Option<Unit> {
        let Some(own_pack) = rut_core::link::own_scope(prog) else {
            self.diags.push(Diag::new(
                Span::new(0, 0),
                format!("module `{spec}` carries no scope blocks — not a compiled module binary"),
            ));
            return None;
        };
        let mut foreign = rut_core::link::foreign_scopes(prog);
        foreign.remove(&own_pack);
        // ascending pack-scope order: pack-time scopes were assigned in
        // the walk's post-order, so this replays the pack walk's
        // use order, dep before user
        let mut mapped: Vec<(rut_core::ScopeId, rut_core::ScopeId)> = Vec::new();
        for &pack_scope in &foreign {
            let dep_spec = match self.session.bundle_scope(pack_scope).map(str::to_string) {
                Some(s) => s,
                None => {
                    self.diags.push(Diag::new(
                        Span::new(0, 0),
                        format!(
                            "module `{spec}` references scope {pack_scope}, which the bundle's scope ledger does not name — the bundle is incomplete or corrupt"
                        ),
                    ));
                    return None;
                }
            };
            // the requester mid-compile: its scope exists (assigned at
            // ensure entry); bind the pack-time block to it directly
            if let Some(&live) = self.in_flight.get(&dep_spec) {
                mapped.push((pack_scope, live));
                continue;
            }
            let dep = self.ensure(&dep_spec)?;
            mapped.push((pack_scope, dep.scope));
        }
        // the bundle's OWN ledger: the pack-time module set (this root
        // plus its groups), ascending — the same post-order replay, dep
        // before user. v21's split-pack root carries its bodies as
        // riding source, so the binary's foreign scan sees none of
        // these; the ledger is the mounted bundle's own word on the
        // closure it ships. A row mid-compile (the requester whose rows
        // this closure carries) rides `in_flight` — nothing to ensure.
        let mut ledger_rows: Vec<(rut_core::id::ScopeId, &str)> =
            ledger.iter().map(|(s, sp)| (*s, sp.as_str())).collect();
        ledger_rows.sort_by_key(|(s, _)| *s);
        for (_, dep_spec) in &ledger_rows {
            // the ambient prelude rides no manifest row (the source
            // walk's own law — the prelude ride below re-ensures it when
            // mounted); a packed graph's ledger carries its scope row
            if *dep_spec == "core" {
                continue;
            }
            if *dep_spec == spec || self.in_flight.contains_key(*dep_spec) {
                continue;
            }
            self.ensure(dep_spec)?;
        }
        // the prelude ride, exactly as the source walk spells it: every
        // unit binds `core`'s ambient names whether or not its ids
        // reference core's scope
        if spec != "core" && self.session.resolve("core").is_ok() {
            self.ensure("core")?;
        }
        let map = |s: rut_core::ScopeId| -> rut_core::ScopeId {
            if s == own_pack {
                scope
            } else {
                mapped
                    .iter()
                    .find(|&&(p, _)| p == s)
                    .map(|&(_, l)| l)
                    .unwrap_or(s)
            }
        };
        let mut program = rut_core::link::rebase(prog.clone(), &map);
        // the decoded table interns with the loader's block-scan spelling
        // (`id_for` attributes the tail to the greatest registered base ≤
        // dense) — the IR materialization appends staged blocks and mints
        // ABOVE the own block, so every tail row would re-attribute to the
        // staged scope with unbounded locals and map past the merged
        // segment. Own attribution pins the tail to this module's own
        // scope: the mints spell (own, local), which link maps through
        // the own segment — in bounds, and stable under later stagings.
        program.types.own_attribution = true;
        // THE MIRROR-SEED LAW: a packed binary carries its cross-package
        // generic instantiations as BODYLESS mirror stubs keyed by their
        // ledger rows — the owner is expected to materialize the body at
        // load. Requests are the only channel an owner learns a shape
        // through, and a compiled unit contributes none on its own (the
        // source arm pushes `out.requests`; there is no source compile
        // here), so every stub row must re-enter the request queue — the
        // owner's body_kind routes it (a source owner recompiles with
        // the seed; a packaged owner answers from its pack-time ledger
        // or its templates; a host owner refuses). Without this sweep
        // the stub lands unclaimed: link keeps it as "the loud trap"
        // and the first executed call died in it.
        //
        // THE TEMPLATE WINDOW'S ROWS ARE THE ONE EXCLUSION (the v22
        // law): the placeholder compilations' stub rows spell the
        // template's own `#<param>` rows — they are inert keys, never
        // instantiations, and the materialization re-derives them from
        // the template bodies (the same law the row emission applies at
        // link, where the window's rows die). Re-queued, they route the
        // template's own placeholder spellings at the owners as if they
        // were real shapes: the seed law refuses the nil-kind
        // placeholder rows, and one refused seed turns the owner's
        // whole reseed — the REAL seeds' served rows die with it.
        let mut mirror_seeds: Vec<(String, rut_lir::check::InstRequest)> = Vec::new();
        for row in &program.inst_fns {
            if row.fid >= program.template_first_fid && row.fid < program.template_end_fid {
                continue;
            }
            let stub = program
                .funcs
                .get(row.fid as usize)
                .is_some_and(|f| f.code.is_empty() && f.host_id.is_none());
            if !stub {
                continue;
            }
            let (is_fn, decl, methods, args) = match &row.kind {
                rut_core::binary::InstFnKind::Free { name, subst, .. } => {
                    (true, *name, Vec::new(), subst.clone())
                }
                rut_core::binary::InstFnKind::Method {
                    data, name, subst, ..
                } => (false, *data, vec![*name], subst.clone()),
                // a host thunk binds at mount; it is not an instantiation
                rut_core::binary::InstFnKind::HostThunk { .. } => continue,
            };
            mirror_seeds.push((
                spec.to_string(),
                rut_lir::check::InstRequest {
                    owner: program.interner.name(row.owner).to_string(),
                    decl,
                    args,
                    methods,
                    is_fn,
                },
            ));
        }
        let idx = self.programs.len();
        self.programs.push(program);
        self.requests.extend(mirror_seeds);
        let unit = Unit { idx, scope };
        self.done.insert(spec.to_string(), unit.clone());
        Some(unit)
    }

    /// The compile path: parse the module's source, resolve its uses,
    /// compile the unit, link it. The unit's text is its own source —
    /// every decl's origin IS this module, so no origin map exists.
    /// `scope` was assigned by the dispatcher
    /// before the deps ensured (the forward mapping a mounted owner
    /// binary needs).
    fn ensure_source(
        &mut self,
        spec: &str,
        module: &crate::session::Mounted,
        src: &str,
        is_decl: bool,
        scope: rut_core::ScopeId,
    ) -> Option<Unit> {
        // the unit's text: this module's source, then the mounted mod
        // files (phase 3 — each file keeps its own module scope; the
        // concatenation is the compilation's byte layout, the file
        // ranges attribute every decl to its module).
        let mut combined = src.to_string();
        let mut files: Vec<(u32, String)> = vec![(0, String::new())];
        for (path, m) in &module.mods {
            combined.push('\n');
            files.push((combined.len() as u32, path.clone()));
            combined.push_str(&m.text);
        }
        // a declaration-mode pkg (a `.d.rut` surface) is body-free — a
        // mod tree under it is incoherent (the children are bodies);
        // refuse loudly, compile flat
        if is_decl && !module.mods.is_empty() {
            self.diags.push(Diag::new(
                Span::new(0, 0),
                format!(
                    "`{spec}` is a declaration-mode pkg (`.d.rut`) and mounts {} file module(s) — \
                     surface files are body-free; move the `mod` tree under an implementation pkg",
                    module.mods.len()
                ),
            ));
            return None;
        }
        // the file layout BEFORE the parse: a failed parse's diags
        // attribute the same way (the file ranges are byte
        // arithmetic, text aside)
        let layout = mod_inputs_of(module, files);
        let mode = if is_decl { Mode::Decl } else { Mode::Impl };
        let parsed = parse_with_recover(combined.clone(), mode);
        if !parsed.ast().is_clean() {
            self.diags.extend(attribute_diags(
                parsed.ast().errors().to_vec(),
                spec,
                &layout,
            ));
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
        if !module.mods.is_empty() {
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
        // dep heads ensure; the own bindings ride the compile.
        let (uses, own_uses, foreign_reexports) =
            self.validate_qualified_uses(spec, parsed.ast(), &layout)?;
        // the pkg-rooted module path (`calc::math::sqrt(x)`) spells NO
        // use — the fully-qualified form is self-sufficient — so a
        // DECLARED dep that mounts a mod tree ensures beside the used
        // heads (its surface is the path's resolution input; the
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
                    uses.iter().all(|u| u != d)
                        // a back-edge (a dep mid-compile up the stack —
                        // the loose hand-world tables declare both ways)
                        // has no surface to offer yet; the real worlds
                        // are DAGs and never trip this
                        && !self.visiting.contains(d)
                        && self
                            .session
                            .resolve_use(spec, d, &self.root)
                            .ok()
                            .is_some_and(|m| !m.mods.is_empty())
                })
                .collect()
        };
        for dep in declared_trees {
            // the ensure's own refusals (a loud resolve error) fail the
            // unit; a tree the walk cannot build never reaches here
            self.ensure_use(spec, &dep)?;
            uses.push(dep);
        }
        // the mounted core tree rides every compilation unit: the name
        // prelude is exactly the primitive items, so primitive names
        // need no `use` (a `use core::{ .. }` statement stays legal but
        // redundant for them), while core's `pub` names bind only when
        // the module's use named them — the binding loops read each
        // row's ambient bit.
        if spec != "core"
            && self.session.resolve("core").is_ok()
            && !uses.iter().any(|u| u == "core")
        {
            uses.push("core".to_string());
        }

        // every dep links; its surface binds into this unit — the use
        // law gates each head first (declared, not merely mounted).
        // Each surface rides its mount key (`origin`, the owner
        // anchor) AND the spelled head (the per-file binding key).
        let mut bound: Vec<(rut_core::ScopeId, rut_core::binary::Surface, String, String)> =
            Vec::new();
        let mut bound_scopes = HashSet::new();
        for dep in &uses {
            let dep_unit = self.ensure_use(spec, dep)?;
            // the binding's origin spells the exporter's MOUNT KEY (the
            // canonical registration name — a bare head bridging to an
            // identity-keyed group anchors its instantiation requests
            // where the owner unit actually lives); bare mounts spell
            // themselves, so directory worlds bind unchanged
            let origin = self
                .session
                .resolve(dep)
                .map(|m| m.spec.clone())
                .unwrap_or_else(|_| dep.clone());
            if bound_scopes.insert(dep_unit.scope) {
                // the exporter's spec rides the binding
                bound.push((
                    dep_unit.scope,
                    self.programs[dep_unit.idx].surface.clone(),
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
        let dep_tables: Vec<(
            String,
            std::collections::BTreeMap<String, Vec<crate::mods::DeclRow>>,
        )> = uses
            .iter()
            .filter_map(|h| self.dep_mod_table(h).cloned().map(|t| (h.clone(), t)))
            .collect();

        // the validation parse hands straight to the compile — one
        // parse per unit, not one per pass over it (the pair artifact
        // carries the tree AND the normalized text its spans index)
        let out = crate::compile::compile_program_pre(
            parsed,
            spec,
            scope,
            &bound,
            true,
            &Seeds::none(),
            &layout,
            &own_uses,
            &foreign_reexports,
            &dep_tables,
            // the manifest gate's per-pkg key: read off THIS unit's own
            // manifest
            module.manifest.builtin.reflect,
            // the exemption marker: THIS unit is the engine-mounted
            // core tree (the identity the core-only gates key on)
            module.engine_core,
        );
        for r in &out.requests {
            self.requests.push((spec.to_string(), r.clone()));
        }
        for (decl, construct) in &out.template_failures {
            self.template_failures
                .push((spec.to_string(), decl.clone(), construct.clone()));
        }
        if !out.diags.is_empty() || out.program.is_none() {
            self.diags.extend(attribute_diags(out.diags, spec, &layout));
            if out.program.is_none() && self.diags.is_empty() {
                self.diags.push(Diag::new(
                    Span::new(0, 0),
                    format!("module `{spec}` produced no program"),
                ));
            }
            return None;
        }
        let program = out.program.unwrap();
        // the exact compile inputs, for the owner-side recompile a
        // consumer request triggers (seeds aside, the replay is verbatim
        // — same surface bindings, same text, same module layout)
        self.unit_src.insert(
            spec.to_string(),
            UnitSrc {
                text: combined,
                is_decl,
                bound,
                layout,
                own_uses,
                foreign_uses: foreign_reexports,
                builtin_reflect: module.manifest.builtin.reflect,
                engine_core: module.engine_core,
            },
        );
        let idx = self.programs.len();
        self.programs.push(program);
        let unit = Unit { idx, scope };
        self.done.insert(spec.to_string(), unit.clone());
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
        args: &[rut_core::types::TypeId],
        owner_scope: rut_core::ScopeId,
    ) -> std::collections::BTreeMap<(rut_core::ScopeId, u32), rut_core::types::RutType> {
        let mut out = std::collections::BTreeMap::new();
        let mut stack: Vec<rut_core::types::TypeId> = args.to_vec();
        while let Some(id) = stack.pop() {
            if id == u32::MAX {
                continue;
            }
            let s = rut_core::scope_of(id);
            if s == owner_scope {
                continue;
            }
            if s == rut_core::BOOT_SCOPE {
                continue;
            }
            let l = rut_core::local_of(id);
            if out.contains_key(&(s, l)) {
                continue;
            }
            let dense = prog.types.dense(id);
            let Some(row) = prog.types.types.get(dense as usize) else {
                continue;
            };

            out.insert((s, l), row.clone());
            match &row.kind {
                rut_core::types::TyKind::Array { elem } | rut_core::types::TyKind::Opt { elem } => {
                    stack.push(*elem)
                }
                rut_core::types::TyKind::Map { key, val } => {
                    stack.push(*key);
                    stack.push(*val);
                }
                rut_core::types::TyKind::Data { fields } => {
                    for f in fields {
                        stack.push(f.ty);
                    }
                }
                rut_core::types::TyKind::Fn { params, ret } => {
                    stack.extend_from_slice(params);
                    stack.push(*ret);
                }
                _ => {}
            }
        }
        out
    }
}

/// The dep heads one parsed unit's `use` statements name, in source
/// order, deduped. `path[0]` is the package — the dep the graph
/// ensures and binds; the mod-path segments behind it are the
/// qualified-use lanes' (validation walks the dep's tree, the binding
/// composes them onto the host mod rows). The OWN-PACKAGE lane is
/// excluded: a head the consumer's own package claims (its spec, or a
/// `mod` edge visible-walked from the use's file) is the
/// intra-package import — no package to ensure or declare; the
/// compile binds it through the layout. Silent: the compile's
/// validation owns the diagnostics, this is the ensure-list /
/// closure-check split. `layout` maps each use statement's span to
/// its file (the own walk's start).
pub(crate) fn dep_use_heads(
    session: &Session,
    spec: &str,
    root: &str,
    layout: &rut_lir::check::ModInputs,
    ast: &Ast,
) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for it in ast.root().items(ast) {
        let ItemRef::Use(uh) = it else {
            continue;
        };
        let u = uh.get(ast);
        let head = ast.name(u.path[0].ident).to_string();
        let from = layout.file_of(it.span(ast).lo).to_string();
        if session.resolve_use(spec, &head, root).is_err()
            && session.own_use_head(spec, &head, &from).is_some()
        {
            continue; // the intra-package lane — no package behind it
        }
        if !out.contains(&head) {
            out.push(head);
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
        .min_by_key(|(_, m)| m.as_str())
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

/// The file-module inputs a compilation resolves against (phase 3):
/// the concatenated text's file ranges plus the scope tree built from
/// the pkg's mounted module set — [`rut_lir::check::mod_tree_from`] is
/// the one law (each child's parent segment implies the edge; `mod`
/// vs `pub mod` rides the edge's vis).
pub(crate) fn mod_inputs_of(
    module: &crate::session::Mounted,
    files: Vec<(u32, String)>,
) -> rut_lir::check::ModInputs {
    // the mounted children's records ride their `ModSource` (the file
    // lane's root-relative path, the rows/archive lanes' directory
    // form); the ROOT names the root's OWN file: the entry's spelled
    // `type` (src-relative, the archive lane's root record shape),
    // else the body flavor's default (`mod.rut`/`mod.d.rut` — the
    // convention's own spelling when the manifest names none)
    let root_file: String = match module.entry.type_path.as_deref() {
        Some(tp) => {
            let rel = crate::bundle::src_rel(tp);
            rel.strip_prefix("src/").unwrap_or(&rel).to_string()
        }
        None => match &module.body {
            crate::session::MountedBody::Host { .. } => crate::decl::DECL_CHILD_FILE.to_string(),
            _ => "mod.rut".to_string(),
        },
    };
    let mut mod_files: std::collections::BTreeMap<String, Option<String>> = module
        .mods
        .iter()
        .map(|(path, m)| (path.clone(), Some(m.file.clone())))
        .collect();
    mod_files
        .entry(String::new())
        .or_insert_with(|| Some(root_file));
    rut_lir::check::ModInputs {
        files,
        scopes: rut_lir::check::mod_tree_from(
            module.mods.iter().map(|(path, m)| (path.as_str(), m.vis)),
        )
        .scopes,
        mod_files,
    }
}

/// Tag + rebase a compile's diags at the unit-append boundary: the
/// spans index the COMBINED text — the pkg's root file and its mod
/// children concatenated — so each diag reads its
/// file module off the layout (`ModInputs::file_of`: root file → the
/// spec, a child → `spec/path`) and rebases its span to file-local
/// bytes. A span-0 diag has no position to show and stays unattributed
/// (the graph-level refusals' shape).
pub(super) fn attribute_diags(
    diags: impl IntoIterator<Item = Diag>,
    spec: &str,
    layout: &rut_lir::check::ModInputs,
) -> Vec<Diag> {
    diags
        .into_iter()
        .map(|mut d| {
            if d.span.lo == 0 && d.span.hi == 0 {
                return d;
            }
            let path = layout.file_of(d.span.lo);
            let start = layout
                .files
                .iter()
                .rev()
                .find(|(s, _)| *s <= d.span.lo)
                .map(|(s, _)| *s)
                .unwrap_or(0);
            d.span = Span::new(
                d.span.lo.saturating_sub(start),
                d.span.hi.saturating_sub(start),
            );
            if path.is_empty() {
                d.in_file(spec)
            } else {
                d.in_file(format!("{spec}/{path}"))
            }
        })
        .collect()
}

impl GraphCompiler<'_> {
    /// The use statements validate against the DEPS' mounted trees
    /// (phase 3): `use dep::a::b::{C}` walks `a::b` — each segment must
    /// be a `pub mod` of the dep (a plain `mod` is invisible from
    /// outside the package), and each leaf name must be a `pub` decl of
    /// the walked module. Flat uses (`use dep::{A,B}` / `use dep::A;`)
    /// validate each leaf against the dep's ROOT module — the surface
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
    /// here would be a trap). Answers the dep heads to ensure plus the
    /// validated own bindings (`(importing file, name)` → target
    /// module) — `None` = diagnosed, the unit fails.
    fn validate_qualified_uses(
        &mut self,
        spec: &str,
        ast: &Ast,
        layout: &rut_lir::check::ModInputs,
    ) -> Option<IfaceRespell> {
        let dep_heads = dep_use_heads(self.session, spec, &self.root, layout, ast);
        let mut dep_heads = dep_heads;
        // the manifest gate's per-pkg key: THIS unit's own manifest —
        // the re-export origin gate reads it (the row that carries the
        // capability is the declared door, whatever spelling imports
        // it)
        let reflect_declared = self
            .session
            .resolve(spec)
            .map(|m| m.manifest.builtin.reflect)
            .unwrap_or(false);
        // the core-only exemptions' identity key: THIS unit is the
        // engine-mounted core tree (the marker the embedded
        // constructors set — never the user-controlled spec string)
        let engine_mounted = self
            .session
            .resolve(spec)
            .map(|m| m.engine_core)
            .unwrap_or(false);
        let mut ok = true;
        let mut own_uses: Vec<(String, String, String)> = Vec::new();
        // law 3's cross-package hand-off: an own module's `pub use` of a
        // DEPENDENCY name is a surface row of the re-exporter; a
        // consumer in the same package binds it from the dependency's
        // surface (the row's path names the target's exporting spelling,
        // never a path to chase across the boundary)
        let mut foreign_reexports: Vec<(String, String, Vec<String>)> = Vec::new();
        // a cycle is one fact of the re-export graph, not one per use
        // line that walks into it — the first use line reports it; the
        // set keys by the walked SPELLING, so every independent cycle
        // is named once (one latch per unit would silence the second)
        let mut cycle_reported: BTreeSet<String> = BTreeSet::new();
        let session = self.session;
        for it in ast.root().items(ast).to_vec() {
            let ItemRef::Use(uh) = it else {
                continue;
            };
            let un = uh.get(ast);
            let (path, names) = (&un.path, &un.names);
            let head_text = ast.name(path[0].ident).to_string();
            let span = it.span(ast);
            // the importing file's mod path — the own walk starts here
            let from = layout.file_of(span.lo).to_string();
            // the head's two namespaces: the mounted+declared dep
            // (today's law) and the own package. Neither answers →
            // today's resolve shapes; both → the loud ambiguity.
            let dep = session.resolve_use(spec, &head_text, &self.root).ok();
            let own_head = session.own_use_head(spec, &head_text, &from);
            if dep.is_none() && own_head.is_none() {
                let e = session
                    .resolve_use(spec, &head_text, &self.root)
                    .unwrap_err();
                // the use's own span: the refusal is written at the
                // line it was spelled (the ambiguity branch's shape)
                self.diags.extend(attribute_diags(
                    vec![Diag::new(span, e.to_string())],
                    spec,
                    layout,
                ));
                ok = false;
                continue;
            }
            if let (Some(_), Some(target)) = (&dep, &own_head) {
                let what = if target.is_empty() {
                    "this package's own name (the root module)".to_string()
                } else {
                    format!(
                        "this package's own module `{head_text}` ({})",
                        layout.display(target),
                    )
                };
                // the use statement's span indexes the combined text —
                // attribute it like every compile diag
                self.diags.extend(attribute_diags(
                    vec![Diag::new(
                        span,
                        format!(
                            "`{head_text}` names both the declared dependency `{head_text}` and {what} — \
                             the use path is ambiguous; rename one of the two",
                        ),
                    )],
                    spec,
                    layout,
                ));
                ok = false;
                continue;
            }
            let Some(pkg) = dep else {
                // ---- the own-package lane ----
                // the interior segments walk child mods (`mod_walk` —
                // the compiler's own qualified walk; edges are
                // intra-package namespaces, the LEAF visibility-gates)
                let start = own_head.expect("own lane checked above");
                let segs_txt: Vec<&str> = path[1..].iter().map(|seg| ast.name(seg.ident)).collect();
                let at = match rut_lir::check::mod_walk(layout, &start, &segs_txt) {
                    Ok(at) => at,
                    Err((i, cur)) => {
                        // attributed like every compile diag: the
                        // arrow names the use line
                        self.diags.extend(attribute_diags(
                            vec![Diag::new(
                                span,
                                format!(
                                    "`{}` is not a module under `{}` — only `mod` children \
                                     extend a qualified path",
                                    segs_txt[i],
                                    if cur.is_empty() {
                                        head_text.as_str()
                                    } else {
                                        cur.as_str()
                                    },
                                ),
                            )],
                            spec,
                            layout,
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
                let walked_name = |at: &str| -> String {
                    if at.is_empty() {
                        spec.to_string()
                    } else {
                        at.replace('/', "::")
                    }
                };
                let mut bad: Vec<Diag> = Vec::new();
                {
                    let Some(table) = self.dep_mod_table(spec) else {
                        continue;
                    };
                    let Some(rows) = table.get(&at) else { continue };
                    for n in names {
                        let text = ast.name(n.ident);
                        match rows.iter().find(|d| d.name == text) {
                            None => {
                                // the name may still live in a sibling
                                // module of this package — the hint
                                // names it (first hit, mod-path order)
                                let home = table
                                    .iter()
                                    .filter(|(m, _)| m.as_str() != at.as_str())
                                    .find(|(_, rows)| rows.iter().any(|d| d.name == text))
                                    .map(|(m, _)| walked_name(m));
                                let hint = match home {
                                    Some(h) => format!(" (declared in module `{h}`)"),
                                    None => String::new(),
                                };
                                bad.push(Diag::new(
                                    span,
                                    format!(
                                        "`{}` has no `{text}` — unknown import{hint}",
                                        walked_name(&at),
                                    ),
                                ));
                            }
                            Some(d) if d.kind == crate::mods::DeclKind::Mod => {
                                let mut fix = String::new();
                                for seg in path {
                                    fix.push_str(ast.name(seg.ident));
                                    fix.push_str("::");
                                }
                                bad.push(Diag::new(
                                    span,
                                    format!(
                                        "`{text}` is a module of this package — a module is not \
                                         imported; walk it: `use {fix}{text}::{{ .. }}`"
                                    ),
                                ));
                            }
                            Some(d) if !rut_lir::check::vis_crosses(&from, &at, d.vis) => {
                                bad.push(Diag::new(
                                    span,
                                    format!(
                                        "`{text}` is not visible from `{}` — mark it `pub` \
                                         (or `pub(pkg)`) in `{}`",
                                        layout.display(&from),
                                        layout.display(&at),
                                    ),
                                ));
                            }
                            // a re-export row NAMES its target: follow
                            // the edge (law 5's one walk) to the
                            // DECLARING module — the six binding
                            // consumers then resolve it exactly as a
                            // direct leaf. A cycle refuses; an edge
                            // that leaves the package is the surface's
                            // (law 3: the dep's surface binds it).
                            Some(d) if d.kind == crate::mods::DeclKind::Use => {
                                let row = |m: &str, n: &str| -> Option<Vec<String>> {
                                    table
                                        .get(m)?
                                        .iter()
                                        .find(|r| {
                                            r.name == n && r.kind == crate::mods::DeclKind::Use
                                        })
                                        .and_then(|r| r.path.clone())
                                };
                                match rut_lir::check::reexport_edge(layout, spec, row, &at, text) {
                                    rut_lir::check::ReexportEdge::Declaring(target) => {
                                        own_uses.push((from.clone(), text.to_string(), target));
                                    }
                                    rut_lir::check::ReexportEdge::Foreign(head) => {
                                        // the row's full path is the target's
                                        // exporting spelling: its head is the
                                        // dependency, its interior the walked
                                        // module — the surface lane binds it
                                        let path = d.path.clone().unwrap_or_else(|| {
                                            vec![head.clone(), text.to_string()]
                                        });
                                        if !dep_heads.contains(&head) {
                                            dep_heads.push(head);
                                        }
                                        foreign_reexports.push((
                                            from.clone(),
                                            text.to_string(),
                                            path,
                                        ));
                                    }
                                    rut_lir::check::ReexportEdge::Cycle(chain) => {
                                        let spelling = cycle_spelling(&chain);
                                        if cycle_reported.insert(spelling) {
                                            let through = chain
                                                .iter()
                                                .map(|m| format!("`{m}`"))
                                                .collect::<Vec<_>>()
                                                .join(" -> ");
                                            bad.push(Diag::new(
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
                                own_uses.push((from.clone(), text.to_string(), at.clone()));
                            }
                        }
                    }
                }
                if !bad.is_empty() {
                    // the use statement's span indexes the combined text
                    // — attribute it like every compile diag (the
                    // renderer spells `--> file:line:col` off it)
                    self.diags.extend(attribute_diags(bad, spec, layout));
                    ok = false;
                }
                continue;
            };
            // the dep lane: the head is a mounted, declared dep — the
            // nameability gate already answered above
            let dep_name = head_text;
            // the manifest gate (the read-the-table capability):
            // `core::reflect` resolves only where the importing pkg's
            // own manifest declares `builtin.reflect` — reflection
            // reads the linked program's whole table, so the
            // capability is declared at the import, reviewable as one
            // manifest diff. Source-compile only, never the wire: a
            // compiled artifact already carries the calls, and a
            // declaring dep's own units pass on their own manifest.
            if dep_name == crate::core::CORE_PKG
                && !self
                    .session
                    .resolve(spec)
                    .map(|m| m.manifest.builtin.reflect)
                    .unwrap_or(false)
                && (path[1..].iter().any(|seg| ast.name(seg.ident) == "reflect")
                    || names.iter().any(|n| ast.name(n.ident) == "reflect"))
            {
                self.diags.extend(attribute_diags(
                    vec![Diag::new(span, REFLECT_GATE_MSG)],
                    spec,
                    layout,
                ));
                ok = false;
                continue;
            }
            // the core_host reflect family's namespace law (the use
            // line): the raw identity rows are engine plumbing — the
            // spelling is core/core_host's alone, flag or no flag (the
            // manifest gate governs core::reflect; this governs
            // core_host's family)
            if dep_name == crate::core::CORE_HOST_PKG
                && !engine_mounted
                && names
                    .iter()
                    .any(|n| ast.name(n.ident).starts_with("reflect_"))
            {
                self.diags.extend(attribute_diags(
                    vec![Diag::new(span, CORE_HOST_ROWS_MSG)],
                    spec,
                    layout,
                ));
                ok = false;
                continue;
            }
            if path.len() < 2 {
                // the flat spelling — each leaf must be a decl of the
                // dep's root module: a fn/const/type/struct row binds
                // flat, a `mod` row binds the MODULE name (the
                // qualified forms `math::sqrt(x)`/`math::PI` resolve
                // through it). The gate names only what the dep never
                // declared: visibility stays the binding's business
                // exactly as today — a private row keeps importing, and
                // what the surface never exported keeps failing at its
                // use site. A compiled dep's decls ride its binary (the
                // binding gate answers), and an undeclared head keeps
                // its D5 shape at the binding.
                if !self.dep_rows_readable(&dep_name) {
                    continue;
                }
                let mut bad: Vec<Diag> = Vec::new();
                // the re-export rows' leaves — the origin gate runs
                // them OFF the table borrow (the resolution walks the
                // dep tables through the same &mut cache)
                let mut use_rows: Vec<(String, Vec<String>)> = Vec::new();
                {
                    let Some(table) = self.dep_mod_table(&dep_name) else {
                        continue;
                    };
                    // no root rows to read (a hand-built host surface
                    // like `core` collects no root unit) — nothing
                    // validates here
                    let Some(rows) = table.get("") else { continue };
                    for n in names {
                        let text = ast.name(n.ident);
                        match rows.iter().find(|d| d.name == text) {
                            None if dep_name == crate::core::CORE_PKG => {
                                bad.push(Diag::new(
                                    span,
                                    format!("`{text}` is not part of `core`'s exported surface"),
                                ));
                            }
                            None => bad.push(Diag::new(
                                span,
                                format!("`{dep_name}` has no `{text}` — unknown import"),
                            )),
                            // a `pub use` row: the origin gate is the
                            // law — a row whose resolved path roots in
                            // core's reflect module IS the capability,
                            // whatever spelling imports it
                            Some(d) if d.kind == crate::mods::DeclKind::Use => {
                                if let Some(p) = d.path.clone() {
                                    use_rows.push((text.to_string(), p));
                                }
                            }
                            Some(_) => {}
                        }
                    }
                }
                if !reflect_declared {
                    for (_, p) in &use_rows {
                        if self.row_roots_in_reflect(p, 0) {
                            bad.push(Diag::new(span, REFLECT_GATE_MSG));
                        }
                    }
                }
                if !bad.is_empty() {
                    // the use statement's span indexes the combined text
                    // — attribute it like every compile diag (the
                    // renderer spells `--> file:line:col` off it)
                    self.diags.extend(attribute_diags(bad, spec, layout));
                    ok = false;
                }
                continue;
            }
            // the nameability gate already answered: `pkg` is the
            // declared dep the head resolved to. Mod-path validation
            // walks only declared heads.
            // walk the mod path, one `pub mod` edge per segment — the
            // shared law [`rut_lir::check::mod_walk_pub`] is the one
            // home (the dep's scope tree rides in; `Err` names the
            // failing index and WHY, the walked path rebuilding from
            // the segments before it)
            let dep_tree = crate::graph::mod_inputs_of(pkg, Vec::new());
            let segs_txt: Vec<&str> = path[1..].iter().map(|seg| ast.name(seg.ident)).collect();
            let at = match rut_lir::check::mod_walk_pub(&dep_tree, "", &segs_txt) {
                Ok(at) => at,
                Err((i, miss)) => {
                    let seg_text = segs_txt[i];
                    let walked = segs_txt[..i].join("/");
                    match miss {
                        rut_lir::check::PubMiss::NotModule if dep_tree.is_flat() => {
                            self.diags.push(Diag::new(
                                Span::new(0, 0),
                                format!(
                                    "`{seg_text}` is not a module of `{dep_name}` — `{dep_name}` is a flat package; \
                                     its names bind flat: `use {dep_name}::{{ .. }}`"
                                ),
                            ));
                        }
                        rut_lir::check::PubMiss::NotModule => {
                            self.diags.push(Diag::new(
                                Span::new(0, 0),
                                format!(
                                    "`{seg_text}` is not a module of `{dep_name}` — no `mod {seg_text};` under {} \
                                     (`use {dep_name}::..` walks the dep's mounted `mod` tree)",
                                    dep_tree.display(&walked),
                                ),
                            ));
                        }
                        rut_lir::check::PubMiss::NotPub => {
                            self.diags.push(Diag::new(
                                Span::new(0, 0),
                                format!(
                                    "`{seg_text}` is not visible from outside the package (`mod`, not `pub mod`) — \
                                     spell `pub mod {seg_text};` in `{dep_name}`'s {} to widen it",
                                    dep_tree.display(&walked),
                                ),
                            ));
                        }
                    }
                    ok = false;
                    continue;
                }
            };
            // the leaf names: each must be a `pub` decl of the walked
            // module (when the dep's rows are readable — a source body
            // and a host surface both carry their text; a compiled
            // unit's decls ride its binary, the binding gate answers)
            let rows_readable = self.dep_rows_readable(&dep_name);
            // the verdicts compute under the table borrow, then diagnose;
            // re-export leaves defer their origin gate to the same
            // off-borrow pass
            let mut verdicts: Vec<Option<String>> = Vec::new();
            let mut use_rows: Vec<(String, Vec<String>)> = Vec::new();
            {
                let Some(table) = self.dep_mod_table(&dep_name) else {
                    continue;
                };
                let Some(rows) = table.get(&at) else { continue };
                if rows.is_empty() && !rows_readable {
                    continue; // a compiled unit's decls are its binary's
                }
                for n in names {
                    let text = ast.name(n.ident);
                    match rows.iter().find(|d| d.name == text) {
                        None => verdicts.push(Some(format!(
                            "`{text}` is not declared in `{dep_name}`'s module `{at}` ({})",
                            dep_tree.display(&at),
                        ))),
                        Some(d) if d.vis != Vis::Pub => verdicts.push(Some(format!(
                            "`{text}` in `{dep_name}::{}` is not `pub` — only `pub` names cross packages",
                            at.replace('/', "::"),
                        ))),
                        // a `pub use` row: the origin gate is the law
                        // (same as the flat lane's)
                        Some(d) if d.kind == crate::mods::DeclKind::Use => {
                            if let Some(p) = d.path.clone() {
                                use_rows.push((text.to_string(), p));
                            }
                        }
                        Some(_) => verdicts.push(None),
                    }
                }
            }
            if !reflect_declared {
                for (_, p) in &use_rows {
                    if self.row_roots_in_reflect(p, 0) {
                        verdicts.push(Some(REFLECT_GATE_MSG.to_string()));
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

    /// The manifest gate's re-export half, resolved: does a `pub use`
    /// row's spelled path root in core's `reflect` module — directly,
    /// or through an intermediate pkg's own re-export (the head names
    /// another pkg whose row resolves the edge one hop further; cycles
    /// die at the dep composition, the depth cap is defensive)? The
    /// caller keys it on the importing unit's own `builtin.reflect`.
    fn row_roots_in_reflect(&mut self, path: &[String], depth: usize) -> bool {
        if depth > 8 || path.len() < 2 {
            return false;
        }
        if path[0] == crate::core::CORE_PKG {
            return path[1] == "reflect";
        }
        let Some(table) = self.dep_mod_table(&path[0]) else {
            return false;
        };
        let Some(rows) = table.get("") else {
            return false;
        };
        let Some(d) = rows.iter().find(|d| d.name == path[1]) else {
            return false;
        };
        if d.kind != crate::mods::DeclKind::Use {
            return false;
        }
        let Some(p) = d.path.clone() else {
            return false;
        };
        self.row_roots_in_reflect(&p, depth + 1)
    }

    /// The dep's per-module decl rows (parsed once per spec — the
    /// consumers share it). A `MountedBody::Host` dep collects from its
    /// root surface + mounted tree (the body carries `root_surface`,
    /// the pkg carries `mods`), so a qualified-use leaf naming a host
    /// row validates against the path-carrying rows.
    fn dep_mod_table(
        &mut self,
        spec: &str,
    ) -> Option<&std::collections::BTreeMap<String, Vec<crate::mods::DeclRow>>> {
        if !self.dep_decls.contains_key(spec) {
            let pkg = self.session.resolve(spec).ok()?;
            let (set, problems) = crate::mods::collect_module_set(spec, pkg);
            let table: std::collections::BTreeMap<String, Vec<crate::mods::DeclRow>> =
                set.units.into_iter().map(|u| (u.path, u.decls)).collect();
            self.dep_problems.insert(spec.to_string(), problems);
            self.dep_decls.insert(spec.to_string(), table);
        }
        self.dep_decls.get(spec)
    }

    /// The dep collection's loud half for `spec` — the same single
    /// parse `dep_mod_table` pays for (the table rides the same cache),
    /// so an ensured unit and its consumers never parse the pkg twice
    /// for the same rows.
    fn dep_mount_problems(&mut self, spec: &str) -> Option<Vec<String>> {
        if !self.dep_decls.contains_key(spec) {
            // fill both halves in one collection (the quiet-table path
            // re-derives nothing)
            let pkg = self.session.resolve(spec).ok()?;
            let (set, problems) = crate::mods::collect_module_set(spec, pkg);
            let table: std::collections::BTreeMap<String, Vec<crate::mods::DeclRow>> =
                set.units.into_iter().map(|u| (u.path, u.decls)).collect();
            self.dep_problems.insert(spec.to_string(), problems.clone());
            self.dep_decls.insert(spec.to_string(), table);
            return Some(problems);
        }
        self.dep_problems.get(spec).cloned()
    }

    /// Does the dep's decl text ride the pkg (a source body or a host
    /// surface)? Its per-module rows are then collectible — the leaf
    /// gate runs. A compiled unit's rows ride its binary instead.
    fn dep_rows_readable(&self, spec: &str) -> bool {
        self.session
            .resolve(spec)
            .map(|m| {
                matches!(
                    m.body,
                    crate::session::MountedBody::Source { .. }
                        | crate::session::MountedBody::Host { .. }
                )
            })
            .unwrap_or(false)
    }
}
