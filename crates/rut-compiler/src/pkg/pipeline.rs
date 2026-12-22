//! The unit's schedule: `PkgCompiler::run` is the ONE ordered list
//! of the unit's stages — the only place the order lives (the
//! package-pipeline law) — beside the unit's own plumbing: the parse
//! gate and the drain stops, the host rows, the offer and slot
//! tables, the position resolve, and the linked-program shell.
use crate::filed::InFile;
use crate::session::files::ModuleFileId;
use rut_ast::lexer::diag::Diag;
use rut_ast::lexer::span::Span;
use rut_ir::program::{ModuleExports, Program};
use rut_ir::types::TypeId;
use rut_ir::IdentId;

use crate::module_tree::ModuleId;
use crate::pkg::state::{FnKey, Inst, TcResult};

use super::bodies::TemplateWindow;
use super::PkgCompiler;

/// A compiled module. `program` still carries scope-qualified ids — the
/// graph compiles every unit and links the programs through
/// [`crate::Linker`] once.
pub(crate) struct ProgramOutput {
    pub(crate) diags: Vec<Diag>,
    pub(crate) program: Option<Program>,
    /// the instantiation requests this unit routed to declaring
    /// packages (owner-anchored generics): `(owner, decl, args)` — the
    /// graph resolves them after the walk
    pub(crate) requests: Vec<crate::pkg::state::InstRequest>,
}

/// One laid host row: the row, its RESOLVED `(params, ret)` type ids
/// (the shapes answered through `Ctx::shape_ty` once per row — L5c),
/// its module, the registration name's id, the thunk's fid.
pub(crate) type HostRowEntry = (
    crate::session::HostRow,
    (Vec<TypeId>, TypeId),
    ModuleId,
    IdentId,
    u32,
);

/// The unit's own host rows, laid. The stages below read the ids and
/// never a shape.
pub(crate) struct HostRows {
    pub(crate) rows: Vec<HostRowEntry>,
}

impl<'a> PkgCompiler<'a> {
    /// THE SCHEDULE — the only place the unit's stage order lives (the
    /// package-pipeline law).
    pub(super) fn run(&mut self) -> TcResult<Program> {
        // ── resolve: no own row exists yet ────────────────────────────────
        self.require_clean_parse()?;
        let uses = self.index_uses(); // the ONE walk of the use items
        let hosts = self.lay_host_rows()?; // thunk fids: the unit's first
        let bound = self.bind_deps(&uses)?; // a gate owns this fail
        self.check_must_bind(&uses, &bound)?;

        // ── declare ──────────────────────────────────────────────────────
        self.ctx.register_carried_insts();
        self.ctx.collect(&uses);
        self.ctx.check_offers();
        self.ctx.compile_module_consts();

        // ── the published prefix: seed-independent, ids other units bind ──
        for root in self.published_bodies() {
            self.ctx.compile_queue(root)?;
        }
        self.stop_on_diags()?;
        self.ctx.drain_queue()?;
        self.stop_on_diags()?;
        self.ctx.build_vtables()?; // pass 1 — queues the fill bodies
        self.stop_on_diags()?;
        let disposal = self.ctx.disposal_impls();
        self.stop_on_diags()?;
        let offers = self.offer_table();

        // ── THE SNAPSHOT ─────────────────────────────────────────────────
        let mut exports = self.lay_exports(&bound, &hosts);

        // ── below the seam: only what this compile alone knows ──────────
        let seeded = self.attach_seeds(); // the ONE reader of `self.seeds`
        for root in self.private_bodies() {
            self.ctx.compile_queue(root)?;
        }
        self.compile_seeded(seeded)?;
        let vtables = self.ctx.build_vtables()?; // pass 2 — the settled rows
        self.stop_on_diags()?;
        let slots = self.iface_slots();
        let enumerated = self.enumerate_closed_unions(&exports)?;
        let window = self.compile_templates(&enumerated, &exports)?;
        self.resolve_positions();
        self.lay_own_reexports(&uses, &mut exports);
        Ok(self.assemble(exports, offers, vtables, disposal, slots, window))
    }

