//! The run chain — the fluent composition of ONE run:
//! **`Session::builder()` → `Compiled` → `Vm`**.
//!
//! The composed world is bundles + packages + host bodies (L6 — the
//! pipeline stages stay internal). Bundles ride the compose door,
//! [`SessionBuilder::bundle`] — the frozen program ([`Bundle::parse`]
//! over packed source-zip bytes, or `Bundle::builder()`) mounts whole,
//! its root claiming the entrypoint; packages ride
//! [`SessionBuilder::package`] (a [`Package`] — BOTH halves: the zip
//! mounts as a LIBRARY, its bodies install beside the `.host(..)`
//! offers); host bodies ride [`SessionBuilder::host`]
//! (`rut_vm::HostPkg`), the ONE non-bundle door because functions are
//! not program data.
//!
//! ```ignore
//! let bundle = rut_driver::Bundle::parse(&bytes)?;   // the source zip
//! let compiled = rut_driver::Session::builder()
//!     .bundle(bundle)                                // the whole program mounts
//!     .package(rut_math::pkg())                      // a linked package: both halves
//!     .host(bodies)                                  // the host bodies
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
//! 3. fold every offered package ([`SessionBuilder::package`]): its
//!    zip goes through [`Bundle::parse`] (bytes that do not parse are
//!    the loud [`RunError`]), each member mounts name-keyed
//!    first-wins — the SAME expression as the bundle mounts
//!    ([`offer_pkg`]; the law is never re-spelled) — and its bodies
//!    queue beside the `.host(..)` offers. The package's root is
//!    DROPPED — a package is a LIBRARY and never claims the
//!    entrypoint. Precedence follows the call order the builder
//!    already has: bundles mount when `.bundle(..)` runs, packages
//!    when `.compile()` runs, so the program's own closure outranks
//!    the host's linked packages;
//! 4. close the world, mount rows — the reserved name is verified
//!    here: a pkg named `builtin` adopts the engine marker when its
//!    bytes are the embedded tree's, and any other tree of that name
//!    is refused ([`RunError`]) — then the offered pkgs are added to
//!    the engine's compiler builder (`rut_compiler::Compiler`);
//! 5. compose → compile: the one-shot `Compiler::compile` parses each
//!    added package once into a local package table + name table and
//!    runs the compile's program check — every loaded source's `use`
//!    names resolve AND are declared by their consumer (the D5
//!    nameability law: loaded-but-undeclared refuses, missing keeps
//!    NoModule) — beside the graph gate and parse → check → LIR →
//!    instantiate → link. A use-head miss is a `GraphOutput` `Diag`
//!    rendered by [`Compiled::render_diags`] with its file and span,
//!    never a [`RunError`]. The graph walk instantiates every consumer
//!    request against its owner (template monomorphization, ledger
//!    lookups, repr refolds), then the merge links — scope resolution,
//!    relocation, arithmetic only — and finishes the program: its
//!    machine's tables are computed once; the VM's builder is the load
//!    door. Shape/compose failures are `Err(RunError)`; every graph
//!    diagnostic rides INSIDE [`Compiled::graph`] as always. The
//!    compile answers a `Compilation` whose `LoadedPackages` owns the
//!    parsed sources;
//! 6. the host registry: every `.host(..)` pkg (and every folded
//!    package's bodies) installs against the rows snapshot read off
//!    the compilation's `LoadedPackages` (the context is internal now
//!    — a wiring drift is the loud panic, exactly as before).

use std::collections::BTreeMap;

use crate::package::Package;
pub use crate::program::Bundle;
use rut_compiler::{Compilation, Compiler, GraphOutput, Spec, StagedPkg};

// the mount act's staging half — source-zip bytes in, the engine's
// staged rows out ([`stage_srczip`; the row vocabulary is
// `rut_compiler`'s public input face)
pub(crate) mod mount;
pub(crate) use mount::stage_srczip;

/// A walk's yield: the pkgs in the closure (root included) and the
/// root package's name — [`Bundle::into_walk`] moves a program's rows
/// into it, and [`SessionBuilder::bundle`] mounts them into a run, one
/// pkg at a time. Moved, never cloned: the rows ARE the program's texts.
#[derive(Debug)]
pub(crate) struct Walk {
    pub pkgs: Vec<StagedPkg>,
    pub root: Option<Spec>,
}

