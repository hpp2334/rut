//! The package's schedule — the ONE ordered list of the package's
//! stages, the only place the order lives (the package-pipeline law) —
//! beside the package's own plumbing: the drain stops. Every stage is
//! a free function in its file, named for what it does; this file
//! spells their order and nothing else. The package compiles as a
//! function over locals: the name world ([`PkgScope`]) and the type
//! rows ([`Types`]) are two values, the emit sink ([`Build`]) one —
//! and the graph capability ([`Emitter`]) is lent, never stored.
use rut_ast::lexer::diag::Diag;
use rut_ir::program::Program;
use rut_ir::Interner;

use crate::graph::Emitter;
use crate::host;
use crate::pkg::assemble;
use crate::pkg::bind;
use crate::pkg::bodies;
use crate::pkg::build::Build;
use crate::pkg::declare;
use crate::pkg::exports;
use crate::pkg::generic_check;
use crate::pkg::mono;
use crate::pkg::roots;
use crate::pkg::scope::PkgScope;
use crate::pkg::state::{TcResult, Types};
use crate::session::Pkg;

/// A compiled package. `program` still carries scope-qualified ids —
/// the graph compiles every package and links the programs through
/// [`crate::Linker`] once.
pub(crate) struct ProgramOutput<'a> {
    pub(crate) diags: Vec<Diag>,
    pub(crate) program: Option<Program>,
    /// the name world, moved in from the compile inputs and handed back
    /// — the graph parks it on the node
    pub(crate) scope: PkgScope<'a>,
    /// the type rows, parked beside the scope for the units emitted
    /// after the owner
    pub(crate) parked: Types<'a>,
    /// the emit sink, parked for the host-row signatures an instantiated
    /// body reads
    pub(crate) parked_build: Build<'a>,
}

/// THE SCHEDULE — the only place the package's stage order lives (the
/// package-pipeline law). One package compiling under one scope over
/// locals: the name world and the type rows are two values, the emit
/// sink one. ONE diagnostic list (`build.diags`): a program leaves
/// only with the list empty.
pub(crate) fn compile<'a>(
    pkg: &'a Pkg,
    scope_id: rut_ir::ScopeId,
    names: &mut Interner,
    inputs: crate::graph::CompileInputs,
    emit: &mut Emitter<'a>,
) -> ProgramOutput<'a> {
    let crate::graph::CompileInputs { deps, uses } = inputs;
    let mut pkg_scope = PkgScope::new(pkg, uses);
    let mut types = Types::new(pkg, scope_id);
    let mut build = Build::new(&pkg.files);
    let built = run(
        pkg,
        names,
        emit,
        &mut pkg_scope,
        &mut types,
        &mut build,
        deps,
    );
    let diags = build.take_diags();
    let program = match (built, diags.is_empty()) {
        (Ok(program), true) => Some(program),
        _ => None,
    };
    ProgramOutput {
        diags,
        program,
        scope: pkg_scope,
        parked: types,
        parked_build: build,
    }
}

/// The schedule's stages, in order. Every `?` is the one-list stop: a
/// stage answers `TcResult`, the list stops the pipeline, and a
/// program leaves only with the list empty.
fn run<'a>(
    pkg: &'a Pkg,
    names: &mut Interner,
    emit: &mut Emitter<'a>,
    pkg_scope: &mut PkgScope<'a>,
    types: &mut Types<'a>,
    build: &mut Build<'a>,
    deps: Vec<crate::graph::BoundDep>,
) -> TcResult<Program> {
    // ── resolve: no own row exists yet ────────────────────────────────
    let hosts = host::lay(pkg, names, types, build)?;
    let bound = bind::deps(&deps, names, pkg_scope, types, build)?;
    pkg_scope.set_deps(deps);
    bind::must_bind(pkg_scope, &bound, build)?;

    // ── declare ──────────────────────────────────────────────────────
    declare::all(pkg, names, emit, pkg_scope, types, build)?;

    // ── the published prefix: positionally stable, ids other packages bind ──
    bodies::run(
        pkg_scope,
        names,
        emit,
        types,
        build,
        roots::published(pkg_scope),
    )?;
    stop_on_diags(build)?;
    mono::drain(pkg_scope, names, emit, types, build)?;
    stop_on_diags(build)?;
    mono::build_vtables(pkg_scope, names, emit, types, build)?; // pass 1 — queues the fill bodies
    stop_on_diags(build)?;
    let disposal = mono::disposal_impls(pkg_scope, types, build);
    stop_on_diags(build)?;
    let offers = build.offers_table(pkg_scope.offers());

    // ── THE SNAPSHOT ─────────────────────────────────────────────────
    let minted = exports::mint_rows(pkg, names, emit, pkg_scope, types, build);
    let mut exports = exports::snapshot(pkg, pkg_scope, types, build, &minted, &bound, &hosts);

    // ── below the seam: only what this compile alone knows ──────────
    let priv_roots = roots::private(pkg_scope, names, emit, types, build);
    bodies::run(pkg_scope, names, emit, types, build, priv_roots)?;
    let vtables = mono::build_vtables(pkg_scope, names, emit, types, build)?; // pass 2 — the settled rows
    stop_on_diags(build)?;
    let slots = types.iface_slots();
    let enumerated =
        generic_check::enumerate_closed_unions(pkg_scope, names, emit, types, build, &exports)?;
    generic_check::check(names, emit, pkg_scope, &exports, &enumerated, types, build)?;
    assemble::resolve_positions(&pkg.files, build);
    exports = exports::finish(exports, names, emit, pkg_scope, types, build);
    Ok(assemble::program(
        pkg,
        types.table().scope,
        pkg_scope,
        types,
        build,
        assemble::Shell {
            exports,
            offers,
            vtables,
            disposal,
            slots,
        },
    ))
}

/// The list stops the pipeline: `Err(())` when the package has
/// recorded a diagnostic — a program leaves only with the list
/// empty (one diagnostic list, one exit).
fn stop_on_diags(build: &Build) -> TcResult<()> {
    if build.diags().is_empty() {
        Ok(())
    } else {
        Err(())
    }
}
