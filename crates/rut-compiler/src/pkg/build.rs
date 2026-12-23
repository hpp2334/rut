//! What one package compile emits — the code, the diagnostics, the
//! instantiation slots and queue, the ledgers, the lambda tables and
//! consts (Law 2's `Build`: the emit sink is one value).
//! Private fields; every write is a door. The schedule's `assemble`
//! consumes it.

use rut_ast::lexer::diag::Diag;
use rut_ir::program::{ConstVal, FuncCode};
use rut_ir::types::{TypeId, TY_NIL};
use std::collections::HashMap;

use crate::pkg::body::{Capture, LambdaSig};
use crate::pkg::state::Inst;
use crate::pkg::state::Types;
use crate::session::files::{ModuleFileSpan, PkgFiles};

/// What one package compile emits. The code, the diagnostics, the
/// instantiation slots and queue, the ledgers, the lambda tables, the
/// consts and the host rows' signatures (Law 2's `Build`:
/// the emit sink is one value); every question and every write is a
/// door. The schedule's `assemble` consumes it.
pub(crate) struct Build<'a> {
    /// the package's module-file map — `err`'s diagnostics are born
    /// through it (a diagnostic is born with its module file's key)
    files: &'a PkgFiles,
    funcs: Vec<FuncCode>,
    consts: Vec<ConstVal>,
    diags: Vec<Diag>,
    /// monomorphization cache: instantiation → its `FuncCode` slot
    inst_map: HashMap<Inst, u32>,
    /// instantiations reserved but not yet compiled — the drain pops
    queue: Vec<Inst>,
    /// the instantiation whose body is compiling right now (the
    /// declaration-cycle guard's active frame)
    active_inst: Option<Inst>,
    /// fresh queued instantiation → the instantiation being compiled
    /// when it was queued (the declaration-cycle guard's ancestry)
    inst_parent: HashMap<Inst, Inst>,
    /// the instantiation fn ledger rows this package minted — copied onto
    /// the Program for link's unification
    ledger_fns: Vec<rut_ir::program::InstFn>,
    /// lambda capture lists, filled when the lambda is created:
    /// the instantiation's fid → one `Capture` per capture. `cell:
    /// Some` marks a promoted binding — the closure shares the
    /// binding's slot cell (the capture law); `None` is the
    /// immediate-slot copy. Fid-keyed (not node-keyed): one lambda
    /// node compiles once per enclosing generic substitution, and
    /// each instantiation's closure carries its own captures-as-typed.
    lambda_info: HashMap<u32, Vec<Capture>>,
    /// lambda signatures: the instantiation's fid → (resolved param
    /// types incl. expected-type inference, ret type, the creation
    /// site's substitution). The substitution re-arms the body
    /// compiler's type env — a lambda nested inside a generic
    /// fn/method resolves its annotations (and any lambda it creates)
    /// against the enclosing generics, which its own package-local Inst
    /// key carries as the instantiation's identity.
    lambda_sigs: HashMap<u32, LambdaSig>,
    /// The host rows' signatures, keyed by the registration string
    /// (`pkg::path::name`): the package lay's declared rows and the
    /// engine's native rows — both homes in one map (Task J's). Read
    /// by `compile_host_thunk` (a declared row's thunk is the bodyless
    /// `FuncCode` whose `host` names the registration string the
    /// embedder binds) and asked by the local-call lane (the lay
    /// resolved the shapes once — the ask re-reads them). It rides the
    /// emit sink beside `lambda_sigs`: the body compiler appends to it
    /// (an intrinsic call site mints its row lazily), and the scope is
    /// a shared borrow there — what a body writes lives in `Build`.
    host_sigs: HashMap<Box<str>, (Vec<TypeId>, TypeId)>,
}

