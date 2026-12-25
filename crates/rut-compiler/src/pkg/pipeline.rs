//! The package's schedule — the ONE ordered list of the package's
//! stages, the only place the order lives (the package-pipeline law) —
//! beside the package's own plumbing: the drain stops. Every stage is
//! a free function in its file, named for what it does; this file
//! spells their order and nothing else. The package compiles as a
//! function over locals: the name world ([`PkgScope`]) and the emit
//! handle ([`Build`]) are its own, while the type rows ([`Types`]) and
//! the program's code ([`ProgramBuild`]) are the WALK's, lent in —
//! one per program (L1). The graph capability ([`Emitter`]) is lent,
//! never stored.
use rut_ast::lexer::diag::Diag;
use rut_ir::program::ModuleExports;
use rut_ir::Interner;

use crate::graph::Emitter;
use crate::host;
use crate::pkg::bind;
use crate::pkg::bodies;
use crate::pkg::build::Build;
use crate::pkg::declare;
use crate::pkg::exports;
use crate::pkg::generic_check;
use crate::pkg::mono;
use crate::pkg::roots;
use crate::pkg::scope::PkgScope;
use crate::pkg::sink::ProgramBuild;
use crate::pkg::state::{TcResult, Types, TypesMark};
use crate::session::Pkg;

/// A compiled package: its diagnostics, its parked name world (the
/// ask's scope) and the export view its compile laid. The type rows
/// and the code stay in the walk's ONE table and ONE sink — nothing
/// per-package is parked any more.
pub(crate) struct ProgramOutput<'a> {
    pub(crate) diags: Vec<Diag>,
    /// the name world, moved in from the compile inputs and handed back
    /// — the graph parks it on the node
    pub(crate) scope: PkgScope<'a>,
    /// the package's export rows — every id in them is final at its
    /// mint, the program's own
    pub(crate) exports: ModuleExports,
}

/// THE SCHEDULE — the only place the package's stage order lives (the
/// package-pipeline law). One package compiling over the walk's ONE
/// table and ONE sink: the name world and the emit handle are its
/// own. ONE diagnostic list (`build.diags`): a program leaves only
/// with the list empty.
pub(crate) fn compile<'a>(
    pkg: &'a Pkg,
    names: &mut Interner,
    inputs: crate::graph::CompileInputs,
    emit: &mut Emitter<'a>,
    types: &mut Types,
    program: &mut ProgramBuild,
) -> ProgramOutput<'a> {
    let crate::graph::CompileInputs {
        deps,
        origins,
        imports,
    } = inputs;
    let mut pkg_scope = PkgScope::new(pkg, imports);
    let mut build = Build::over(pkg, program);
    // the mark the schedule takes when the package began: the pairs
    // `type_impls` gained since are THIS package's, and its dispatch
    // fill writes only them (the walk's finish lays the rows)
    let mark = types.mark();
    let built = run(
        names,
        emit,
        &mut pkg_scope,
        types,
        &mut build,
        BoundDeps {
            declared: deps,
            origins,
        },
        &mark,
    );
    let diags = build.take_diags();
    let exports = match built {
        Ok(exports) if diags.is_empty() => exports,
        _ => ModuleExports::default(),
    };
    ProgramOutput {
        diags,
        scope: pkg_scope,
        exports,
    }
}

/// The schedule's stages, in order. Every `?` is the one-list stop: a
/// stage answers `TcResult`, the list stops the pipeline, and the
/// export view leaves only with the list empty. Its last stage is
/// `exports::finish`. The package rides the scope (the name world's
/// own door); the mark rides beside it — the pairs `type_impls`
/// gained since are the dispatch fill's.
/// The binding inputs of one package: its declared direct deps beside
/// the transitive origin deps its resolved leaves reach (the
/// BoundDep-set rule — `PkgScope`'s declared-dep set stays `declared`).
struct BoundDeps {
    declared: Vec<crate::graph::BoundDep>,
    origins: Vec<crate::graph::BoundDep>,
}

fn run<'a>(
    names: &mut Interner,
    emit: &mut Emitter<'a>,
    pkg_scope: &mut PkgScope<'a>,
    types: &mut Types,
    build: &mut Build<'a, '_>,
    deps: BoundDeps,
    mark: &TypesMark,
) -> TcResult<ModuleExports> {
    let pkg = pkg_scope.pkg();
    // ── resolve: no own row exists yet ────────────────────────────────
    let hosts = host::lay(pkg, names, types, build)?;
    // binding reads the direct deps beside the transitive origin deps
    // (the BoundDep-set rule); the scope's declared-dep set stays direct
    let BoundDeps { declared, origins } = deps;
    let bound = {
        let mut bind_deps = declared.clone();
        bind_deps.extend(origins);
        bind::deps(&bind_deps, names, pkg_scope, types, build)?
    };
    pkg_scope.set_deps(declared);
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
    mono::build_vtables(pkg_scope, names, emit, types, build, mark)?; // pass 1 — queues the fill bodies
    stop_on_diags(build)?;
    mono::disposal_impls(pkg_scope, types, build);
    stop_on_diags(build)?;
    build.record_offers(build.offers_table(pkg_scope, pkg_scope.offers()));

    // ── THE SNAPSHOT ─────────────────────────────────────────────────
    let minted = exports::mint_rows(pkg, names, emit, pkg_scope, types, build);
    let exports = exports::snapshot(pkg, pkg_scope, types, build, &minted, &bound, &hosts);

    // ── below the seam: only what this compile alone knows ──────────
    let priv_roots = roots::private(pkg_scope, names, emit, types, build);
    bodies::run(pkg_scope, names, emit, types, build, priv_roots)?;
    mono::build_vtables(pkg_scope, names, emit, types, build, mark)?; // pass 2 — the settled rows
    stop_on_diags(build)?;
    let enumerated =
        generic_check::enumerate_closed_unions(pkg_scope, names, emit, types, build, &exports)?;
    generic_check::check(names, emit, pkg_scope, &exports, &enumerated, types, build)?;
    Ok(exports::finish(
        exports, names, emit, pkg_scope, types, build,
    ))
}

/// The list stops the pipeline: `Err(())` when the package has
/// recorded a diagnostic — the export view leaves only with the list
/// empty (one diagnostic list, one exit).
fn stop_on_diags(build: &Build) -> TcResult<()> {
    if build.diags().is_empty() {
        Ok(())
    } else {
        Err(())
    }
}
