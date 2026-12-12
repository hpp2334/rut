//! The run chain — the fluent composition of ONE run:
//! **`Session::builder()` → `Compiled` → `Vm`**.
//!
//! The composed world is bundles + host bodies (L6 — the pipeline
//! stages stay internal). Bundles ride the compose door,
//! [`SessionBuilder::bundle`] — the frozen program ([`Bundle::parse`]
//! over packed source-zip bytes, or `Bundle::builder()`) mounts whole,
//! its root claiming the entrypoint; host bodies ride
//! [`SessionBuilder::host`] (`rut_vm::HostPkg`), the ONE non-bundle
//! door because functions are not program data.
//!
//! ```ignore
//! let bundle = rut_driver::Bundle::parse(&bytes)?;   // the source zip
//! let compiled = rut_driver::Session::builder()
//!     .bundle(bundle)                                // the whole program mounts
//!     .host(rut_std::math::pkg())                    // the host bodies
//!     .build()
//!     .compile()?;
//! let mut vm = Vm::new_from_compiled(compiled)?.build()?;
//! ```
//!
//! Ephemeral source rides a source bundle: `Bundle::builder()`
//! composes one — assembly only, never compiles; the run compiles the
//! member when it is offered. First offer wins: a pkg whose name is
//! already offered is ignored.
//!
//! The `.compile()` law, in order:
//! 1. any deferred offer refusal surfaces (an archive that decoded at
//!    `Bundle::parse` but failed its per-world mount — a scope-ledger
//!    mismatch, an ambiguous identity rebind);
//! 2. auto-offer the toolchain's builtin tree (`builtin`) UNLESS a pkg of that
//!    name was offered (first-pkg-wins override; the §0.14 law made
//!    literal);
//! 3. close the world, mount rows — the offered pkgs mount into the
//!    engine's mount table (`rut_compiler::session::Session`);
//! 3. the host registry: every `.host(..)` pkg installs against the
//!    rows snapshot (the context is internal now — a wiring drift is
//!    the loud panic, exactly as before);
//! 4. the closure check — every `use` name in every offered source
//!    resolves AND is declared by its consumer (the D5 nameability
//!    law: mounted-but-undeclared refuses, unmounted keeps NoModule);
//!    a miss is [`RunError`], carrying the resolver's own diagnostic;
//! 5. parse → check → LIR → instantiate → link. The graph walk
//!    instantiates every consumer request against its owner (template
//!    monomorphization, ledger lookups, repr refolds), then the merge
//!    links — scope resolution, relocation, arithmetic only. Verify is
//!    the load gate: the final pass AFTER link, run by the VM's builder
//!    (`Vm::builder()…build()`) — no embedder call. Shape/closure
//!    failures are `Err(RunError)`; compile diagnostics ride INSIDE
//!    [`Compiled::graph`] exactly as they always did.

use std::collections::BTreeMap;

use rut_ast::parser::Mode;

pub use crate::program::Bundle;
use rut_compiler::compile::ir_dump_of;
use rut_compiler::graph::{compile_graph, GraphOutput};
use rut_compiler::{Mounted, MountedBody};

// the mount act's staging half — source-zip bytes in, the engine's
// staged rows out ([`stage_srczip`; the row vocabulary is
// `rut_compiler`'s public input face)
pub(crate) mod mount;
pub(crate) use mount::stage_srczip;

/// A walk's yield: the pkgs in the closure (root included) and the
/// root package's name — mount them to a run through [`RutRun::mount`], one
/// pkg at a time (or offer a whole [`Bundle`] with [`RutRun::pkg`]).
#[derive(Clone, Debug)]
pub(crate) struct Walk {
    pub pkgs: Vec<Mounted>,
    pub pkg_name: String,
}

