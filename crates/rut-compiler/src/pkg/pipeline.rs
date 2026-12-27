//! The package's ONE schedule: every stage in order, the only place the
//! order lives.

use rut_ir::Interner;

use crate::graph::{CompileInputs, OwnedDiag, Reached};
use crate::host;
use crate::keyed::PkgCompiledData;
use crate::pkg::bind;
use crate::pkg::bodies;
use crate::pkg::build::Build;
use crate::pkg::data::{self, SnapshotInputs};
use crate::pkg::declare;
use crate::pkg::exports::{self, MintRows};
use crate::pkg::lower::place::PlaceCtx;
use crate::pkg::lower::AskCtx;
use crate::pkg::mono;
use crate::pkg::roots;
use crate::pkg::scope::PkgScope;
use crate::pkg::state::{TcResult, Types};
use crate::pkg::templates;
use crate::pkg::typecheck;
use crate::session::Pkg;

/// The schedule's named answer.
pub(crate) struct RunOut {
    pub(crate) hosts: host::HostRows,
    pub(crate) bound: bind::Bound,
    pub(crate) minted: MintRows,
}

/// Compile one package into its self-contained compiled data.
#[allow(clippy::needless_lifetimes)] // the schedule spells the package lifetime explicitly
pub(crate) fn compile<'a>(
    pkg: &'a Pkg,
    reached: Reached<'_>,
) -> Result<PkgCompiledData, Vec<OwnedDiag>> {
    // N2: the compile's table is the package's own table, by value; the
    // crossing re-mints every reached owner into it once (N5)
    let mut names = pkg.names.clone();
    let inputs = reached.in_names(&mut names);
    let mut scope = PkgScope::new(pkg, inputs.imports.clone());
    let mut types = Types::new();
    let mut build = Build::over(pkg);
    let result = run(pkg, &mut names, &inputs, &mut scope, &mut types, &mut build);
    let diags = build.take_diags();
    match result {
        Ok(out) if diags.is_empty() => Ok(data::snapshot(
            pkg,
            SnapshotInputs {
                inputs: &inputs,
                types: &types,
                build: &build,
                minted: &out.minted,
                bound: &out.bound,
                hosts: &out.hosts,
            },
        )),
        _ => Err(diags),
    }
}

fn stop_on_diags(build: &Build<'_>) -> TcResult<()> {
    if build.diags().is_empty() {
        Ok(())
    } else {
        Err(())
    }
}

fn run<'a>(
    pkg: &'a Pkg,
    names: &mut Interner,
    inputs: &CompileInputs,
    scope: &mut PkgScope<'a>,
    types: &mut Types,
    build: &mut Build<'a>,
) -> TcResult<RunOut> {
    // ── resolve: no own row exists yet ───────────────────────────────
    let mut hosts = host::lay(pkg, names, types, build)?;
    let bound = bind::deps(inputs, names, scope, types, build, &mut hosts)?;
    bind::must_bind(scope, &bound, build)?;
    stop_on_diags(build)?;

    // ── declare ──────────────────────────────────────────────────────
    {
        let ask_scope = PkgScope::new(pkg, inputs.imports.clone());
        let mut ask = AskCtx::new(inputs, &ask_scope, &mut hosts);
        declare::all(pkg, names, &mut ask, scope, types, build)?;
    }
    stop_on_diags(build)?;

    let mut ctx = PlaceCtx::for_package(inputs, scope, types, names, &mut hosts, build);
    // ── typecheck own roots + template closure ───────────────────────
    typecheck::own(&mut ctx)?;
    stop_on_diags(ctx.build)?;
    let tpls = templates::typecheck(&mut ctx)?;
    ctx.build.put_templates(tpls);
    stop_on_diags(ctx.build)?;

    // ── published bodies ────────────────────────────────────────────
    let published = roots::published(ctx.scope, ctx.build);
    bodies::run(
        ctx.scope, ctx.names, ctx.inputs, ctx.types, ctx.build, ctx.hosts, published,
    )?;
    stop_on_diags(ctx.build)?;
    mono::build_vtables(&mut ctx)?;
    stop_on_diags(ctx.build)?;
    mono::disposal_impls(&mut ctx)?;
    stop_on_diags(ctx.build)?;
    let offers = ctx.build.offers_table();
    ctx.build.record_offers(offers);

    // ── THE SNAPSHOT'S MINT HALF ─────────────────────────────────────
    let minted = exports::mint_rows(
        pkg,
        inputs,
        ctx.scope,
        &mut *ctx.types,
        &mut *ctx.build,
        &mut *ctx.hosts,
    );
    stop_on_diags(ctx.build)?;

    // ── below the seam: only what this compile alone knows ──────────
    let private = roots::private(ctx.scope, ctx.build);
    bodies::run(
        ctx.scope, ctx.names, ctx.inputs, ctx.types, ctx.build, ctx.hosts, private,
    )?;
    stop_on_diags(ctx.build)?;
    templates::enumerate_closed_unions(&mut ctx)?;
    stop_on_diags(ctx.build)?;
    mono::build_vtables(&mut ctx)?; // pass 2 — the settled rows
    stop_on_diags(ctx.build)?;
    ctx.build.finalize(ctx.types);
    drop(ctx);
    Ok(RunOut {
        hosts,
        bound,
        minted,
    })
}
