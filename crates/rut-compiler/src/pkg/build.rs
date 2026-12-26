//! What ONE package compile owns while it runs — its diagnostics, its
//! instantiation queue, its declaration-cycle guard and the generic
//! check's scratch rows (Law 2's `Build`) — beside the program's code
//! it borrows: `program: &'r mut ProgramBuild` (`pkg/sink.rs`), the
//! sink every compile and every emission of one program walk lays
//! into. Private fields; every question and every write is a door
//! (every code-side door keeps its name and forwards). The schedule's
//! `assemble` consumes the program.

use rut_ast::lexer::diag::Diag;
use rut_ir::program::{ConstVal, FuncCode};
use rut_ir::types::TypeId;
use rut_ir::IdentId;
use std::collections::HashMap;

use crate::pkg::body::{Capture, LambdaSig};
use crate::pkg::scope::PkgScope;
use crate::pkg::sink::ProgramBuild;
use crate::pkg::state::{Inst, Types};
use crate::session::files::{ModuleFileSpan, PkgFiles};
use crate::session::Pkg;

/// What ONE package compile owns, beside the program's code it
/// borrows: the diagnostics, the instantiation slots' queue and the
/// declaration-cycle guard, and the generic check's foreign scratch
/// rows. The code itself — funcs, consts, the instantiation slots,
/// the ledger, the host signatures, the lambda tables — lives on
/// [`ProgramBuild`] (`pkg/sink.rs`).
pub(crate) struct Build<'a, 'r> {
    /// the package's module-file map — `err`'s diagnostics are born
    /// through it (a diagnostic is born with its module file's key)
    files: &'a PkgFiles,
    diags: Vec<Diag>,
    /// instantiations reserved but not yet compiled — the drain pops
    queue: Vec<Inst>,
    /// the generic-body check's foreign scratch rows: `(the foreign
    /// generic's name, args)` → the scratch row. Keyed by a name that
    /// is only ever asked inside one check — the check's own sink
    /// (this one, during the check) dies with it, never `Types`.
    scratch_insts: HashMap<(IdentId, Vec<TypeId>), TypeId>,
    /// the instantiation whose body is compiling right now (the
    /// declaration-cycle guard's active frame)
    active_inst: Option<Inst>,
    /// fresh queued instantiation → the instantiation being compiled
    /// when it was queued (the declaration-cycle guard's ancestry)
    inst_parent: HashMap<Inst, Inst>,
    /// THE PROGRAM'S CODE — the sink every compile and every emission
    /// of one program walk lays into; the schedule's `assemble`
    /// consumes it. Each package owns its `ProgramBuild` until the
    /// walk shares one (L1).
    program: &'r mut ProgramBuild,
}

impl<'a, 'r> Build<'a, 'r> {
    /// The emit sink, built whole over the package the load parsed —
    /// its files make `err`'s diagnostics; the code lands in
    /// `program`.
    pub(crate) fn over(pkg: &'a Pkg, program: &'r mut ProgramBuild) -> Build<'a, 'r> {
        Build {
            files: &pkg.files,
            diags: Vec::new(),
            queue: Vec::new(),
            scratch_insts: HashMap::new(),
            active_inst: None,
            inst_parent: HashMap::new(),
            program,
        }
    }

    /// The generic-body check's scratch sink: the check's own emit
    /// sink, over the caller's PRIVATE program (carrying the real
    /// program's `host_sigs` alone — [`Build::scratch_program`] mints
    /// it). The scratch's code, ledger and instantiation map die with
    /// the check.
    pub(crate) fn scratch(pkg: &'a Pkg, program: &'r mut ProgramBuild) -> Build<'a, 'r> {
        Build::over(pkg, program)
    }

    /// The program's code, re-lent — the ask's shape (L1): an emission
    /// borrows the ONE sink behind the consumer's handle while the
    /// consumer's own handles are suspended.
    pub(crate) fn lend_program(&mut self) -> &mut ProgramBuild {
        self.program
    }