    /// The parse gate: a broken tree compiles nothing — the artifact's
    /// diagnostics are the unit's first.
    fn require_clean_parse(&mut self) -> TcResult<()> {
        // the module-file map IS the unit's artifact — every position
        // names the module file it was written in (read, never owned or
        // copied). The package's parse panel: its files' panels in file
        // order (the map's own door).
        if !self.pkg.files.is_clean() {
            self.ctx.diags.extend(self.pkg.files.errors());
            return Err(());
        }
        Ok(())
    }

    /// The list stops the pipeline: `Err(())` when the unit has
    /// recorded a diagnostic — a program leaves only with the list
    /// empty (one diagnostic list, one exit).
    fn stop_on_diags(&mut self) -> TcResult<()> {
        if self.ctx.diags.is_empty() {
            Ok(())
        } else {
            Err(())
        }
    }

    /// The seeded bodies join the instantiation maps (`ensure_inst`
    /// dedups) and drain — the unit's last body band.
    fn compile_seeded(&mut self, bodies: Vec<Inst>) -> TcResult<()> {
        for inst in bodies {
            self.ctx.ensure_inst(inst);
        }
        self.ctx.drain_queue()?;
        self.stop_on_diags()
    }

    /// The unit's own host rows: the thunks lay FIRST (the unit's
    /// first fids). THE COMPILE LAW: the rows collect from the same
    /// AST the ordinary decls compile from (the one parse, one
    /// grammar). Each row lays its bodyless thunk (the `HostThunk`
    /// inst, `compile_host_thunk` filling it from `host_row_sigs` at
    /// the drain) and registers the wire signature under the interned
    /// registration name — `pkg::path::name` through the row's own
    /// `full_name`, the scope the bare half of the mount key spells. A
    /// non-crossing signature refuses at the row's own span; the pub
    /// rows' export rows lay beside the ordinary export loop below.
    fn lay_host_rows(&mut self) -> TcResult<HostRows> {
        let (host_rows, host_diags) = crate::host::collect(&self.pkg.files, self.ctx.mods);
        // a host refusal extends the ONE list and stops the unit
        if !host_diags.is_empty() {
            self.ctx.diags.extend(host_diags);
            return Err(());
        }
        // THE ENGINE SCOPE IS THE ENGINE'S: a unit registers its host rows under its own name, and the
        // reserved name is the engine's registration scope — an unmarked unit bearing it lays no row
        // there. (The compose door refuses such a tree before any compile; this is the pure compiler's
        // own half of the law — its marker is the host's assertion.)
        if !self.ctx.engine_builtin
            && !host_rows.is_empty()
            && crate::session::is_reserved(self.ctx.own_spec.pkg())
        {
            self.ctx.diags.push(self.pkg.files.diag(
                self.pkg.files.module_file_span(ModuleFileId(0)),
                crate::pkg::ENGINE_SCOPE_MSG,
            ));
            return Err(());
        }
        let host_scope = self.ctx.own_spec.pkg().to_string();
        let mut rows: Vec<HostRowEntry> = Vec::new();
        for (row, module) in host_rows {
            let reg_name: Box<str> = row.full_name(&host_scope).into();
            // the row resolves ONCE (L5c): the shapes answer their type
            // ids here — idempotent interning, so the call lane's
            // second resolve lands on the same rows — and the ids are
            // what `host_row_sigs` and every stage below hold
            let sig = (
                row.params.iter().map(|s| self.ctx.shape_ty(s)).collect(),
                self.ctx.shape_ty(&row.ret),
            );
            self.ctx.host_row_sigs.insert(reg_name.clone(), sig.clone());
            let id = self.ctx.intern(&reg_name);
            let fid = self
                .ctx
                .ensure_inst(Inst::plain(FnKey::HostThunk(rut_ir::Name::new(
                    id, reg_name,
                ))));
            rows.push((row, sig, module, id, fid));
        }
        Ok(HostRows { rows })
    }

    /// The offer table: `offer fn`s — the whole host-callable surface
    /// (`main` is an ordinary name: a `pub fn main` crosses no offer
    /// row, only the crossing-checked `offer fn`s do) — name → fid,
    /// after its bodies exist.
    fn offer_table(&self) -> Vec<(Box<str>, u32)> {
        let mut offers: Vec<(Box<str>, u32)> = Vec::new();
        for n in self.ctx.offers.clone() {
            if let Some(&f) = self.ctx.inst_map.get(&Inst::plain(FnKey::Free(n.clone()))) {
                offers.push((n.text.to_string().into(), f));
            }
        }
        offers
    }