/// What one offer IS — the classification of the offered package, the
/// same lib/host pair the manifest `type` field spells. Kinds as
/// variants, not methods. Crate-internal: the public door is
/// `SessionBuilder::bundle(..)` (a whole program) + `.host(..)` (the
/// bodies).
#[allow(clippy::large_enum_variant)]
// the payloads ARE the enum: whole program values move as values
// through the graph — boxing would churn every construction/match
// for a size win the graph never sees
pub(crate) enum Offer<'a> {
    /// A rut package: a parsed source program (`Bundle::parse` — the
    /// packed source zip) or an in-memory source member
    /// (`Bundle::builder()` — assembled, never compiled; the run
    /// compiles it when offered).
    Lib(&'a Bundle),
    /// Host bodies — the embedding Rust's own rows
    /// (`rut_vm::HostPkg`), installed against the rows snapshot at
    /// `.compile()`.
    Host(rut_vm::HostPkg),
}

impl<'a> From<&'a Bundle> for Offer<'a> {
    fn from(bundle: &'a Bundle) -> Offer<'a> {
        Offer::Lib(bundle)
    }
}

impl<'a> From<rut_vm::HostPkg> for Offer<'a> {
    fn from(pkg: rut_vm::HostPkg) -> Offer<'a> {
        Offer::Host(pkg)
    }
}

/// Why a run refused to compose or compile: a shape failure (a bad
/// package name, a missing entrypoint) or a closure failure (a `use`
/// name nothing offered resolves). The message IS the diagnostic —
/// the resolver's and the manifest grammar's own texts ride inside.
/// Compile diagnostics are NOT here: they live on
/// [`Compiled::graph`] as always.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RunError {
    pub msg: String,
}

impl RunError {
    pub fn law(msg: impl Into<String>) -> RunError {
        RunError { msg: msg.into() }
    }
}

impl std::fmt::Display for RunError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.msg)
    }
}

impl std::error::Error for RunError {}

/// A composed, compiled run: the linked graph (diags inside — check
/// [`GraphOutput::diags`] before trusting [`GraphOutput::program`]) and
/// the host registry every `.host(..)` pkg installed. Feeds the VM:
/// `Vm::new_from_compiled(compiled)?.build()`.
pub struct Compiled {
    pub graph: GraphOutput,
    pub hosts: rut_vm::interp::HostRegistry,
}

impl std::fmt::Debug for Compiled {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        // the registry's rows are raw code pointers — Debug spells the
        // shape, never the bytes
        f.debug_struct("Compiled")
            .field("diags", &self.graph.diags.len())
            .field("program", &self.graph.program.is_some())
            .field("hosts", &true)
            .finish()
    }
}

impl Compiled {
    /// The IR dump — the record's own door (callers reached into
    /// `graph.program` themselves). Empty when the compile produced no
    /// linked program (the diags say why).
    pub fn ir_dump(&self) -> String {
        self.graph
            .program
            .as_ref()
            .map(|p| ir_dump_of(&p.funcs, &p.interner))
            .unwrap_or_default()
    }
}

/// The seam: a compiled run hands its parts to the VM. Unset limits on
/// the builder side mean `Limits::default()` — uncapped, the mechanism
/// law — so a compiled run carries no budget opinion of its own.
impl rut_vm::IntoVmParts for Compiled {
    fn into_vm_parts(self) -> Result<rut_vm::VmParts, rut_vm::VmError> {
        let program = self.graph.program.ok_or_else(|| {
            rut_vm::VmError::new(
                "no program — the compile failed; the diagnostics are on Compiled::graph",
            )
        })?;
        Ok(rut_vm::VmParts {
            program: std::rc::Rc::new(program),
            limits: rut_vm::interp::Limits::default(),
            hosts: self.hosts,
        })
    }
}

/// The fluent run builder — `RutRun::new()`. Crate-internal since the
/// seal: the compose door is `Session::builder()`, the program value
/// is `Bundle` — this chain is the door's own machinery.
#[derive(Default)]
pub(crate) struct RutRun {
    pkgs: BTreeMap<String, Mounted>,
    host_pkgs: Vec<rut_vm::HostPkg>,
    entrypoint: Option<String>,
}