/// Why a run refused to compose: a shape failure (a package or source
/// zip that does not parse, a missing entrypoint, or the `builtin`
/// reserved-name refusal). The message IS the diagnostic. Graph
/// compile diagnostics — including unresolved or undeclared `use`
/// heads — are NOT here: they live on [`Compiled::graph`]'s `diags`
/// and render through [`Compiled::render_diags`].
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
/// the host registry every `.host(..)` pkg installed — plus the parsed
/// package view the run compiled over, whose mounted files the
/// diagnostics render against ([`Compiled::render_diags`]; they live as
/// long as the run and die with it). Feeds the VM:
/// `Vm::new_from_compiled(compiled)?.build()`.
pub struct Compiled {
    pub graph: GraphOutput,
    pub hosts: rut_vm::interp::HostRegistry,
    /// the parsed package view the run compiled over — its docs are
    /// the diag renderer's texts (private: a run is composed, never
    /// assembled)
    packages: rut_compiler::LoadedPackages,
}

impl std::fmt::Debug for Compiled {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        // the registry's rows are raw code pointers — Debug spells the
        // shape, never the bytes
        f.debug_struct("Compiled")
            .field("diags", &self.graph.diags.len())
            .field("program", &self.graph.program.is_some())
            .field("hosts", &true)
            .field("pkgs", &self.packages.package_count())
            .finish()
    }
}

impl Compiled {
    /// The compile's diagnostics rendered against the parsed view's own
    /// mounted files — the block a caller prints when
    /// [`GraphOutput::diags`] is non-empty (empty for none). No caller
    /// keeps a copy of the sources to label a diag.
    pub fn render_diags(&self) -> String {
        self.packages.render_diags(&self.graph.diags)
    }

    /// The IR dump — the record's own door (callers reached into
    /// `graph.program` themselves). Empty when the compile produced no
    /// linked program (the diags say why).
    pub fn ir_dump(&self) -> String {
        self.graph.ir_dump()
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
    pkgs: BTreeMap<String, StagedPkg>,
    packages: Vec<Package>,
    host_pkgs: Vec<rut_vm::HostPkg>,
    entrypoint: Option<Spec>,
}

/// The one first-mount-wins mount — the bundle mounts' and the package
/// fold's shared expression: a pkg whose name is already in the table
/// is ignored (first offer wins). The law is spelled HERE and nowhere
/// else.
fn offer_pkg(table: &mut BTreeMap<String, StagedPkg>, pkg: StagedPkg) {
    table.entry(pkg.spec.pkg().to_string()).or_insert(pkg);
}

/// The mounted host pkgs' declared rows, partitioned by registration
/// scope — the run chain's distillation of its mount knowledge into
/// the vm-side value `HostRegistry::install_host_pkg`
/// checks against. (Was the engine-side mount table's method; the VM
/// vocabulary cannot cross into the pure compiler, so the walk lives
/// beside its only callers.) The rows are READ off the parsed package
/// view's mounted docs — each pkg's source parsed once per compile (or
/// demand query). One walk replaces the whole helper family:
/// scope = spec (the registration naming has no override), each row
/// carries its `(params, ret)` keyed by its scope-relative name
/// (`name` at the root, `path::name` under a module — the full
/// registration string is `scope::<rel>`), and async rows expand
/// into their family (`__start` params→opaque, `__yield`
/// opaque→i32, `__take` opaque→ret, `__cancel` opaque→nil)
/// onto that same qualified name, exactly as
/// `register_async!`'s emitter spells them. Snapshot semantics:
/// build once per boot lane; rebuild if mounts change after.
pub(crate) fn host_pkg_context(
    rows: impl IntoIterator<Item = (Spec, Vec<rut_compiler::HostRow>)>,
) -> rut_vm::interp::HostPkgContext {
    use rut_ir::types::{Shape, TY_I32, TY_NIL, TY_OPAQUE};
    let mut ctx = rut_vm::interp::HostPkgContext::default();
    for (spec, rows) in rows {
        if rows.is_empty() {
            continue;
        }
        // the registration scope is the pkg's BARE name (an identity-
        // keyed group's rows land where the embedder's registry
        // spells them)
        let scope = spec.pkg();
        for row in rows {
            let rel = row.rel_name();
            ctx.declare(scope, &rel, row.params().to_vec(), row.ret());
            if !row.is_async() {
                continue;
            }
            // the row family: start answers the state cell (the
            // Completer box, `opaque`), yield is the probe the engine
            // polls, take marshals the answer through the decl's own
            // return shape, cancel is the best-effort abort arm — the
            // shapes are the family's wire (the shaped host
            // contract, L5)
            ctx.declare(
                scope,
                &format!("{rel}__start"),
                row.params().to_vec(),
                Shape::elem(TY_OPAQUE),
            );
            ctx.declare(
                scope,
                &format!("{rel}__yield"),
                vec![Shape::elem(TY_OPAQUE)],
                Shape::elem(TY_I32),
            );
            ctx.declare(
                scope,
                &format!("{rel}__take"),
                vec![Shape::elem(TY_OPAQUE)],
                row.ret(),
            );
            ctx.declare(
                scope,
                &format!("{rel}__cancel"),
                vec![Shape::elem(TY_OPAQUE)],
                Shape::elem(TY_NIL),
            );
        }
    }
    ctx
}

/// The distillation over a staged pkg list (the
/// `Bundle::expected_host_fns` lane): dedup last-wins by package key
/// over the engine's package table, then the same walk. A staged
/// `builtin`'s rows are expected like any other pkg's — the reserved
/// name hides nothing at this door (the compose door refuses the
/// non-engine trees).
pub(crate) fn host_pkg_ctx(pkgs: Vec<StagedPkg>) -> rut_vm::interp::HostPkgContext {
    host_pkg_context(rut_compiler::host_rows(pkgs))
}

impl RutRun {
    /// The chain's head — the compose door's own machinery.
    pub(crate) fn new() -> RutRun {
        RutRun::default()
    }