    /// The trait-method slot table enumerates the FINAL trait table —
    /// after the second drain: the seeded bodies mint trait
    /// instantiations (a `Readable<T>` dispatch inside a seeded `get`),
    /// and a table snapshotted before them truncates their slots.
    fn iface_slots(&self) -> Vec<(u32, u32)> {
        let mut slots = Vec::new();
        for (i, t) in self.ctx.ifaces.iter().enumerate() {
            for m in 0..t.methods.len() {
                slots.push((i as u32, m as u32));
            }
        }
        slots
    }

    /// Resolve pc → (line, col) beside the byte-offset span table, HERE
    /// while the package's module-file map is in hand (the compiler's
    /// lowering carries byte offsets only). 1-based both; parallel to
    /// `spans` entry-for-entry, consumed lazily by the StackTrace members.
    /// Each frame's line is read from ITS module file's own table — over
    /// the normalized text the span indexes; never a caller's raw input,
    /// and never a scan of a joined text (there is none).
    fn resolve_positions(&mut self) {
        let files = self.ctx.files;
        for f in self.ctx.funcs.iter_mut() {
            f.pos = f
                .spans
                .iter()
                .map(|&(_, module_file, lo)| {
                    let at = InFile::new(ModuleFileId(module_file), Span::new(lo, lo));
                    (
                        files.line_of(at) + 1,
                        at.value.lo - files.line_start_of(at) + 1,
                    )
                })
                .collect();
        }
    }

    /// The linked-program shell: the instantiation ledger in canonical
    /// (sorted) order — the wire and the pack must be byte-deterministic
    /// for the same source. The sort keys are built ONCE per row
    /// (decorate-sort): the old comparator allocated three Strings per
    /// comparison, and a real module's ledger runs thousands of them.
    fn assemble(
        &mut self,
        exports: ModuleExports,
        offers: Vec<(Box<str>, u32)>,
        vtables: Vec<Vec<Vec<Option<u32>>>>,
        disposal: Vec<Vec<Option<u32>>>,
        slots: Vec<(u32, u32)>,
        window: TemplateWindow,
    ) -> Program {
        let mut ledger_types = std::mem::take(&mut self.ctx.ledger_types);
        ledger_types.sort_by_cached_key(|a| crate::link::inst_ty_key(&self.ctx.types, a));
        let mut ledger_fns = std::mem::take(&mut self.ctx.ledger_fns);
        ledger_fns.sort_by_cached_key(|a| (crate::link::inst_fn_key(&self.ctx.types, a), a.fid));
        let mut type_impls = std::mem::take(&mut self.ctx.type_impls);
        #[allow(clippy::unnecessary_sort_by)]
        // the plan's grep gate forbids the key-sorting method spelling here
        type_impls.sort_unstable_by(|a, b| (a.0, a.1).cmp(&(b.0, b.1)));
        type_impls.dedup();
        // the registry drain runs while the minted rows are still in hand —
        // `ctx.types` moves into the program below
        let (async_rows, yield_slot) = self.ctx.mint.drain(&self.ctx.types);
        Program {
            name: self.ctx.own_spec.to_string(),
            scope: self.scope,
            exports,
            types: std::mem::take(&mut self.ctx.types),
            ifaces: std::mem::take(&mut self.ctx.ifaces),
            iface_slots: slots,
            type_impls,
            vtables,
            // per-type disposal rows: `(target type, dispose func id)` per
            // `impl ..: Disposal` — the release path's table, flowing
            // module→link beside the vtables
            disposal_impls: disposal,
            async_rows,
            yield_slot,
            // a unit is not executable — `Linker::link` finishes the
            // merged program
            type_repr: Vec::new(),
            ref_regs: Vec::new(),
            data_ref_fields: Vec::new(),
            op_tags: Vec::new(),
            consts: std::mem::take(&mut self.ctx.consts),
            funcs: std::mem::take(&mut self.ctx.funcs),
            offers,
            inst_types: ledger_types,
            inst_fns: ledger_fns,
            templates: window.rows,
            template_stubs: window.stubs,
            template_first_fid: window.first_fid,
            template_end_fid: window.end_fid,
        }
    }
}
