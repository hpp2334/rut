//! The package's ONE schedule: every stage in order, the only place the
//! order lives. Import resolution (`ImportResolver::resolve`) runs in
//! `Compile::compile` before the actor is constructed (`Compile::over`).

use crate::graph::{CompiledDeps, OwnedDiag};
use crate::host::HostRows;
use crate::key::Spec;
use crate::keyed::PkgCompiledData;
use crate::module_tree::ModuleId;
use crate::pkg::bind::Bound;
use crate::pkg::build::Build;
use crate::pkg::roots::Band;
use crate::pkg::scope::PkgScope;
use crate::pkg::state::{TcResult, Types};
use crate::pkg::{Compile, Reached};
use crate::session::{PackageTable, Pkg};

impl Compile<'_> {
    /// The compile door the walk calls: one package in, its compiled
    /// data — or the diagnostics that stopped it — out. Import resolution
    /// is the package's own first act, before `over`; then the schedule.
    /// (Its own block spelling, not `impl<'a> Compile<'a>`: the `pkg` it
    /// is handed is not tied to an actor's `'a` — `over` names it.)
    pub(crate) fn compile<'a>(
        pkg: &'a Pkg<'a>,
        table: &'a PackageTable<'a>,
        entry_root: &'a Spec,
        compiled: CompiledDeps<'_>,
    ) -> Result<PkgCompiledData, Vec<OwnedDiag>> {
        let imports = crate::pkg::ImportResolver::resolve(pkg, table, entry_root, &compiled)
            .map_err(|diags| {
                diags
                    .into_iter()
                    .map(|diag| OwnedDiag {
                        pkg: pkg.spec.clone(),
                        diag,
                    })
                    .collect::<Vec<_>>()
            })?;
        let reached = crate::pkg::Reached::from_compiled(compiled, &pkg.spec, imports);
        Compile::over(pkg, reached).run()
    }

    /// The actor's one constructor — the compile's first act: its own
    /// table (a copy of the package's — N2), the crossing (N5), and the
    /// tables the stages fill. (One `impl Compile<'_>` block holds the
    /// whole file; `over` carries `'a` itself.)
    pub(crate) fn over<'a>(pkg: &'a Pkg<'a>, reached: Reached<'_>) -> Compile<'a> {
        let mut names = pkg.names.clone();
        let inputs = reached.in_names(&mut names);
        let scope = PkgScope::new(pkg, inputs.imports.clone()); // the index is cloned before `inputs` moves
        Compile {
            inputs,
            scope,
            types: Types::new(),
            names,
            hosts: HostRows::default(),
            build: Build::over(pkg),
            owner: pkg.spec.clone(),
            owner_module: ModuleId(0),
            body: None,
            bound: Bound::default(),
            surfaces: Vec::new(),
        }
    }

    /// The run: the schedule, then the snapshot — or the diags that stopped it.
    fn run(mut self) -> Result<PkgCompiledData, Vec<OwnedDiag>> {
        let result = self.schedule();
        let diags = self.build.take_diags();
        match result {
            Ok(()) if diags.is_empty() => Ok(self.snapshot()),
            _ => Err(diags),
        }
    }

    /// The ONE schedule.
    fn schedule(&mut self) -> TcResult<()> {
        self.lay_hosts()?;
        self.bind_deps()?;
        self.check_bound()?;
        self.stop_on_diags()?;

        // ── declare ──────────────────────────────────────────────────────
        self.declare_all()?;
        self.stop_on_diags()?;

        // ── typecheck own roots + template closure ───────────────────────
        self.typecheck_own()?;
        self.stop_on_diags()?;
        self.typecheck_templates()?;
        self.stop_on_diags()?;

        // ── published bodies ────────────────────────────────────────────
        self.lower_bodies(Band::Published)?;
        self.stop_on_diags()?;
        self.build_vtables()?;
        self.stop_on_diags()?;
        self.disposal_impls()?;
        self.stop_on_diags()?;
        let offers = self.build.offers_table();
        self.build.record_offers(offers);

        // ── THE SNAPSHOT'S MINT HALF ─────────────────────────────────────
        self.mint_rows();
        self.stop_on_diags()?;

        // ── below the seam: only what this compile alone knows ──────────
        self.lower_bodies(Band::Private)?;
        self.stop_on_diags()?;
        self.enumerate_closed_unions()?;
        self.stop_on_diags()?;
        self.build_vtables()?; // pass 2 — the settled rows
        self.stop_on_diags()?;
        self.build.finalize(&self.types);
        Ok(())
    }

    fn stop_on_diags(&self) -> TcResult<()> {
        if self.build.diags().is_empty() {
            Ok(())
        } else {
            Err(())
        }
    }
}
