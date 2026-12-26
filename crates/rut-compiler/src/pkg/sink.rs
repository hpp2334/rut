//! The program's code — what one program walk lays into together: the
//! funcs, the consts, the instantiation slots, the body index, the
//! host-row signatures and the lambda tables (L1's `ProgramBuild`).
//! The walk owns ONE of these per program; every package compile and
//! every emission borrows it. Private fields; every write is a door —
//! the compile's handle ([`crate::pkg::build::Build`]) forwards its
//! same-named doors here.

use rut_ir::program::{ConstVal, FuncCode};
use rut_ir::types::{TypeId, TY_NIL};
use std::collections::HashMap;

use crate::pkg::body::{Capture, LambdaSig};
use crate::pkg::state::{Inst, InstKey, Types};

/// The program's code: the funcs, the consts, the instantiation
/// slots, the body index, the host rows' signatures and the lambda
/// tables. Private fields; every question and every write is a door —
/// the compile's handle ([`crate::pkg::build::Build`]) forwards its
/// same-named doors here.
pub(crate) struct ProgramBuild {
    funcs: Vec<FuncCode>,
    consts: Vec<ConstVal>,
    /// monomorphization cache: instantiation → its `FuncCode` slot
    inst_map: HashMap<Inst, u32>,
    /// the body index (L4 — the claim is at the mint): one body per
    /// `(declaration, arguments, origins)` program-wide. Written when a
    /// body is reserved (`ensure_inst`'s fresh arm), read when one is
    /// asked for (`Emitter::emit`'s hit path).
    bodies: HashMap<InstKey, u32>,
    /// The host rows' signatures, keyed by the registration string
    /// (`pkg::path::name`): the package lay's declared rows and the
    /// engine's native rows — both homes in one map (Task J's). Read
    /// by `compile_host_thunk` (a declared row's thunk is the bodyless
    /// `FuncCode` whose `host` names the registration string the
    /// embedder binds) and asked by the local-call lane (the lay
    /// resolved the shapes once — the ask re-reads them). It rides the
    /// program's code beside the lambda signatures: the body compiler
    /// appends to it (an intrinsic call site mints its row lazily).
    host_sigs: HashMap<Box<str>, (Vec<TypeId>, TypeId)>,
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
    /// the `async { }` blocks' plans: the instantiation's fid → (the
    /// answer type, the infer flag). Recorded by the block's call site
    /// BEFORE the compile queue; the block body's compile reads it.
    /// Fid-keyed: one block node compiles once per enclosing generic
    /// substitution and each instantiation's plan is its own.
    block_sigs: HashMap<u32, crate::pkg::body::AsyncBlockSig>,
    /// the infer passes' harvest: block fid → each `return`'s (and the
    /// tail's) found type, in order. The call site unifies it into the
    /// answer type and re-compiles when the first guess missed.
    block_founds: HashMap<u32, Vec<TypeId>>,
    /// the offers: the `offer fn`s, as `(name, fn id)` — the names
    /// the host calls by string. Laid once by the package compile's
    /// schedule (each package's offers join the one table).
    offers: Vec<(Box<str>, u32)>,
}

impl ProgramBuild {
    /// The program's code, empty — the walk mints ONE per program
    /// compile and lends it to every package compile and emission.
    pub(crate) fn new() -> ProgramBuild {
        ProgramBuild {
            funcs: Vec::new(),
            consts: Vec::new(),
            inst_map: HashMap::new(),
            bodies: HashMap::new(),
            host_sigs: HashMap::new(),
            lambda_info: HashMap::new(),
            lambda_sigs: HashMap::new(),
            block_sigs: HashMap::new(),
            block_founds: HashMap::new(),
            offers: Vec::new(),
        }
    }

    /// The lay's host-row signatures, copied into THIS program — a
    /// unit's program and the generic-body check's scratch program
    /// answer the same host-call questions the real one does (the lay
    /// resolved the shapes once, before the emission or the check
    /// runs; a body's `host fn` call reads them here).
    pub(crate) fn copy_host_sigs_from(&mut self, laid: &ProgramBuild) {
        for (k, v) in &laid.host_sigs {
            self.host_sigs.insert(k.clone(), v.clone());
        }
    }

    /// A host row's resolved `(params, ret)`, by its registration
    /// string — the declared rows' and the engine's native rows' one
    /// home. `None` = the key names no thunk (a minted WRAPPER keeps
    /// the code its mint already wrote).
    pub(crate) fn host_sig(&self, key: &str) -> Option<(Vec<TypeId>, TypeId)> {
        self.host_sigs.get(key).cloned()
    }