    /// The generic-body check's private program: the real program's
    /// `host_sigs` alone — the lay resolved the shapes once (a checked
    /// body's `host fn` call reads them in the scratch, exactly as it
    /// would in the real sink); the scratch's code, ledger and
    /// instantiation map die with the check.
    pub(crate) fn scratch_program(&self) -> ProgramBuild {
        let mut p = ProgramBuild::new();
        p.copy_host_sigs_from(self.program);
        p
    }

    /// A host row's resolved `(params, ret)`, by its registration
    /// string — the declared rows' and the engine's native rows' one
    /// home. `None` = the key names no thunk (a minted WRAPPER keeps
    /// the code its mint already wrote).
    pub(crate) fn host_sig(&self, key: &str) -> Option<(Vec<TypeId>, TypeId)> {
        self.program.host_sig(key)
    }

    /// Record a host row's signature under its registration string —
    /// the lay's declared rows and the engine's native rows both
    /// arrive here (idempotent: the same key rewrites the same sig).
    pub(crate) fn record_host_sig(&mut self, key: Box<str>, sig: (Vec<TypeId>, TypeId)) {
        self.program.record_host_sig(key, sig);
    }

    // ---- the diagnostics ----

    /// A diagnostic row at a position — born with its module file's key;
    /// the "no position" sentinel stays bare.
    pub(crate) fn err(&mut self, at: ModuleFileSpan, msg: impl Into<String>) {
        let diag = if at.is_none() {
            Diag::new(at.span(), msg)
        } else {
            self.files.diag(at, msg)
        };
        self.diags.push(diag);
    }

    /// the ONE diagnostic list, read — a program leaves only with it
    /// empty
    pub(crate) fn diags(&self) -> &[Diag] {
        &self.diags
    }

    /// Extend the ONE list with prebuilt rows — the host walk's
    /// refusals and the parse gate's panel join the package's
    /// diagnostics.
    pub(crate) fn extend_diags(&mut self, rows: impl IntoIterator<Item = Diag>) {
        self.diags.extend(rows);
    }

    /// The list, taken — the schedule's answer to the graph on the
    /// failed path.
    pub(crate) fn take_diags(&mut self) -> Vec<Diag> {
        std::mem::take(&mut self.diags)
    }

    /// The offer table: `offer function`s — the whole host-callable surface
    /// (`main` is an ordinary name: an `export function main` crosses no offer
    /// row, only the crossing-checked `offer function`s do) — name → fid,
    /// after its bodies exist. `offers` is the checker's offer-name
    /// list, in declaration order; each offer's node comes from the filed
    /// offer ledger ([`PkgScope::offer_nodes_of`]) — the key names the
    /// declaration.
    pub(crate) fn offers_table(
        &self,
        scope: &PkgScope,
        offers: &[rut_ir::Name],
    ) -> Vec<(Box<str>, u32)> {
        let mut table: Vec<(Box<str>, u32)> = Vec::new();
        for n in offers {
            let Some((_, node)) = scope.offer_nodes_of().iter().find(|(on, _)| on.id == n.id)
            else {
                continue;
            };
            if let Some(f) = self
                .program
                .fid_of(&Inst::plain(crate::pkg::state::FnKey::Free(
                    scope.in_pkg(*node),
                )))
            {
                table.push((n.text.to_string().into(), f));
            }
        }
        table
    }

    /// Drop every diagnostic after `mark` — the diagnostic-swallow
    /// lanes' unwind (the inliner's splice probe, the record-literal
    /// trial; each already diagnosed its real cause elsewhere). No
    /// rollback beyond this one list.
    pub(crate) fn truncate_diags(&mut self, mark: usize) {
        self.diags.truncate(mark);
    }

    // ---- the code ----

    /// the code so far, read
    pub(crate) fn funcs(&self) -> &[FuncCode] {
        self.program.funcs()
    }