impl<'a> Build<'a> {
    /// The emit sink, built whole over the package the load parsed —
    /// its files make `err`'s diagnostics.
    pub(crate) fn new(files: &'a PkgFiles) -> Build<'a> {
        Build {
            files,
            funcs: Vec::new(),
            consts: Vec::new(),
            diags: Vec::new(),
            inst_map: HashMap::new(),
            queue: Vec::new(),
            active_inst: None,
            inst_parent: HashMap::new(),
            ledger_fns: Vec::new(),
            lambda_info: HashMap::new(),
            lambda_sigs: HashMap::new(),
            host_sigs: HashMap::new(),
        }
    }

    /// A host row's resolved `(params, ret)`, by its registration
    /// string — the declared rows' and the engine's native rows' one
    /// home. `None` = the key names no thunk (a minted WRAPPER keeps
    /// the code its mint already wrote).
    pub(crate) fn host_sig(&self, key: &str) -> Option<(Vec<TypeId>, TypeId)> {
        self.host_sigs.get(key).cloned()
    }

    /// The lay's host-row signatures, copied into THIS sink — the
    /// generic-body check's scratch build answers the same host-call
    /// questions the real one does (the lay resolved the shapes once,
    /// before the check runs; a checked body's `host fn` call reads
    /// them here).
    pub(crate) fn copy_host_sigs_from(&mut self, laid: &Build<'_>) {
        for (k, v) in &laid.host_sigs {
            self.host_sigs.insert(k.clone(), v.clone());
        }
    }

    /// Record a host row's signature under its registration string —
    /// the lay's declared rows and the engine's native rows both
    /// arrive here (idempotent: the same key rewrites the same sig).
    pub(crate) fn record_host_sig(&mut self, key: Box<str>, sig: (Vec<TypeId>, TypeId)) {
        self.host_sigs.insert(key, sig);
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

    /// The offer table: `offer fn`s — the whole host-callable surface
    /// (`main` is an ordinary name: a `pub fn main` crosses no offer
    /// row, only the crossing-checked `offer fn`s do) — name → fid,
    /// after its bodies exist. `offers` is the checker's offer-name
    /// list, in declaration order.
    pub(crate) fn offers_table(&self, offers: &[rut_ir::Name]) -> Vec<(Box<str>, u32)> {
        let mut table: Vec<(Box<str>, u32)> = Vec::new();
        for n in offers {
            if let Some(&f) = self
                .inst_map
                .get(&Inst::plain(crate::pkg::state::FnKey::Free(n.clone())))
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
        &self.funcs
    }

    /// The code, mutable — the position resolve's one write (the
    /// assemble's `pos` fill). Every other write goes through
    /// [`Build::place`]/[`Build::fill_stub`].
    pub(crate) fn funcs_mut(&mut self) -> &mut Vec<FuncCode> {
        &mut self.funcs
    }

    /// The code, taken — `assemble` moves it onto the Program.
    pub(crate) fn take_funcs(&mut self) -> Vec<FuncCode> {
        std::mem::take(&mut self.funcs)
    }

    /// The consts, taken — `assemble` moves them onto the Program.
    pub(crate) fn take_consts(&mut self) -> Vec<ConstVal> {
        std::mem::take(&mut self.consts)
    }

    /// The fn ledger, mutable — `assemble`'s canonical sort.
    pub(crate) fn ledger_fns_mut(&mut self) -> &mut Vec<rut_ir::program::InstFn> {
        &mut self.ledger_fns
    }

    /// Place a finished body at its reserved slot (the slot
    /// `reserve`/`reserve_aside` minted). The one write to an
    /// emitted body.
    pub(crate) fn place(&mut self, fid: u32, fc: FuncCode) {
        self.funcs[fid as usize] = fc;
    }

    /// Append a whole body — the mints that lay their OWN slot (the
    /// start wrappers; the member stubs) rather than reserving one.
    /// Answers the appended fid.
    pub(crate) fn append(&mut self, fc: FuncCode) -> u32 {
        let fid = self.funcs.len() as u32;
        self.funcs.push(fc);
        fid
    }

    /// Give a reserved slot its declared signature and terminator —
    /// the bodiless row's whole body (the intrinsic surface's stub;
    /// the stub-signature law resolves it under the instantiation's
    /// substitution, and every call is lowered before it can reach
    /// the stub).
    pub(crate) fn fill_stub(&mut self, fid: u32, params: Vec<TypeId>, ret: TypeId) {
        let fc = &mut self.funcs[fid as usize];
        fc.params = params;
        fc.ret = ret;
        // a body always ends in its terminator (the compiler's
        // well-formedness law)
        fc.code = vec![rut_ir::ops::Op::Ret { val: None }];
    }

    /// A constant slot: reuse the row for this value, or append it.
    pub(crate) fn konst(&mut self, v: ConstVal) -> u16 {
        if let Some(i) = self.consts.iter().position(|c| *c == v) {
            return i as u16;
        }
        self.consts.push(v);
        (self.consts.len() - 1) as u16
    }

    // ---- the instantiation slots and queue ----

    /// The slot half of both reserve doors: dedup, the slot's address,
    /// the placeholder `FuncCode`. `true` = a FRESH slot — the caller
    /// queues (or not).
    fn slot(&mut self, inst: &Inst, name: &str) -> (u32, bool) {
        if let Some(&f) = self.inst_map.get(inst) {
            return (f, false);
        }
        // reserve the slot with a placeholder so recursion terminates
        let fid = self.funcs.len() as u32;
        self.inst_map.insert(inst.clone(), fid);
        self.funcs.push(FuncCode {
            name: name.into(),
            params: vec![],
            ret: TY_NIL,
            n_captures: 0,
            regs: vec![],
            argv: vec![],
            labels: vec![],
            code: vec![],
            spans: vec![],
            pos: vec![],
            host: None,
        });
        (fid, true)
    }

    /// Reserve the instantiation's `FuncCode` slot AND queue its body:
    /// the deduped mint the roots ride (`ensure_inst`). `name` is the
    /// machine label the site already renders.
    pub(crate) fn reserve(&mut self, inst: Inst, name: &str) -> u32 {
        let (fid, fresh) = self.slot(&inst, name);
        if fresh {
            self.queue.push(inst);
        }
        fid
    }

    /// Reserve the slot WITHOUT queueing a body — the mirror arm
    /// (`mirror_inst`): a mirror fn has no body here. The ledger row
    /// names the declaring package, so LINK redirects the mirror onto
    /// the owner's compiled copy and drops the bodyless stub.
    pub(crate) fn reserve_aside(&mut self, inst: Inst, name: &str) -> u32 {
        self.slot(&inst, name).0
    }

    /// An instantiation's slot, read.
    pub(crate) fn fid_of(&self, inst: &Inst) -> Option<u32> {
        self.inst_map.get(inst).copied()
    }

    /// The next queued instantiation — the drain's pop.
    pub(crate) fn next_queued(&mut self) -> Option<Inst> {
        self.queue.pop()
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

    // ---- the ledgers ----

    /// A fn ledger row — the owner-anchored `(owner, decl, args)` row
    /// link unifies instantiations through.
    pub(crate) fn ledger_fn(&mut self, row: rut_ir::program::InstFn) {
        self.ledger_fns.push(row);
    }

    // ---- the lambda tables ----

    /// Record a lambda's capture list at its instantiation's fid (the
    /// creation site's scan).
    pub(crate) fn record_lambda(&mut self, fid: u32, caps: Vec<Capture>) {
        self.lambda_info.insert(fid, caps);
    }

    /// A lambda instantiation's capture list, read.
    pub(crate) fn lambda_captures(&self, fid: u32) -> Vec<Capture> {
        self.lambda_info.get(&fid).cloned().unwrap_or_default()
    }

    /// Record a lambda's resolved signature (params, ret, the creation
    /// site's substitution).
    pub(crate) fn record_lambda_sig(&mut self, fid: u32, sig: LambdaSig) {
        self.lambda_sigs.insert(fid, sig);
    }

    /// A lambda instantiation's recorded signature, read.
    pub(crate) fn lambda_sig(&self, fid: u32) -> Option<LambdaSig> {
        self.lambda_sigs.get(&fid).cloned()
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
        types: &Types<'_>,
        param: TypeId,
        member: rut_ir::Name,
        params: Vec<TypeId>,
        ret: TypeId,
    ) -> u32 {
        // the machine label is the placeholder row's own label plus
        // the member (`#T.$decode`)
        let fname: Box<str> = format!("{}.${}", types.name(param), member.text).into();
        let fid = self.funcs.len() as u32;
        self.funcs.push(FuncCode {
            name: fname,
            params,
            ret,
            n_captures: 0,
            regs: vec![],
            argv: vec![],
            labels: vec![],
            code: vec![],
            spans: vec![],
            pos: vec![],
            host: None,
        });
        fid
    }
}