    /// Offer the embedding Rust's own host bodies — the one non-bundle
    /// offer, because functions are not program data: a wire-parsed
    /// [`Bundle`] cannot carry them. A whole program rides
    /// [`SessionBuilder::bundle`], which moves its pkgs in through the
    /// data door, [`RutRun::mount`].
    pub(crate) fn host(mut self, pkg: rut_vm::HostPkg) -> Self {
        self.host_pkgs.push(pkg);
        self
    }

    /// Mount one walked pkg — the DATA door: the walks' yield (the pack
    /// flow's discovery engine, [`crate::run::Walk`]) and the hand
    /// mounts' builder shape ([`rut_compiler::StagedPkg`] over
    /// `Pkg::builder(..)`) enter the run here — whole program values
    /// (a parsed [`Bundle`], an assembled source member) ride
    /// [`SessionBuilder::bundle`] instead, which folds into this door.
    /// First offer wins, exactly like the compose lane — the shared
    /// expression ([`offer_pkg`]).
    pub(crate) fn mount(mut self, pkg: StagedPkg) -> Self {
        offer_pkg(&mut self.pkgs, pkg);
        self
    }

    /// The root pkg — the graph compiles it and its transitive uses.
    pub(crate) fn entrypoint(mut self, spec: Spec) -> Self {
        self.entrypoint = Some(spec);
        self
    }