    /// Record the package's offers — the schedule's lay, after the
    /// bodies exist (the key names the declaration, the fid is its
    /// slot).
    pub(crate) fn record_offers(&mut self, offers: Vec<(Box<str>, u32)>) {
        self.program.extend_offers(offers);
    }

    /// Place a finished body at its reserved slot (the slot
    /// `reserve`/`reserve_aside` minted). The one write to an
    /// emitted body.
    pub(crate) fn place(&mut self, fid: u32, fc: FuncCode) {
        self.program.place(fid, fc);
    }

    /// Give a reserved slot its declared signature and terminator —
    /// the bodiless row's whole body (the intrinsic surface's stub;
    /// the stub-signature law resolves it under the instantiation's
    /// substitution, and every call is lowered before it can reach
    /// the stub).
    pub(crate) fn fill_stub(&mut self, fid: u32, params: Vec<TypeId>, ret: TypeId) {
        self.program.fill_stub(fid, params, ret);
    }

    /// A constant slot: reuse the row for this value, or append it.
    /// Answers `u32` — the `Op::Const` operand's own width (Decision
    /// 11: the old `u16` narrowed and widened for nothing).
    pub(crate) fn konst(&mut self, v: ConstVal) -> u32 {
        self.program.konst(v)
    }

    // ---- the instantiation slots and queue ----

    /// Reserve the instantiation's `FuncCode` slot AND queue its body:
    /// the deduped mint the roots ride (`ensure_inst`). `name` is the
    /// machine label the site already renders.
    pub(crate) fn reserve(&mut self, inst: Inst, name: &str) -> u32 {
        let (fid, fresh) = self.program.slot(&inst, name);
        if fresh {
            self.queue.push(inst);
        }
        fid
    }

    /// Reserve the slot WITHOUT queueing a body — the declaration-cycle
    /// arm of [`crate::pkg::mono::ensure_inst`]: the cycle's slot exists
    /// so recursion terminates; its body never compiles.
    pub(crate) fn reserve_aside(&mut self, inst: Inst, name: &str) -> u32 {
        self.program.slot(&inst, name).0
    }

    /// A bodyless slot with NO key at all — the generic-body check's
    /// placeholder arms: a call whose arguments still mention a
    /// `#<param>` row needs a fid to aim at, the check never RUNS the
    /// body, and the scratch sink (this one, during the check) dies
    /// with it. Nothing is queued, nothing is indexed, nothing ships.
    pub(crate) fn reserve_scratch(&mut self, name: &str) -> u32 {
        self.program.reserve_scratch(name)
    }

    /// An instantiation's slot, read.
    pub(crate) fn fid_of(&self, inst: &Inst) -> Option<u32> {
        self.program.fid_of(inst)
    }

    /// The next queued instantiation — the drain's pop.
    pub(crate) fn next_queued(&mut self) -> Option<Inst> {
        self.queue.pop()
    }

    /// The check's scratch row for a foreign generic's instantiation,
    /// if minted — the placeholder arm's memo (the check's own sink).
    pub(crate) fn scratch_inst_of(&self, decl: IdentId, args: &[TypeId]) -> Option<TypeId> {
        self.scratch_insts.get(&(decl, args.to_vec())).copied()
    }

    /// Record the check's scratch row for a foreign generic's
    /// instantiation — dies with the check's sink.
    pub(crate) fn record_scratch_inst(&mut self, decl: IdentId, args: Vec<TypeId>, ty: TypeId) {
        self.scratch_insts.insert((decl, args), ty);
    }

    /// The instantiation whose body is compiling now, read.
    pub(crate) fn active_inst(&self) -> Option<Inst> {
        self.active_inst.clone()
    }

    /// Set (or clear) the body currently compiling — the drain's
    /// declaration-cycle ancestry frame.
    pub(crate) fn set_active_inst(&mut self, inst: Option<Inst>) {
        self.active_inst = inst;
    }