/// The mounted host pkgs' declared rows, partitioned by registration
/// scope — the run chain's distillation of its mount knowledge into
/// the vm-side value `HostRegistry::install_host_pkg`
/// checks against. (Was the engine-side mount table's method; the VM
/// vocabulary cannot cross into the pure compiler, so the walk lives
/// beside its only callers.) One walk replaces the whole helper family:
/// scope = spec (the registration naming has no override), each row
/// carries its `(params, ret)` keyed by its scope-relative name
/// (`name` at the root, `path::name` under a module — the full
/// registration string is `scope::<rel>`), and async rows expand
/// into their family (`__start` params→opaque, `__yield`
/// opaque,opaque→i32, `__take` opaque→ret, `__cancel` opaque→nil)
/// onto that same qualified name, exactly as
/// `register_async!`'s emitter spells them. Snapshot semantics:
/// build once per boot lane; rebuild if mounts change after.
pub(crate) fn host_pkg_context<'a>(
    modules: impl Iterator<Item = (&'a String, &'a Mounted)>,
) -> rut_vm::interp::HostPkgContext {
    use rut_ir::types::{TY_I32, TY_NIL, TY_OPAQUE};
    let mut ctx = rut_vm::interp::HostPkgContext::default();
    for (spec, m) in modules {
        let MountedBody::Host { host_funcs, .. } = &m.body else {
            continue; // only host bodies declare host rows
        };
        // the registration scope is the pkg's BARE name (the same
        // spelling `ensure_host` registers under — an identity-
        // keyed group's rows land where the embedder's registry
        // spells them)
        let scope = crate::bundle::mount_name(spec);
        for row in host_funcs {
            let rel = row.rel_name();
            ctx.declare(scope, &rel, row.params.clone(), row.ret);
            if !row.is_async {
                continue;
            }
            // the row family (the weave's wire, phase 4): start
            // answers the state cell (the Completer box, `opaque`),
            // yield is the resumption probe, take marshals the
            // answer through the decl's own return type, cancel is
            // the best-effort abort arm
            ctx.declare(
                scope,
                &format!("{rel}__start"),
                row.params.clone(),
                TY_OPAQUE,
            );
            ctx.declare(
                scope,
                &format!("{rel}__yield"),
                vec![TY_OPAQUE, TY_OPAQUE],
                TY_I32,
            );
            ctx.declare(scope, &format!("{rel}__take"), vec![TY_OPAQUE], row.ret);
            ctx.declare(scope, &format!("{rel}__cancel"), vec![TY_OPAQUE], TY_NIL);
        }
    }
    ctx
}

/// The distillation over a staged pkg list (the
/// `Bundle::expected_host_fns` lane): dedup last-wins by mount key
/// over the engine's mount table, the builtin filter applied, then
/// the same walk.
pub(crate) fn host_pkg_ctx(pkgs: &[Mounted]) -> rut_vm::interp::HostPkgContext {
    let mut session = rut_compiler::session::Session::new();
    for pkg in pkgs {
        // the toolchain's own names are the engine's: the identity law
        // (the mount lane's) applies at the distillation door too — the
        // engine's own bytes ADOPT the marker; a forged variant (its
        // fingerprint diverges) never distills, so its rows can never
        // install themselves as the pre-bound core_host family
        let mut pkg = pkg.clone();
        crate::builtin::adopt_engine_marker(&mut pkg);
        if !pkg.engine_core && (pkg.spec == crate::builtin::BUILTIN_PKG) {
            continue;
        }
        let _ = session.mount(pkg);
    }
    host_pkg_context(session.modules())
}

impl RutRun {
    /// The chain's head — the compose door's own machinery.
    pub(crate) fn new() -> RutRun {
        RutRun::default()
    }