    /// Record a host row's signature under its registration string —
    /// the lay's declared rows and the engine's native rows both
    /// arrive here (idempotent: the same key rewrites the same sig).
    pub(crate) fn record_host_sig(&mut self, key: Box<str>, sig: (Vec<TypeId>, TypeId)) {
        self.host_sigs.insert(key, sig);
    }

    // ---- the code ----

    /// the code so far, read
    pub(crate) fn funcs(&self) -> &[FuncCode] {
        &self.funcs
    }

    /// The code, taken — the walk's finish moves it onto the Program.
    pub(crate) fn take_funcs(&mut self) -> Vec<FuncCode> {
        std::mem::take(&mut self.funcs)
    }

    /// The consts, taken — the walk's finish moves them onto the
    /// Program.
    pub(crate) fn take_consts(&mut self) -> Vec<ConstVal> {
        std::mem::take(&mut self.consts)
    }

    /// The offers, taken — the walk's finish moves them onto the
    /// Program.
    pub(crate) fn take_offers(&mut self) -> Vec<(Box<str>, u32)> {
        std::mem::take(&mut self.offers)
    }

    /// A package's offers join the one table (the schedule's lay).
    pub(crate) fn extend_offers(&mut self, offers: Vec<(Box<str>, u32)>) {
        self.offers.extend(offers);
    }

    /// Place a finished body at its reserved slot (the slot
    /// `reserve`/`reserve_aside` minted). The one write to an
    /// emitted body.
    pub(crate) fn place(&mut self, fid: u32, fc: FuncCode) {
        self.funcs[fid as usize] = fc;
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
    /// Answers `u32` — the `Op::Const` operand's own width.
    pub(crate) fn konst(&mut self, v: ConstVal) -> u32 {
        if let Some(i) = self.consts.iter().position(|c| *c == v) {
            return i as u32;
        }
        self.consts.push(v);
        self.consts.len() as u32 - 1
    }

    // ---- the instantiation slots ----

    /// The slot half of both reserve doors: dedup, the slot's address,
    /// the placeholder `FuncCode`. `true` = a FRESH slot — the caller
    /// queues (or not).
    pub(crate) fn slot(&mut self, inst: &Inst, name: &str) -> (u32, bool) {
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

    /// A bodyless slot with NO key at all — the generic-body check's
    /// placeholder arms: a call whose arguments still mention a
    /// `#<param>` row needs a fid to aim at, the check never RUNS the
    /// body, and the scratch sink (this one, during the check) dies
    /// with it. Nothing is queued, nothing is indexed, nothing ships.
    pub(crate) fn reserve_scratch(&mut self, name: &str) -> u32 {
        let fid = self.funcs.len() as u32;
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
        fid
    }

    /// An instantiation's slot, read.
    pub(crate) fn fid_of(&self, inst: &Inst) -> Option<u32> {
        self.inst_map.get(inst).copied()
    }

    // ---- the body index ----

    /// A body's fid by its `(declaration, arguments, origins)` key —
    /// the ask's hit path (one body per key program-wide, L4).
    pub(crate) fn body_of(&self, key: &InstKey) -> Option<u32> {
        self.bodies.get(key).copied()
    }

    /// Index a body under its key — `ensure_inst`'s fresh arm, the
    /// claim at the mint.
    pub(crate) fn index_body(&mut self, key: InstKey, fid: u32) {
        self.bodies.entry(key).or_insert(fid);
    }

    // ---- the instantiation slots ----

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

    /// Record an `async { }` block's plan for its instantiation.
    pub(crate) fn record_block_sig(&mut self, fid: u32, sig: crate::pkg::body::AsyncBlockSig) {
        self.block_sigs.insert(fid, sig);
    }

    /// The plan of one `async { }` block instantiation, if recorded.
    pub(crate) fn block_sig(&self, fid: u32) -> Option<crate::pkg::body::AsyncBlockSig> {
        self.block_sigs.get(&fid).copied()
    }

    /// Record the infer pass's harvested `return` types of one block body.
    pub(crate) fn record_block_founds(&mut self, fid: u32, founds: Vec<TypeId>) {
        self.block_founds.insert(fid, founds);
    }

    /// Take the infer pass's harvested `return` types (one reader — the call site's unification).
    pub(crate) fn take_block_founds(&mut self, fid: u32) -> Option<Vec<TypeId>> {
        self.block_founds.remove(&fid)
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