    /// Record that `child` was queued while `parent` was compiling.
    pub(crate) fn record_inst_parent(&mut self, child: Inst, parent: Inst) {
        self.inst_parent.insert(child, parent);
    }

    /// Does `next` instantiate a declaration already compiling on the
    /// active ancestry chain (a fresh argument still closes a cycle)?
    pub(crate) fn declaration_cycle(&self, next: &Inst) -> bool {
        let mut cur = self.active_inst.as_ref();
        while let Some(c) = cur {
            if c.key == next.key {
                return true;
            }
            cur = self.inst_parent.get(c);
        }
        false
    }

    // ---- the body index ----

    /// A body's fid by its `(declaration, arguments, origins)` key —
    /// the ask's hit path (L4: one body per key, claimed at the mint).
    pub(crate) fn body_of(&self, key: &crate::pkg::state::InstKey) -> Option<u32> {
        self.program.body_of(key)
    }

    /// Index a body under its key — `ensure_inst`'s fresh arm.
    pub(crate) fn index_body(&mut self, key: crate::pkg::state::InstKey, fid: u32) {
        self.program.index_body(key, fid);
    }

    // ---- the lambda tables ----

    /// Record a lambda's capture list at its instantiation's fid (the
    /// creation site's scan).
    pub(crate) fn record_lambda(&mut self, fid: u32, caps: Vec<Capture>) {
        self.program.record_lambda(fid, caps);
    }

    /// A lambda instantiation's capture list, read.
    pub(crate) fn lambda_captures(&self, fid: u32) -> Vec<Capture> {
        self.program.lambda_captures(fid)
    }

    /// Record a lambda's resolved signature (params, ret, the creation
    /// site's substitution).
    pub(crate) fn record_lambda_sig(&mut self, fid: u32, sig: LambdaSig) {
        self.program.record_lambda_sig(fid, sig);
    }

    /// A lambda instantiation's recorded signature, read.
    pub(crate) fn lambda_sig(&self, fid: u32) -> Option<LambdaSig> {
        self.program.lambda_sig(fid)
    }

    // ---- the async block tables ----

    /// Record an `async { }` block's plan (the answer, the infer flag).
    pub(crate) fn record_block_sig(&mut self, fid: u32, sig: crate::pkg::body::AsyncBlockSig) {
        self.program.record_block_sig(fid, sig);
    }

    /// An `async { }` block instantiation's plan, read.
    pub(crate) fn block_sig(&self, fid: u32) -> Option<crate::pkg::body::AsyncBlockSig> {
        self.program.block_sig(fid)
    }

    /// Record the infer pass's harvested `return` types.
    pub(crate) fn record_block_founds(&mut self, fid: u32, founds: Vec<TypeId>) {
        self.program.record_block_founds(fid, founds);
    }

    /// Take the infer pass's harvested `return` types (one reader).
    pub(crate) fn take_block_founds(&mut self, fid: u32) -> Option<Vec<TypeId>> {
        self.program.take_block_founds(fid)
    }

    // ---- the placeholder-call stub ----

    /// Mint a bodyless bound-member stub (the generic-body check's
    /// placeholder call): a FuncCode with no body and no host — the
    /// stub shape the mirror law already uses. The check's scratch
    /// sink takes it: the stub exists so the call's type-checking
    /// (its signature, its widening) runs, and it DIES with the
    /// scratch — nothing records it. The stub's signature IS the
    /// bound member's — receiver included (the one-signature law);
    /// its machine label spells the placeholder row's own label.
    pub(crate) fn mint_member_stub(
        &mut self,
        types: &Types,
        param: TypeId,
        member: rut_ir::Name,
        params: Vec<TypeId>,
        ret: TypeId,
    ) -> u32 {
        self.program
            .mint_member_stub(types, param, member, params, ret)
    }
}