    /// The terminal step: compose + compile (the law in the module
    /// docs). `Ok` always carries a [`Compiled`]; check
    /// `Compiled::graph.diags` for the compile's own diagnostics.
    pub(crate) fn compile(self) -> Result<Compiled, RunError> {
        let RutRun {
            mut pkgs,
            packages,
            mut host_pkgs,
            entrypoint,
        } = self;
        // 2. auto-offer the toolchain's builtin tree unless the embedder
        //    offered the same name (first-pkg-wins override): `builtin` is
        //    the one engine surface compiled once per session
        if !pkgs.contains_key(crate::builtin::BUILTIN_PKG) {
            pkgs.insert(
                crate::builtin::BUILTIN_PKG.to_string(),
                crate::builtin::builtin_pkg(),
            );
        }
        // 3. fold every offered package — the source closure mounts as a
        //    LIBRARY through the one load door (bytes that do not parse
        //    are the loud error), each member name-keyed first-wins by
        //    the shared expression (`offer_pkg`; the ROOT is dropped — a
        //    package never claims the entrypoint), its bodies queued
        //    beside the `.host(..)` offers
        for pkg in packages {
            let bundle = pkg.bundle()?;
            for member in bundle.into_walk().pkgs {
                offer_pkg(&mut pkgs, member);
            }
            host_pkgs.extend(pkg.hosts);
        }
        // 4. close the world, mount rows — the reserved name's door
        //    runs at this lane (the byte-identity law lives beside the
        //    embedded tree: a pkg named `builtin` adopts the engine
        //    marker or is refused), then the builder holds the rows
        let mut compiler = Compiler::new();
        for (_name, mut pkg) in pkgs {
            crate::builtin::admit(&mut pkg).map_err(RunError::law)?;
            compiler.add_pkg(pkg);
        }
        let root = entrypoint.ok_or_else(|| {
            RunError::law("no entrypoint — .bundle(..) a rooted program to name the root pkg")
        })?;
        // 5. parse → check → LIR → instantiate → link (link ends by
        //    finishing the program — the machine's tables, once). The
        //    one-shot compile parses each added package once and
        //    carries the whole program check — every loaded source's
        //    `use` heads resolve AND are declared (the D5 nameability
        //    law) — and the graph gate; every diagnostic lands in
        //    `GraphOutput::diags`, never a shape `RunError`. The parsed
        //    view rides the run: its mounted docs are the texts the
        //    diagnostics render against (`Compiled::render_diags`).
        let Compilation { graph, packages } = compiler.compile(&root);
        // 6. HostRegistry + install every `.host(..)` pkg against the rows
        //    snapshot (a wiring drift panics — the contract, unchanged)
        let ctx = host_pkg_context(packages.host_rows());
        let mut hosts = rut_vm::interp::HostRegistry::new();
        for hp in host_pkgs {
            hosts.install_host_pkg(&ctx, hp);
        }
        Ok(Compiled {
            graph,
            hosts,
            packages,
        })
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

/// The run's compose lane — mount bundles, fold packages, offer
/// hosts, freeze. The entrypoint is the BUNDLE's root
/// (`Bundle::root_spec`); there is no session-level override.
pub struct SessionBuilder {
    run: RutRun,
}

impl SessionBuilder {
    /// Mount a whole program's pkgs (first-mount wins; a rooted
    /// bundle's root claims the entrypoint — with several, the last
    /// rooted bundle wins). An unrooted compose (rows-only worlds the
    /// embedder inspects) mounts without claiming an entrypoint. The
    /// bundle is consumed: its pkgs MOVE into the run (the
    /// mounted-doc law — a file's text is never copied to be mounted).
    pub fn bundle(mut self, bundle: Bundle) -> SessionBuilder {
        let walk = bundle.into_walk();
        for p in walk.pkgs {
            self.run = self.run.mount(p);
        }
        if let Some(root) = walk.root {
            self.run = self.run.entrypoint(root);
        }
        self
    }

    /// The binding lane — the embedder's own Rust fns as a pkg. The
    /// ONE non-bundle door, because functions are not program data: a
    /// wire-parsed [`Bundle`] cannot carry them.
    pub fn host(mut self, pkg: rut_vm::HostPkg) -> SessionBuilder {
        self.run = self.run.host(pkg);
        self
    }

    /// Fold one package into the run: its source closure mounts as a
    /// LIBRARY (the zip through the one load door; it never claims the
    /// entrypoint; a name the bundles already mounted wins) and its
    /// bodies install beside the `.host(..)` offers. The fold runs at
    /// `.compile()` — after the bundles mounted — so the program's own
    /// closure outranks the host's linked packages.
    pub fn package(mut self, pkg: Package) -> SessionBuilder {
        self.run.packages.push(pkg);
        self
    }

    /// Freeze — the fixed run.
    pub fn build(self) -> Session {
        Session { run: self.run }
    }
}