    /// Offer a pkg — the ONE offering verb, over the [`Offer`]
    /// classification: `&Bundle` (a parsed source program, or a source
    /// member from `Bundle::builder()`) coerces to [`Offer::Lib`], a
    /// `rut_vm::HostPkg` to [`Offer::Host`]. Walked pkg data rides the
    /// data door, [`RutRun::mount`].
    ///
    /// FIRST OFFER WINS: a pkg whose name is already offered is
    /// ignored — the embedder's (or the chain's) earlier mount
    /// outranks the later one, exactly the walk's law.
    pub(crate) fn pkg<'a>(mut self, pkg: impl Into<Offer<'a>>) -> Self {
        match pkg.into() {
            Offer::Lib(bundle) => {
                let walk = bundle.walk();
                for p in walk.pkgs {
                    self.pkgs.entry(p.spec.clone()).or_insert(p);
                }
            }
            Offer::Host(hp) => self.host_pkgs.push(hp),
        }
        self
    }

    /// Mount one walked pkg — the DATA door beside the [`Offer`]
    /// classification: the walks' yield (the pack flow's discovery
    /// engine, [`crate::run::Walk`]) and the hand mounts' builder shape
    /// (`Mounted::source(..).manifest(..)`, `Mounted::host(..)`)
    /// enter the run here — whole program values (a parsed [`Bundle`],
    /// an assembled source member) offer through [`RutRun::pkg`]
    /// instead. First offer wins, exactly like the classification.
    pub(crate) fn mount(mut self, pkg: Mounted) -> Self {
        self.pkgs.entry(pkg.spec.clone()).or_insert(pkg);
        self
    }

    /// The root pkg — the graph compiles it and its transitive uses.
    pub(crate) fn entrypoint(mut self, name: &str) -> Self {
        self.entrypoint = Some(name.to_string());
        self
    }

    /// The terminal step: validate + compile (the law in the module
    /// docs). `Ok` always carries a [`Compiled`]; check
    /// `Compiled::graph.diags` for the compile's own diagnostics.
    pub(crate) fn compile(self) -> Result<Compiled, RunError> {
        let RutRun {
            pkgs,
            host_pkgs,
            entrypoint,
        } = self;
        // 1. auto-offer the toolchain's builtin tree unless the embedder
        //    offered the same name (first-pkg-wins override): `builtin` is
        //    the one engine surface compiled once per session
        let mut pkgs = pkgs;
        if !pkgs.contains_key(crate::builtin::BUILTIN_PKG) {
            pkgs.insert(
                crate::builtin::BUILTIN_PKG.to_string(),
                crate::builtin::builtin_pkg(),
            );
        }
        // 2. close the world, mount rows — the engine marker adopts
        //    at the mount lane (the byte-identity law lives beside the
        //    embedded tree), then the engine's table holds the rows
        let mut session = rut_compiler::session::Session::new();
        for (name, pkg) in pkgs {
            let mut pkg = pkg;
            crate::builtin::adopt_engine_marker(&mut pkg);
            session
                .register_module(&name, pkg)
                .map_err(|e| RunError::law(e.to_string()))?;
        }
        // 3. HostRegistry + install every `.host(..)` pkg against the rows
        //    snapshot (a wiring drift panics — the contract, unchanged)
        let ctx = host_pkg_context(session.modules());
        let mut hosts = rut_vm::interp::HostRegistry::new();
        for hp in host_pkgs {
            hosts.install_host_pkg(&ctx, hp);
        }
        // 4. the closure check — every `use` name resolves AND is
        //    declared (the load-lane gate 7, now the run's law; the
        //    nameability half is D5's). A source that does not parse
        //    stays out of this check; the compile reports it. The
        //    entrypoint read is hoisted above the check: the root spec
        //    is the dev arm's key (only the ROOT may name its
        //    `dev-deps`), so it must be known here.
        let root = entrypoint.ok_or_else(|| {
            RunError::law("no entrypoint — .bundle(..) a rooted program to name the root pkg")
        })?;
        if session.resolve(&root).is_err() {
            return Err(RunError::law(format!(
                "entrypoint `{root}` is not offered — .pkg(..)/.mount(..) it (or offer the walk's root) before .compile()"
            )));
        }
        let mounted: Vec<(String, Mounted)> = session
            .modules()
            .map(|(s, m)| (s.clone(), m.clone()))
            .collect();
        for (spec, pkg) in &mounted {
            // a per-file layout for the use split: files = [(0, this
            // file's mod path)], the scopes tree the pkg mounted — the
            // own-package lane's walk starts at the file the use is
            // written in
            let layout_for =
                |from: &str| rut_compiler::graph::mod_inputs_of(pkg, vec![(0, from.to_string())]);
            // the root's own uses — a source body's parse (every mounted
            // body is source; the flat shape is exactly today's check)
            if let MountedBody::Source { text, is_decl } = &pkg.body {
                let mode = if *is_decl { Mode::Decl } else { Mode::Impl };
                // the recovering entry: the closure check wants the
                // whole file's `use` heads even beside syntax diags
                // the body stays mounted (the match borrows) — clone to
                // move into the closure check's parse
                let p = rut_ast::parser::parse_with_recover(text.to_string(), mode);
                if p.ast().is_clean() {
                    let layout = layout_for("");
                    for name in
                        rut_compiler::graph::dep_use_heads(&session, spec, &root, &layout, p.ast())
                    {
                        if let Err(e) = session.resolve_use(spec, &name, &root) {
                            return Err(RunError::law(e.to_string()));
                        }
                    }
                }
            }
            // the mounted mod tree's files are units too: their `use`
            // statements join the same closure check — every mounted
            // body is source
            for m in pkg.mods.values() {
                // recovering: a file beside its syntax diags still
                // joins the closure check
                let p = rut_ast::parser::parse_with_recover(m.text.clone(), Mode::Impl);
                if !p.ast().is_clean() {
                    continue; // the compile reports the syntax
                }
                let layout = layout_for(&m.path);
                for name in
                    rut_compiler::graph::dep_use_heads(&session, spec, &root, &layout, p.ast())
                {
                    if let Err(e) = session.resolve_use(spec, &name, &root) {
                        return Err(RunError::law(format!("`{}` ({}): {e}", pkg.spec, m.path)));
                    }
                }
            }
        }
        // 6. parse → check → LIR → instantiate → link (verify is the
        //    load gate's final pass AFTER link)
        let graph = compile_graph(&session, &root);
        Ok(Compiled { graph, hosts })
    }
}

/// The run — the FIXED, compiled-from world. Composed ONLY through
/// [`Session::builder()`]; `compile` is its one act. The mounted pkgs
/// and the entrypoint are private — the same capsule law as
/// [`Bundle`].
///
/// The composed state rides `RutRun` — this door is the compose
/// spelling the contract pins.
pub struct Session {
    run: RutRun,
}

impl Session {
    /// The compose lane's entry — the standard builder door.
    pub fn builder() -> SessionBuilder {
        SessionBuilder { run: RutRun::new() }
    }

    /// Compile the fixed world — the one terminal.
    pub fn compile(self) -> Result<Compiled, RunError> {
        self.run.compile()
    }
}

/// The run's compose lane — mount bundles, offer hosts, freeze.
/// The entrypoint is the BUNDLE's root (`Bundle::pkg_name`); there is
/// no session-level override.
pub struct SessionBuilder {
    run: RutRun,
}

impl SessionBuilder {
    /// Mount a whole program's pkgs (first-mount wins; a rooted
    /// bundle's root claims the entrypoint — with several, the last
    /// rooted bundle wins). An unrooted compose (rows-only worlds the
    /// embedder inspects) mounts without claiming an entrypoint.
    pub fn bundle(mut self, bundle: Bundle) -> SessionBuilder {
        let walk = bundle.walk();
        for p in walk.pkgs {
            self.run = self.run.mount(p);
        }
        if !walk.pkg_name.is_empty() {
            self.run = self.run.entrypoint(&walk.pkg_name);
        }
        self
    }

    /// The binding lane — the embedder's own Rust fns as a pkg. The
    /// ONE non-bundle door, because functions are not program data: a
    /// wire-parsed [`Bundle`] cannot carry them.
    pub fn host(mut self, pkg: rut_vm::HostPkg) -> SessionBuilder {
        self.run = self.run.pkg(pkg);
        self
    }

    /// Freeze — the fixed run.
    pub fn build(self) -> Session {
        Session { run: self.run }
    }
}
