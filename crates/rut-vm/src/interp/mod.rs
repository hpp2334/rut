//! The interpreter loop: one struct, one thread, one heap.
//! Register frames, typed ops, traps as `Err(Trap)` (never Rust panics),
//! fuel ticking per op and the heap charged per allocation. Traps are
//! catchable only at the host boundary.
//!
//! The ACTIVE frame lives directly on the `Vm` (`cur_*`); calls push it
//! onto `frames` and rets pop — keeps register access borrow-friendly.

use crate::heap::{cell_of, CellData, CellVal, Heap, OpaqueRef, Slot, Trap, TrapKind};
use rut_core::binary::{ConstVal, Program};
use rut_core::ops::*;
use rut_core::types::{PrimTy, Repr, TyKind, TypeId};
use std::rc::Rc;
use std::time::Duration;

mod boundary;
pub mod builder;
mod completer;
mod host;
mod native;
mod ops;
mod ret;
mod run;
mod scalar;
mod step;
mod threaded;
mod util;

pub use boundary::{CallArg, CallArgs, Ret};
pub use builder::{IntoVmParts, VmBuilder, VmError, VmParts};
pub use completer::{Completer, HostWakes, HostWakesHandle, FAILED, PENDING, READY};
use host::HostSlot;
pub use host::{ExpectedHostFns, HostPkg, HostPkgContext, HostRegistry};
pub(crate) use ret::RootRet;

// free helpers live in the submodules; pull them into `interp` so the
// sibling modules reach them through `use super::*`
use util::*;

// the host ring converts host values under a declared type; the integer
// fit check is the engine's one numeric gate for that crossing (the
// `Value` encode walks `scalar::fits`)
pub(crate) use scalar::fits;

/// A const-pool string materialized into a heap slot at load (immortal:
/// the module keeps the Slot alive for the program's lifetime).
fn const_to_slot(c: &ConstVal, heap: &Heap) -> Result<Slot, String> {
    Ok(match c {
        ConstVal::I64(v) => Slot::int(*v),
        ConstVal::F64(v) => Slot::float(*v),
        ConstVal::Bool(v) => Slot::bool(*v),
        ConstVal::Str(s) => heap
            .alloc_str(s.clone())
            .map_err(|t| format!("load: {}", t.msg))?,
        ConstVal::TypeId(t) => Slot::int(*t as i64),
    })
}

#[derive(Clone, Debug)]
pub struct Limits {
    pub fuel: Option<u64>,
    pub heap_limit_bytes: Option<u64>,
    pub interrupt_every: u32,
}

impl Default for Limits {
    fn default() -> Limits {
        Limits {
            fuel: None,
            heap_limit_bytes: None,
            interrupt_every: 1024,
        }
    }
}

struct SavedFrame {
    func: u32,
    pc: u32,
    regs: Vec<Slot>,
    ret_dst: Option<Reg>,
}

/// The full interpreter cursor, swappable for a re-entrant `vm.call`
/// (a host fn may call back into rut). The outer frame's
/// registers and frame stack are stashed while the nested call runs on a
/// fresh stack; both Ok and Trap restore the outer cursor exactly, so a
/// propagated nested trap leaves the outer frame resumable.
struct InterpCursor {
    frames: Vec<SavedFrame>,
    func: u32,
    pc: u32,
    regs: Vec<Slot>,
    ret_dst: Option<Reg>,
}

pub struct Vm {
    pub prog: Rc<Program>,
    pub(crate) heap: Heap,
    frames: Vec<SavedFrame>,
    // active frame
    cur_func: u32,
    cur_pc: u32,
    cur_regs: Vec<Slot>,
    cur_ret_dst: Option<Reg>,
    running: bool,
    /// the raw-root-ret capture for the dispatch lane's nested run
    /// ([`Vm::call_fid_ret_slot`]): when set, the root `Ret` lands its
    /// slot here (the pending reference transfers) instead of decoding
    /// through the host `Value` row
    root_ret_raw: bool,
    root_ret_slot: Option<Slot>,
    fuel: Option<u64>,
    pub fuel_used: u64,
    interrupt_every: u32,
    since_check: u32,
    /// the dispatch table, dense by func idx — the `Vm::new` join
    /// built it from the registry; the hot path copies one
    /// `HostSlot` (a code pointer, a state word, the declared return)
    /// and dispatches. No Rc, no name work, no allocation.
    host_slots: Vec<HostSlot>,
    /// the boxed host bodies — `host_slots[i].ctx` points into these;
    /// owning them keeps every ctx word valid for the machine's lifetime
    /// (single thread)
    /// (dead_code is the point: nothing reads it — owning the boxes
    /// keeps every `host_slots[i].ctx` word valid for the machine's
    /// lifetime)
    #[allow(dead_code)]
    host_keep: Vec<Box<dyn std::any::Any>>,
    /// the trap channel: a host body records its trap here instead of
    /// returning `Result`; `call_host` checks the flag the moment the
    /// body returns — the trap fires before the dst write
    host_trap: Option<Trap>,
    /// reused arg-snapshot spill for host arities past `INLINE_ARITY`
    /// (never taken in practice; the stack covers the common case)
    slot_scratch: Vec<Slot>,
    const_slots: Vec<Slot>,
    /// recycled per-frame register files (avoids a Vec alloc per call)
    reg_pool: Vec<Vec<Slot>>,
    /// per-function indices of reference-typed registers — `do_ret` only
    /// needs to release these, so it skips the type-table lookup per slot
    ref_regs: Vec<Vec<u16>>,
    /// per-type indices of reference-typed fields, for fused construction
    data_ref_fields: Vec<Vec<u16>>,
    /// `type_repr[t]` — the baked representation of type `t` (no runtime
    /// type-table match)
    type_repr: Vec<Repr>,
    /// per-function dispatch tags for `rut-vm-threaded` (one per op)
    op_tags: Vec<Vec<u8>>,
    /// threaded handler table, built once and reused across bails
    thread_table: rut_vm_threaded::Table<Vm>,
    // ---- the async driving loop ----
    /// launched/parked frames to (re)drive — plain cell handles, each
    /// queue entry owning one reference (retained on enqueue, released
    /// on pop)
    ready: std::collections::VecDeque<Slot>,
    /// sleep deadlines (the VM's virtual clock) → the frames they wake
    timers: std::collections::BTreeMap<u64, Vec<Slot>>,
    /// the virtual clock (deterministic: hosts advance it explicitly)
    now_ms: u64,
    /// every `Future<T>` instantiation's `yield` slot — `drive` tries
    /// them in order off the receiver's vtable row
    future_yield_slots: Vec<u32>,
    /// the host future lane: the minted `#hframe@` frame types (the
    /// boot scan finds them by their reserved prefix). A frame of one
    /// of these types completes through the poll set, not a compiled
    /// body.
    host_frames: Vec<u32>,
    /// host futures parked on their Completers — the driving loop's
    /// poll set. Each entry owns one reference (as `ready` does); the
    /// poll drives each once per spin, releases on completion, and
    /// keeps pending entries for the next spin.
    host_pending: Vec<Slot>,
    /// the machine's ONE wake cell — the registry's Arc, carried over
    /// by the boot join. Every host future's settle bumps it
    /// (`Completer::complete`/`fail` → `HostWakes::bump`), so a
    /// driving loop parked on it wakes exactly when a settle lands.
    /// One cell per machine, shared by every host future in it.
    host_wakes: HostWakesHandle,
    /// the wake-cell epoch the CURRENT driving turn's poll started at:
    /// `run_until_idle` snapshots it before each `run_ready`, and
    /// `wait_hosts` parks for a settle SINCE it. A settle that lands
    /// between the poll and the park moves the cell past this epoch,
    /// so the park answers at once and the loop re-polls (the
    /// race-free re-check — a park against the post-poll epoch could
    /// hang on work that already landed). Single-threaded machine:
    /// a `Cell`, no sync.
    host_seen: std::cell::Cell<u64>,
    /// the engine-minted cx record type (found by name; None when the
    /// program never mentions async)
    cx_ty: Option<TypeId>,
}

/// Const-generic op codes for the scalar op bodies: the opcode is
/// the operation, so each specialized `addi`/`andi`/`lti`/... instantiates a
/// monomorphic body and the `match OP` folds without relying on inlining.
/// (Enums can't be const generic params on stable, hence the `i32` codes.)
const IOP_ADD: i32 = 0;
const IOP_SUB: i32 = 1;
const IOP_MUL: i32 = 2;
const IOP_DIV: i32 = 3;
const IOP_MOD: i32 = 4;

const BOP_AND: i32 = 0;
const BOP_OR: i32 = 1;
const BOP_XOR: i32 = 2;
const BOP_SHL: i32 = 3;
const BOP_SHR: i32 = 4;
const BOP_WRAPSHL: i32 = 5;

/// Compare codes are shared by the int and float bodies (the operation is the
/// same, only the operand interpretation differs).
const COP_EQ: i32 = 0;
const COP_NE: i32 = 1;
const COP_LT: i32 = 2;
const COP_GT: i32 = 3;
const COP_LE: i32 = 4;
const COP_GE: i32 = 5;

const FOP_ADD: i32 = 0;
const FOP_SUB: i32 = 1;
const FOP_MUL: i32 = 2;
const FOP_DIV: i32 = 3;
const FOP_MOD: i32 = 4;

const TY_ANY: TypeId = u32::MAX;

/// The disposal struct's surface spelling — core's `DisposalContext`
/// (the engine mints it per `[disposal]` call).
const DISPOSAL_CONTEXT_TYPE: &str = "DisposalContext";

impl Vm {
    /// The construction door — `Vm::builder().program(..)..build()` for
    /// the raw shape, `Vm::new_from_compiled(..)` for a compiled value.
    /// `Vm::new` is crate-internal; every embedder boots through the
    /// builder ([`builder`]).
    pub fn builder() -> crate::interp::VmBuilder {
        crate::interp::VmBuilder::default()
    }

    /// Boot the machine. `registry` is the embedder's host-fn binding
    /// table — built BEFORE the Vm (an embedder depends
    /// on nothing else) and consumed here: every host thunk the program
    /// declares is resolved against it, so a declared-but-unbound fn is
    /// a construction error, never a mid-run trap. Call
    /// `HostRegistry::verify_against` first for the full
    /// contract (it also checks the bound-but-undeclared direction).
    ///
    /// Crate-internal — the only construction door is
    /// [`Vm::builder`](super::builder::VmBuilder).
    pub(crate) fn new(
        prog: Rc<Program>,
        limits: &Limits,
        mut registry: HostRegistry,
    ) -> Result<Vm, Trap> {
        // the machine's ONE wake cell — the registry mints it, the
        // builder carries it here (the identity law: the registry's
        // Arc and the Vm's are the same object)
        let host_wakes = registry.wakes();
        // ---- the host join ----
        // Resolve every host thunk's binding NOW; slots are dense by
        // func idx, one row each: the adapter code pointer, the boxed
        // body's ctx word, the declared return for the refcount law,
        // and the return's is-ref verdict frozen as a bit (phase 2 —
        // the write-back used to re-derive it per call).
        let type_repr: Vec<Repr> = prog
            .types
            .types
            .iter()
            .map(|t| match &t.kind {
                TyKind::Prim(p) => Repr::Prim(*p),
                TyKind::Nil | TyKind::Fn { .. } => Repr::Any,
                _ => Repr::Ref,
            })
            .collect();
        let mut host_slots: Vec<HostSlot> = Vec::with_capacity(prog.funcs.len());
        let mut host_keep: Vec<Box<dyn std::any::Any>> = Vec::new();
        for fc in prog.funcs.iter() {
            match fc.host_id {
                Some(hid) => {
                    let name = prog.interner.name(hid);
                    let b = registry.take_binding(name).ok_or_else(|| {
                        Trap::new(
                            TrapKind::Invalid,
                            format!(
                                "host fn `{name}` is declared by the program but never bound — \
                                 register the body in the HostRegistry before Vm::new"
                            ),
                        )
                    })?;
                    if let Some(k) = b.keep {
                        host_keep.push(k);
                    }
                    // the exact `Vm::is_ref` predicate, evaluated once
                    // here; a degenerate program (ret id missing from
                    // the table — the unbound-thunk check below is the
                    // error that matters) reads Any, never a panic
                    let ret_is_ref = fc.ret != TY_ANY
                        && type_repr
                            .get(fc.ret as usize)
                            .copied()
                            .unwrap_or(Repr::Any)
                            .is_ref();
                    host_slots.push(HostSlot {
                        code: b.code,
                        ctx: b.ctx,
                        ret_is_ref,
                    });
                }
                None => host_slots.push(HostSlot::NEVER),
            }
        }
        let heap = Heap::new(
            limits.heap_limit_bytes,
            crate::heap::ReleasePlan::build(&prog.types, &prog.funcs),
            prog.disposal_impls.clone(),
        );
        let mut const_slots = Vec::with_capacity(prog.consts.len());
        for c in &prog.consts {
            let s = const_to_slot(c, &heap).map_err(|m| Trap::new(TrapKind::Invalid, m))?;
            const_slots.push(s);
        }
        let ref_regs: Vec<Vec<u16>> = prog
            .funcs
            .iter()
            .map(|f| {
                f.regs
                    .iter()
                    .enumerate()
                    .filter(|(_, &ty)| prog.types.is_ref(ty))
                    .map(|(i, _)| i as u16)
                    .collect()
            })
            .collect();
        let data_ref_fields: Vec<Vec<u16>> = prog
            .types
            .types
            .iter()
            .map(|t| match &t.kind {
                TyKind::Data { fields } => fields
                    .iter()
                    .enumerate()
                    .filter(|(_, fd)| prog.types.repr_of(fd.ty).is_ref())
                    .map(|(i, _)| i as u16)
                    .collect(),
                // `?T`: a one-slot nullable box retains its payload
                TyKind::Opt { elem } => {
                    if prog.types.repr_of(*elem).is_ref() {
                        vec![0]
                    } else {
                        Vec::new()
                    }
                }
                _ => Vec::new(),
            })
            .collect();
        // precompute the threaded dispatch tags (one per op)
        let op_tags: Vec<Vec<u8>> = prog
            .funcs
            .iter()
            .map(|f| f.code.iter().map(rut_vm_threaded::tag_of).collect())
            .collect();
        let thread_table = rut_vm_threaded::build_table::<Vm>();
        // the async driving loop's boot scan: every trait
        // named `Future<..>` contributes its `yield` slot, and the cx
        // record is the `RunContext`-named Data type — both minted by
        // the compiler; programs without async scan to empty
        let mut future_yield_slots: Vec<u32> = Vec::new();
        for (tid, t) in prog.ifaces.iter().enumerate() {
            if prog.interner.name(t.name).starts_with("Future<") {
                if let Some(slot) = prog
                    .iface_slots
                    .iter()
                    .position(|&(tr, m)| tr == tid as u32 && m == 0)
                {
                    future_yield_slots.push(slot as u32);
                }
            }
        }
        // `Future<T>` is the intrinsic core struct now, not an iface row:
        // the weave still fills a designated vtable slot on each FRAME type
        // (`#frame@…`, `#hframe@…`, the engine mints). Collect every
        // filled slot on a frame-named row — a frame's vtable carries
        // exactly its `yield` fill.
        for (tid, t) in prog.types.types.iter().enumerate() {
            let name = prog.interner.name(t.name);
            let frame = name.starts_with(rut_core::async_frame::FRAME_PREFIX)
                || name.starts_with(rut_core::async_frame::HOST_FRAME_PREFIX);
            if !frame {
                continue;
            }
            if let Some(row) = prog.vtables.get(tid) {
                for (slot, ent) in row.iter().enumerate() {
                    if ent.is_some() && !future_yield_slots.contains(&(slot as u32)) {
                        future_yield_slots.push(slot as u32);
                    }
                }
            }
        }
        // the cx struct is core's intrinsic `RunContext`; the compiled
        // type name may carry its module path
        let cx_ty: Option<TypeId> = prog
            .types
            .types
            .iter()
            .enumerate()
            .find(|(_, t)| {
                matches!(t.kind, TyKind::Data { .. }) && {
                    let n = prog.interner.name(t.name);
                    n == rut_core::async_frame::RUN_CONTEXT_TYPE
                        || n.rsplit("::").next() == Some(rut_core::async_frame::RUN_CONTEXT_TYPE)
                }
            })
            .map(|(i, _)| i as TypeId);
        // the struct layout is engine law: `RunContext` carries its `h`
        // frame token in field 0 (a struct user code cannot construct)
        if let Some(ct) = cx_ty {
            if !matches!(prog.types.kind(ct), TyKind::Data { fields } if !fields.is_empty()) {
                return Err(Trap::new(
                    TrapKind::Invalid,
                    "the core `RunContext` struct must carry its `h` opaque field",
                ));
            }
        }
        // the host future lane (phase 4): the minted `#hframe@` frame
        // types — reserved prefix, so the name IS the marker (no
        // program-side wire field; VERSION untouched)
        let host_frames: Vec<u32> = prog
            .types
            .types
            .iter()
            .enumerate()
            .filter(|(_, t)| {
                prog.interner
                    .name(t.name)
                    .starts_with(rut_core::async_frame::HOST_FRAME_PREFIX)
            })
            .map(|(i, _)| i as u32)
            .collect();
        Ok(Vm {
            prog,
            heap,
            frames: Vec::new(),
            cur_func: 0,
            cur_pc: 0,
            cur_regs: Vec::new(),
            cur_ret_dst: None,
            running: false,
            root_ret_raw: false,
            root_ret_slot: None,
            fuel: limits.fuel,
            fuel_used: 0,
            interrupt_every: limits.interrupt_every.max(1),
            since_check: 0,
            host_slots,
            host_keep,
            host_trap: None,
            slot_scratch: Vec::new(),
            const_slots,
            reg_pool: Vec::new(),
            ref_regs,
            data_ref_fields,
            type_repr,
            op_tags,
            thread_table,
            ready: std::collections::VecDeque::new(),
            timers: std::collections::BTreeMap::new(),
            now_ms: 0,
            future_yield_slots,
            host_frames,
            host_pending: Vec::new(),
            host_wakes,
            host_seen: std::cell::Cell::new(0),
            cx_ty,
        })
    }

    /// The machine's ONE wake cell (a clone of the Arc the boot join
    /// carried over from the registry) — the sugars mint every host
    /// future's [`Completer`] against it, and the
    /// driving loop's park lane (`wait_hosts`, ridden by
    /// `run_until_idle`) waits on it. Every settle bumps the
    /// generation; a waiter that parked before it wakes.
    pub fn host_wakes(&self) -> HostWakesHandle {
        self.host_wakes.clone()
    }

    pub fn heap_usage(&self) -> u64 {
        self.heap.used_bytes()
    }

    /// The host's mint of a RUT seal box over a payload slot —
    /// [`Heap::alloc_opaque`] through the crate wall (the `heap` field is
    /// crate-private): a host lane mints one fresh box per yield. `ty`
    /// is the payload's OWN type id — the box's `val_ty`, the
    /// exact check `opaque::downcast<T>` runs — and the payload slot's
    /// ownership moves into the box (the entry's release walks it).
    pub fn alloc_opaque_box(&mut self, payload: Slot, ty: TypeId) -> Result<Slot, Trap> {
        self.heap.alloc_opaque(payload, ty)
    }

    /// The in-crossing rc: a host body storing a rut
    /// value takes its own reference (`retain` — the "retain on store"
    /// law) and releases it when the value leaves the store (`release`
    /// — "release on replace/remove"; §0.8 i's release-context
    /// law: rc work happens with the `Vm` at hand, inside the crossing).
    pub fn retain(&self, s: Slot) {
        self.heap.retain(s);
    }
    /// The in-crossing release — see [`Vm::retain`].
    pub fn release(&self, s: Slot) {
        self.heap.release(s);
    }

    /// VM-heap high-water mark — the peak live
    /// heap over the run, for embedding/benching hosts.
    pub fn heap_peak(&self) -> u64 {
        self.heap.peak_bytes()
    }

    /// The rut-visible runtime type of a value slot (a Rut box answers
    /// its payload type, a host box `TY_OPAQUE`, a cell its own type).
    pub fn value_ty(&self, s: Slot) -> TypeId {
        self.effective_ty(s)
    }

    /// A sequence cell's elements, copied. `None` on a non-sequence or
    /// a store/nil slot.
    pub fn seq_items_copy(&self, s: Slot) -> Option<Vec<Slot>> {
        if unsafe { s.r.is_null() } || crate::heap::store::store_entry(s).is_some() {
            return None;
        }
        cell_of(s).seq_items_copy()
    }

    pub fn add_fuel(&mut self, n: u64) {
        self.fuel = self.fuel.map(|f| f.saturating_add(n));
    }
    pub fn is_running(&self) -> bool {
        self.running
    }

    /// Take a zeroed register file from the pool (or allocate one).
    fn take_regs(&mut self, n: usize) -> Vec<Slot> {
        match self.reg_pool.pop() {
            Some(mut v) => {
                v.resize(n, Slot::int(0));
                v
            }
            None => vec![Slot::int(0); n],
        }
    }

    /// Return a frame's register file to the pool (values are released by
    /// the caller first; slots are plain 8-byte words, so clearing is safe).
    fn put_regs(&mut self, mut v: Vec<Slot>) {
        const REG_POOL_MAX: usize = 64;
        if self.reg_pool.len() < REG_POOL_MAX {
            v.clear();
            self.reg_pool.push(v);
        }
    }

    fn enter(&mut self, func: u32, regs: Vec<Slot>, ret_dst: Option<Reg>) {
        // save current frame if there is one
        if self.running {
            self.frames.push(SavedFrame {
                func: self.cur_func,
                pc: self.cur_pc,
                regs: std::mem::take(&mut self.cur_regs),
                ret_dst: self.cur_ret_dst,
            });
        }
        self.cur_func = func;
        self.cur_pc = 0;
        self.cur_regs = regs;
        self.cur_ret_dst = ret_dst;
        self.running = true;
    }

    /// Call an exported function with prepared argument slots — the raw
    /// host lane ([`Vm::call`] is the typed twin; the caller owns the
    /// argument refs). The answer is the root slot plus its declared
    /// type; the pending reference (when the type is ref-repr) transfers
    /// to the caller.
    ///
    /// Traps unwind here. Re-entrant: a host fn holding `&mut Vm` may
    /// call back into rut — the nested call runs on a fresh frame stack
    /// under the same budget, and the outer cursor is restored whether
    /// the callee returns or traps (a propagated nested trap keeps the
    /// outer frame resumable; resuming re-runs the host fn from its op,
    /// the standing host-fn-trap rule).
    pub(crate) fn call_slot(&mut self, export: &str, args: &[Slot]) -> Result<RootRet, Trap> {
        let Some(func) = self.prog.export(export) else {
            return Err(Trap::new(
                TrapKind::Invalid,
                format!("no export `{export}`"),
            ));
        };
        let nparams = self.prog.funcs[func as usize].params.len();
        if args.len() != nparams {
            return Err(Trap::new(
                TrapKind::Invalid,
                format!("`{export}` takes {nparams} params, {} given", args.len()),
            ));
        }
        let nregs = self.prog.funcs[func as usize].regs.len();
        let mut regs = self.take_regs(nregs);
        for (i, a) in args.iter().enumerate() {
            regs[i] = *a;
        }
        if self.running {
            // nested entry: stash the outer cursor, run the callee to its
            // root ret on a clean frame stack, restore either way
            let outer = InterpCursor {
                frames: std::mem::take(&mut self.frames),
                func: self.cur_func,
                pc: self.cur_pc,
                regs: std::mem::take(&mut self.cur_regs),
                ret_dst: self.cur_ret_dst,
            };
            self.running = false; // enter() must not push a phantom frame
            self.enter(func, regs, None);
            let r = self.run_loop();
            // queued `dispose` calls run before the cursor restore —
            // the machine is idle here
            let r = self.drain_disposal(r);
            self.frames = outer.frames;
            self.cur_func = outer.func;
            self.cur_pc = outer.pc;
            self.cur_regs = outer.regs;
            self.cur_ret_dst = outer.ret_dst;
            self.running = true;
            r
        } else {
            self.enter(func, regs, None);
            let r = self.run_loop();
            self.drain_disposal(r)
        }
    }

    /// Run queued `dispose` calls after a successful root call: each
    /// call receives the pinned cell as `self` and a freshly minted
    /// `DisposalContext`; the pin's release afterwards is what finally
    /// frees the cell. A dispose body may itself drop pointers — the
    /// loop drains until the queue stays empty. A trap from the main
    /// call skips the drain (unwinding semantics are OQ).
    fn drain_disposal(&mut self, r: Result<RootRet, Trap>) -> Result<RootRet, Trap> {
        let v = r?;
        while let Some((obj, fid)) = self.heap.take_pending_dispose() {
            let done = match self.mint_disposal_context() {
                Ok(cx) => {
                    let d = self.run_dispose(fid, obj, cx);
                    self.heap.release(cx);
                    d
                }
                Err(e) => Err(e),
            };
            self.heap.release(obj);
            done?;
        }
        Ok(v)
    }

    /// The disposal drain's `DisposalContext`: the intrinsic struct,
    /// minted with its hidden slot 0 holding a fresh [`DisposeBox`] token
    /// (the `builtin::disposal_context()` payload).
    fn mint_disposal_context(&self) -> Result<Slot, Trap> {
        let ty = self.find_class(DISPOSAL_CONTEXT_TYPE)?;
        let token = self
            .heap
            .alloc_host_box(native::builtin::DisposeBox, None)?;
        let n = match self.prog.types.kind(ty) {
            TyKind::Data { fields } if !fields.is_empty() => fields.len(),
            _ => 1,
        };
        let mut fields = vec![Slot::null(); n];
        fields[0] = token;
        match self.heap.alloc_record(ty, fields) {
            Ok(c) => Ok(c),
            Err(e) => {
                self.heap.release(token);
                Err(e)
            }
        }
    }

    /// Find a compiled core struct by its surface name (`RunContext`,
    /// `DisposalContext`) — the name may carry its module path.
    fn find_class(&self, name: &str) -> Result<TypeId, Trap> {
        self.prog
            .types
            .types
            .iter()
            .enumerate()
            .find(|(_, t)| {
                matches!(t.kind, TyKind::Data { .. }) && {
                    let n = self.prog.interner.name(t.name);
                    n == name || n.rsplit("::").next() == Some(name)
                }
            })
            .map(|(i, _)| i as TypeId)
            .ok_or_else(|| {
                Trap::new(
                    TrapKind::Invalid,
                    format!("the program has no `{name}` struct — core must be mounted"),
                )
            })
    }

    /// Call one `dispose` with the dying cell as `self` and the minted
    /// cx as its second argument — the same frame machine, run to
    /// completion. The call ABI's rc law: each argument the signature
    /// takes by reference is retained here and released by the callee's
    /// root ret (a trap parks the frame holding its own refs).
    fn run_dispose(&mut self, fid: u32, obj: Slot, cx: Slot) -> Result<(), Trap> {
        let nregs = self.prog.funcs[fid as usize].regs.len();
        let mut regs = self.take_regs(nregs);
        regs[0] = obj;
        regs[1] = cx;
        for (i, &s) in [obj, cx].iter().enumerate() {
            if self.is_ref(self.param_ty(fid, i)) {
                self.heap.retain(s);
            }
        }
        let was_running = self.running;
        self.running = false;
        self.enter(fid, regs, None);
        let r = self.run_loop();
        self.running = was_running;
        // the dispose body's root answer is discarded; a ref answer's
        // pending reference is the caller's to release
        r.map(|answer| self.discard_root_ret(answer))
    }

    /// Call a compiled function id with prepared argument slots — the
    /// nested-run door the reflect dispatch row rides ([`Vm::call_slot`]
    /// minus the export lookup; the caller owns the arg refs, the
    /// callee's root ret slot transfers to the caller with its pending
    /// reference — the RAW slot, never decoded through the host
    /// `Value` row: an honestly sealed composite would not survive the
    /// lossy round-trip). The same cursor stash: the outer frame stays
    /// resumable whether the callee returns or traps.
    pub(crate) fn call_fid_ret_slot(&mut self, func: u32, args: Vec<Slot>) -> Result<Slot, Trap> {
        let nparams = self.prog.funcs[func as usize].params.len();
        if args.len() != nparams {
            return Err(Trap::new(
                TrapKind::Invalid,
                format!("call takes {nparams} params, {} given", args.len()),
            ));
        }
        let nregs = self.prog.funcs[func as usize].regs.len();
        let mut regs = self.take_regs(nregs);
        for (i, s) in args.into_iter().enumerate() {
            regs[i] = s;
        }
        self.root_ret_raw = true;
        if self.running {
            // nested entry: stash the outer cursor, run the callee to its
            // root ret on a clean frame stack, restore either way
            let outer = InterpCursor {
                frames: std::mem::take(&mut self.frames),
                func: self.cur_func,
                pc: self.cur_pc,
                regs: std::mem::take(&mut self.cur_regs),
                ret_dst: self.cur_ret_dst,
            };
            self.running = false; // enter() must not push a phantom frame
            self.enter(func, regs, None);
            let r = self.run_loop();
            self.root_ret_raw = false;
            // queued `dispose` calls run before the cursor restore —
            // the machine is idle here
            let r = self.drain_disposal(r);
            self.frames = outer.frames;
            self.cur_func = outer.func;
            self.cur_pc = outer.pc;
            self.cur_regs = outer.regs;
            self.cur_ret_dst = outer.ret_dst;
            self.running = true;
            // the raw lane's answer is the captured slot; a `Value`
            // here would own a reference the capture never took
            self.discard_root_ret(r?);
        } else {
            self.enter(func, regs, None);
            let r = self.run_loop();
            self.root_ret_raw = false;
            let r = self.drain_disposal(r);
            self.discard_root_ret(r?);
        }
        self.root_ret_slot
            .take()
            .ok_or_else(|| Trap::new(TrapKind::Invalid, "call: the raw ret slot never landed"))
    }

    /// Drop a root answer the caller does not want. A `Value`'s pending
    /// reference is released (the caller owns it — the retain-once law);
    /// `Captured` holds nothing.
    fn discard_root_ret(&mut self, r: RootRet) {
        if let RootRet::Value { slot, ty } = r {
            if self.is_ref(ty) {
                self.heap.release(slot);
            }
        }
    }

    /// Dispatch `Op::Call` to a host function. The binding was resolved
    /// at the `Vm::new` join: one `HostSlot` copy, one arg snapshot, one
    /// indirect call — no Rc, no name work, no `Value` enum, no envelope.
    /// The adapter (`HostHandler::entry`) reads the typed args itself and
    /// reports traps through the channel (§3.7 of the boundary plan).
    pub(super) fn call_host(
        &mut self,
        func: u32,
        argv_off: u32,
        argc: u16,
        dst: Reg,
    ) -> Result<(), Trap> {
        // the join resolved the binding; the entry is a code pointer, a
        // word, a TypeId, and the ret-is-ref bit — copied out in one
        // move, no Rc traffic
        let slot = self.host_slots[func as usize];
        // the operand span, sliced from the program's argv table. The
        // old shape paid an `Rc::clone` (+ drop) per call purely to
        // split borrows: the slice had to outlive the `&mut self` the
        // snapshot below takes. The raw pointer carries it instead.
        // SAFETY: `self.prog` is assigned once, in `Vm::new`, and never
        // reassigned — the `Rc` holds its pointee for the Vm's whole
        // life, so the slice stays valid through the end of this call;
        // only immutable argv-table words are read through it (the
        // program is frozen after construction — the same trust the
        // threaded loop's raw pointers run on).
        let args: &[Reg] = unsafe {
            let prog = &*Rc::as_ptr(&self.prog);
            let f = self.cur_func as usize;
            &prog.funcs[f].argv[argv_off as usize..argv_off as usize + argc as usize]
        };
        // snapshot the args: the register file may swap inside the body
        // (nested calls). `Slot` is Copy (one machine word).
        const INLINE_ARITY: usize = 8;
        let mut inline = [Slot::null(); INLINE_ARITY];
        let mut spill: Vec<Slot> = Vec::new();
        let snapshot: &[Slot] = if args.len() <= INLINE_ARITY {
            for (i, a) in args.iter().enumerate() {
                inline[i] = self.cur_regs[*a as usize];
            }
            &inline[..args.len()]
        } else {
            spill = std::mem::take(&mut self.slot_scratch); // reused, never in practice
            spill.extend(args.iter().map(|a| self.cur_regs[*a as usize]));
            &spill
        };
        // ONE indirect call — the same unit an op dispatch pays. The
        // adapter converts, invokes the body, and reports traps through
        // the channel.
        let out = (slot.code)(self, snapshot, slot.ctx);
        if args.len() > INLINE_ARITY {
            self.slot_scratch = spill;
        }
        if let Some(t) = self.host_trap.take() {
            return Err(t);
        }
        // the returned slot's reference count IS the register's —
        // transfer, not borrow (crossing-ownership law).
        // The is-ref verdict is the join's bit (phase 2) — no
        // `type_repr` lookup on the hot path.
        if let Some(d) = reg_opt(dst) {
            if slot.ret_is_ref {
                let old = std::mem::replace(&mut self.cur_regs[d as usize], out);
                self.heap.release(old);
            } else {
                self.cur_regs[d as usize] = out;
            }
        }
        Ok(())
    }

    /// Invoke a host slot's body directly on prepared argument slots — the
    /// engine's one host-call unit for the row/tooling lane (the hot op
    /// path is [`Vm::call_host`], which owns the register write-back). The
    /// binding was resolved at boot; a body reports its trap through the
    /// channel. The answer is the raw out slot plus the join's frozen
    /// ret-is-ref bit — the caller owns the reference.
    pub(crate) fn call_host_entry(
        &mut self,
        func: u32,
        args: &[Slot],
    ) -> Result<(Slot, bool), Trap> {
        let slot = self.host_slots[func as usize];
        let out = (slot.code)(self, args, slot.ctx);
        if let Some(t) = self.host_trap.take() {
            return Err(t);
        }
        Ok((out, slot.ret_is_ref))
    }

    /// The trap channel (host-fn ABI): record the trap and return a
    /// placeholder slot. `call_host` checks the flag the moment the body
    /// returns — the trap fires before the dst write. Return the
    /// placeholder (or anything); the pending flag wins.
    pub fn trap(&mut self, kind: TrapKind, msg: impl Into<String>) -> Slot {
        self.host_trap = Some(Trap::new(kind, msg.into()));
        Slot::int(0)
    }

    pub(crate) fn trap_taken(&mut self, t: Trap) -> Slot {
        self.host_trap = Some(t);
        Slot::int(0)
    }

    /// Resume after a budget trap (the frame IS the loop state). The
    /// answer is the root slot plus its declared type; the pending
    /// reference transfers to the caller (see [`RootRet`]).
    pub(crate) fn resume_slot(&mut self) -> Result<RootRet, Trap> {
        if !self.running {
            return Err(Trap::new(TrapKind::Invalid, "nothing to resume"));
        }
        self.run_loop()
    }

    /// Mint an `opaque` box owning a rut `str` — `opaque(str)` for
    /// hosts that hand rut a handle over host-built text (the logger's
    /// named logger). The handle owns one reference.
    pub fn alloc_opaque_str(&mut self, s: String) -> Result<OpaqueRef, Trap> {
        let slot = self.heap.alloc_str(s)?;
        let p = self.heap.alloc_opaque(slot, rut_core::types::TY_STR)?;
        Ok(self.heap.opaque_handle_take(unsafe { p.r }))
    }

    /// The growth-charge hook for host-owned state: [`Heap::charge_public`]
    /// flowed through the VM because the heap is crate-private. A host
    /// package that grows its own buffer (the strbuild builder) consults
    /// this BEFORE growing, so the wasm heap budget governs host growth
    /// exactly as it governs engine cells.
    pub fn charge_public(&mut self, bytes: u64) -> Result<(), Trap> {
        self.heap.charge_public(bytes)
    }

    pub(crate) fn export_ret_ty(&self, export: &str) -> Result<TypeId, Trap> {
        let f = self
            .prog
            .export(export)
            .ok_or_else(|| Trap::new(TrapKind::Invalid, format!("no export `{export}`")))?;
        Ok(self.prog.funcs[f as usize].ret)
    }

    fn regs_ty(&self, r: Reg) -> TypeId {
        self.prog.funcs[self.cur_func as usize]
            .regs
            .get(r as usize)
            .copied()
            .unwrap_or(TY_ANY)
    }

    /// A scalar-repr vtable receiver's static type, if it is one
    ///. A primitive trait-impl target widens as a raw
    /// word — the slot names no cell, so the static register type (the
    /// verifier enforces registers hold their declared types) is the dispatch key. `None` = a ref-repr register: the cell
    /// handle's own type reaches the vtable.
    pub(crate) fn scalar_recv_ty(&self, recv: Reg) -> Option<TypeId> {
        let rty = self.regs_ty(recv);
        (rty != TY_ANY && !self.is_ref(rty)).then_some(rty)
    }

    pub(crate) fn param_ty(&self, func: u32, i: usize) -> TypeId {
        self.prog.funcs[func as usize]
            .params
            .get(i)
            .copied()
            .unwrap_or(TY_ANY)
    }

    pub(crate) fn is_ref(&self, ty: TypeId) -> bool {
        ty != TY_ANY && self.type_repr[ty as usize].is_ref()
    }
}

/// The outcome of one drive step: the driven frame either
/// ran to completion (its state field retired to null) or suspended at
/// a checkpoint (a non-null checkpoint singleton).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Drive {
    Done,
    Parked,
}

/// The driving protocol's parking policy ([`Vm::run_until_idle`]):
/// whether the driving thread may park on the machine's wake cell
/// while it waits for host work.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Wait {
    /// Park on [`HostWakes`] whenever nothing but
    /// settling host futures remains — the native embedder's policy
    /// (the workers settle on other threads; the parked wake is the
    /// protocol's whole point). A host that never settles hangs the
    /// run by law — no wall-clock budget, no hang guard; best-effort
    /// cancellation is the disclosed contract.
    Block,
    /// Never park: answer [`Idle::WouldBlock`] as soon as nothing but
    /// host-parked work remains — the wasm lane's policy (one thread;
    /// a JS host settles inside its own call, so a parked thread could
    /// never wake).
    NonBlock,
}

/// [`Vm::run_until_idle`]'s answer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Idle {
    /// Every frame retired — the ready queue, the timers, and the
    /// host poll set are all empty.
    Drained,
    /// Host-parked work remains and the [`Wait::NonBlock`] policy
    /// forbids parking — the embedder yields and re-enters.
    WouldBlock,
}

impl Vm {
    // ---- the engine-half record API ----
    // The host set's bodies receive `&mut Vm` — launch,
    // abort, and sleep live behind that crossing, so the frame-cell
    // surgery they perform goes through these focused helpers.

    /// Allocate a zeroed record of an in-table type; the slot owns one
    /// reference. The sleep future's mint is the intended caller.
    pub fn alloc_zeroed_record(&self, ty: TypeId, n: usize) -> Result<Slot, Trap> {
        self.heap.alloc_record_zeroed(ty, n)
    }

    /// Box `raw` as the `?opt_ty` one-slot cell; the slot owns one
    /// reference (the payload's own is the caller's to mind — the
    /// select composite's `?T` answer fields are the intended caller,
    /// and they retain through `set_record_field`).
    pub fn alloc_opt_value(&self, opt_ty: TypeId, raw: Slot) -> Result<Slot, Trap> {
        self.heap.alloc_opt_value(opt_ty, raw)
    }

    /// The checkpoint enum's immortal member singleton (the engine
    /// half's state writes answer with the minted cell, per the survey).
    pub fn enum_member_slot(&self, ty: TypeId, member: u32) -> Result<Slot, Trap> {
        self.heap.enum_member(ty, member)
    }

    /// Read a record field; `None` on a non-record or out of range.
    pub fn record_field(&self, cell: Slot, i: usize) -> Option<Slot> {
        if unsafe { cell.r.is_null() } {
            return None;
        }
        match &cell_of(cell).data {
            CellData::Record { fields } => fields.borrow().get(i),
            _ => None,
        }
    }

    /// Write a record field with the full rc law (retain the new value,
    /// release the old when the field is ref-repr). No-op on a
    /// non-record or out of range.
    pub fn set_record_field(&self, cell: Slot, i: usize, v: Slot) {
        if unsafe { cell.r.is_null() } {
            return;
        }
        let cell = cell_of(cell);
        let CellData::Record { fields } = &cell.data else {
            return;
        };
        let old = match fields.borrow_mut().set(i, v) {
            Some(o) => o,
            None => return,
        };
        let is_ref = match self.prog.types.kind(cell.ty) {
            TyKind::Data { fields } => fields
                .get(i)
                .map(|f| self.prog.types.repr_of(f.ty).is_ref())
                .unwrap_or(false),
            _ => false,
        };
        if is_ref {
            self.heap.retain(v);
            self.heap.release(old);
        }
    }

    /// The rut-value box's payload — the erasure box's
    /// engine-half recovery for host bodies (the async lane's `opaque`
    /// crossings): the held slot and its runtime type. `None` when the
    /// slot is not a box holding a rut value — a host-payload box
    /// recovers through `Opaque<T>`, a plain cell is not a box. The
    /// slot is a BORROW of the entry's held value (the entry owns its
    /// reference; a body that keeps it takes its own retain — the
    /// store's law).
    pub fn opaque_rut_value(&self, box_slot: Slot) -> Option<(Slot, TypeId)> {
        let e = crate::heap::store::store_entry(box_slot)?;
        match &e.e {
            crate::heap::store::OpaqueEntry::Rut(r) => Some((r.slot, r.val_ty)),
            crate::heap::store::OpaqueEntry::Host(_) => None,
        }
    }

    /// Seal a freshly minted rut value into the erasure box
    /// (the async lane's `__sleep` mint): the entry OWNS `val`'s
    /// reference, and the returned owning handle carries the box's own
    /// reference straight to the host-fn return path
    /// (`Ret::into_slot` transfers it — the mint→crossing ownership
    /// law, `opaque_handle_take`). `val_ty` is what `downcast<T>`
    /// compares against on the rut side.
    pub fn seal_opaque(&self, val: Slot, val_ty: TypeId) -> Result<crate::heap::OpaqueRef, Trap> {
        let boxed = self.heap.alloc_opaque(val, val_ty)?;
        Ok(self.heap.opaque_handle_take(unsafe { boxed.r }))
    }

    /// The raw engine frame behind a core `Future<T>` struct cell: field 0
    /// (`h`) is the erasure box the engine minted over the frame. The
    /// struct's private layout is the engine's to read; users cannot.
    pub fn future_frame(&self, fut: Slot) -> Result<Slot, Trap> {
        if unsafe { fut.r.is_null() } {
            return Err(Trap::new(TrapKind::NilDeref, "a nil `Future` has no frame"));
        }
        let h = self.record_field(fut, 0).ok_or_else(|| {
            Trap::new(
                TrapKind::Invalid,
                "the `Future` struct has no `h` frame field",
            )
        })?;
        if unsafe { h.r.is_null() } {
            return Err(Trap::new(
                TrapKind::Invalid,
                "the `Future` struct's hidden slot is nil — no frame was sealed",
            ));
        }
        self.opaque_rut_value(h)
            .map(|(frame, _ty)| frame)
            .ok_or_else(|| {
                Trap::new(
                    TrapKind::Invalid,
                    "the `Future` struct's hidden slot holds no frame box",
                )
            })
    }

    /// Mint one core `Future<T>` struct cell over a freshly minted frame:
    /// the struct's hidden slot 0 takes the frame's erasure box, and the
    /// struct cell is sealed under `future_ty` for the rut-side
    /// `opaque(f)` crossing. The frame's mint reference moves into the
    /// box (the caller passes a fresh frame).
    pub fn mint_future(
        &self,
        frame: Slot,
        frame_ty: TypeId,
        future_ty: TypeId,
    ) -> Result<crate::heap::OpaqueRef, Trap> {
        let n = match self.prog.types.kind(future_ty) {
            TyKind::Data { fields } if !fields.is_empty() => fields.len(),
            _ => {
                return Err(Trap::new(
                    TrapKind::Invalid,
                    format!(
                        "`{}` is not the core `Future` struct",
                        self.prog.type_name(future_ty)
                    ),
                ))
            }
        };
        let h = self
            .heap
            .alloc_opaque(frame, frame_ty)
            // the frame's mint reference would otherwise leak
            .inspect_err(|_| self.heap.release(frame))?;
        let mut fields = vec![Slot::null(); n];
        fields[0] = h;
        let inst = match self.heap.alloc_record(future_ty, fields) {
            Ok(c) => c,
            Err(e) => {
                self.heap.release(h);
                return Err(e);
            }
        };
        self.seal_opaque(inst, future_ty)
    }

    /// The per-drive `RunContext`: the intrinsic struct, minted with its
    /// hidden slot 0 holding the erasure box over the frame edge.
    fn mint_run_context(&self, cx_ty: TypeId, frame: Slot, frame_ty: TypeId) -> Result<Slot, Trap> {
        self.heap.retain(frame);
        let h = match self.heap.alloc_opaque(frame, frame_ty) {
            Ok(h) => h,
            Err(e) => {
                self.heap.release(frame);
                return Err(e);
            }
        };
        let n = match self.prog.types.kind(cx_ty) {
            TyKind::Data { fields } if !fields.is_empty() => fields.len(),
            _ => 1,
        };
        let mut fields = vec![Slot::null(); n];
        fields[0] = h;
        match self.heap.alloc_record(cx_ty, fields) {
            Ok(c) => Ok(c),
            Err(e) => {
                self.heap.release(h);
                Err(e)
            }
        }
    }

    // ---- the async driving loop (the host loop's engine
    // half — the run_until_idle / next_deadline columns;
    // the model: `docs/src/reference/async.md`) ----

    /// The virtual clock (deterministic tests: hosts advance it; the
    /// sleep future's yield arms deadlines against it).
    pub fn now_ms(&self) -> u64 {
        self.now_ms
    }
    /// Advance/reset the virtual clock. `next_deadline` answers the
    /// earliest sleep deadline; the host sets the clock to it (or
    /// sleeps wall-time and sets the wall value).
    pub fn set_now(&mut self, t_ms: u64) {
        self.now_ms = t_ms;
    }

    /// `launch_future`'s engine half: the queue owns one reference from
    /// here on (retained; released when the entry is driven).
    pub fn launch(&mut self, fut: Slot) {
        self.heap.retain(fut);
        self.ready.push_back(fut);
    }

    /// `LaunchedFutureHandle::abort`'s engine half: flag the task's
    /// cancellation (the cx probe reads it), re-enqueue so the probe at
    /// its checkpoint fires the drop path. `false` when already retired
    /// (state null — completed or dropped).
    pub fn cancel(&mut self, task: Slot) -> bool {
        if unsafe { task.r.is_null() } {
            return false;
        }
        let cell = cell_of(task);
        let CellData::Record { fields } = &cell.data else {
            return false;
        };
        let finished = fields
            .borrow()
            .get(rut_core::async_frame::STATE_FIELD as usize)
            .map(|s| unsafe { s.r.is_null() })
            .unwrap_or(true);
        if finished {
            return false;
        }
        fields.borrow_mut().set(
            rut_core::async_frame::CANCELLED_FIELD as usize,
            Slot::bool(true),
        );
        self.launch(task);
        true
    }

    /// The sleep future's yield arms its deadline here (engine-assisted
    /// mint; the timer map holds the reference until it fires).
    pub fn arm_timer(&mut self, deadline_ms: u64, fut: Slot) {
        self.heap.retain(fut);
        self.timers.entry(deadline_ms).or_default().push(fut);
    }

    /// Expire due timers into the ready queue; answer the earliest
    /// remaining deadline (the host loop's next wake). `None` when no
    /// timer is armed.
    pub fn next_deadline(&mut self) -> Option<u64> {
        loop {
            let (&d, _) = self.timers.iter().next()?;
            if d <= self.now_ms {
                if let Some(waiting) = self.timers.remove(&d) {
                    // the timer entry's references transfer to the queue
                    for s in waiting {
                        self.ready.push_back(s);
                    }
                }
            } else {
                return Some(d);
            }
        }
    }

    /// Frames not yet retired: the ready queue, the armed timers, and
    /// the host futures parked on their Completers — the host loop's
    /// idle test. A worker that never completes keeps this above zero
    /// (the disclosed best-effort cancellation law: the thread runs to
    /// its blocking completion).
    pub fn pending_tasks(&self) -> usize {
        self.ready.len()
            + self.timers.values().map(|v| v.len()).sum::<usize>()
            + self.host_pending.len()
    }

    /// The ready queue's front slot, without driving it — a test/
    /// tooling read for receipts held engine-side.
    pub fn first_ready(&self) -> Slot {
        *self.ready.front().unwrap()
    }

    /// Drain the ready queue, then poll the host futures, then drain
    /// again — until a spin produces no completion (the poll wakes
    /// awaiters into the ready queue; one pass settles a completed
    /// host future end to end). Every entry's reference is released
    /// exactly once, here or in the poll set's own walk.
    pub fn run_ready(&mut self) -> Result<usize, Trap> {
        let mut n = self.drain_ready()?;
        while self.poll_hosts()? {
            n += self.drain_ready()?;
        }
        Ok(n)
    }

    /// Park until a host future settles (or `timeout` fires) — answers
    /// whether the wake fired. Only from the driving thread, and only
    /// while the machine is quiescent (between polls — `run_until_idle`
    /// is the only caller): the workers touch only the Completers'
    /// atomics and this cell, so a parked driver cannot race the heap.
    ///
    /// The park's epoch is the snapshot the driving turn took BEFORE
    /// its poll (`host_seen`), never the generation at park time: a
    /// settle that landed between the poll and this park already moved
    /// the cell past it, so the door answers `true` at once and the
    /// caller re-polls — the immediate-return shape (parking on the
    /// post-poll epoch could hang on work that already landed).
    /// Spurious wakeups are fine — the caller re-polls regardless.
    pub fn wait_hosts(&self, timeout: Option<Duration>) -> bool {
        self.host_wakes
            .wait_since_for(self.host_seen.get(), timeout)
    }

    /// The driving protocol, engine-owned — the one loop a host loop
    /// needs (`docs/src/reference/async.md`'s model): drain the ready
    /// queue and poll the host futures to quiescence
    /// ([`Vm::run_ready`]), then, per turn —
    ///
    /// - a pending deadline: under [`Wait::Block`], park on the wake
    ///   cell bounded by it when host work shares the wait
    ///   (`wait_hosts(Some(d - now))` — the settle or the deadline,
    ///   whichever fires first); either way, jump the virtual clock to
    ///   the deadline (`set_now` — the deterministic fast-forward;
    ///   `next_deadline` expires the due timers as a side effect).
    ///   `Wait::NonBlock` skips the park (it never parks — the wasm
    ///   lane: a JS host can only settle OUTSIDE this call, so a park
    ///   there is a pure stall) and lets the clock lane run;
    /// - no deadline: one probe drain ([`Vm::run_ready`]) first — the
    ///   expiry above may have JUST moved fired timers into the ready
    ///   queue, and a forever park there would hang them (the wake
    ///   cell moves on host settles only). A driven round loops (the
    ///   clock lane continues — the expired frames get their drain); a
    ///   quiet round means only host-parked work remains — under
    ///   [`Wait::Block`], park until a host future settles — forever,
    ///   by law (no wall-clock budget, no hang guard; a worker that
    ///   never completes hangs the run, the disclosed
    ///   best-effort-cancellation contract) — under
    ///   [`Wait::NonBlock`], answer [`Idle::WouldBlock`] (host-parked
    ///   work remains and the policy forbids parking — the verdict's
    ///   honest shape; the embedder yields and re-enters).
    ///
    /// until nothing is pending ([`Idle::Drained`]). The first trap
    /// propagates (`Err`) — other frames may stay pending; the
    /// embedder exits.
    pub fn run_until_idle(&mut self, wait: Wait) -> Result<Idle, Trap> {
        loop {
            // the turn's epoch: every settle from here on — during the
            // poll or in the park lane — moves the cell past it, so
            // the park below can never miss one (the pre-poll
            // snapshot is the race-free re-check's whole trick)
            self.host_seen.set(self.host_wakes.generation());
            self.run_ready()?;
            if self.pending_tasks() == 0 {
                return Ok(Idle::Drained);
            }
            match self.next_deadline() {
                Some(d) => {
                    // either-first, Block only: the park is bounded by
                    // the deadline (the condvar wakes on a settle; the
                    // timeout path just runs the clock out). The
                    // host-parked read is internal — the poll set's
                    // size is the loop's business, not a public door.
                    if wait == Wait::Block && !self.host_pending.is_empty() {
                        self.wait_hosts(Some(Duration::from_millis(d.saturating_sub(self.now_ms))));
                    }
                    self.set_now(d);
                }
                None => {
                    // the expiry may have JUST moved fired timers into
                    // the ready queue (next_deadline's side effect) —
                    // one probe round answers which, BOTH policies: a
                    // driven round loops (the clock lane continues —
                    // the expired frames get their drain; a forever
                    // park here would hang them, the wake cell moves
                    // on host settles only), a quiet round means only
                    // host parks remain — Block parks until a settle
                    // (the wait-forever law), NonBlock answers
                    // WouldBlock (the verdict's honest shape — the
                    // consumer's "one probe round", folded into the
                    // door)
                    if self.run_ready()? == 0 {
                        match wait {
                            Wait::Block => {
                                self.wait_hosts(None);
                            }
                            Wait::NonBlock => return Ok(Idle::WouldBlock),
                        }
                    }
                }
            }
        }
    }

    /// One drive step of a future: a re-entrant call of its `yield`
    /// (the InterpCursor stash/restore — the nested-entry
    /// machinery), with a freshly minted cx over the frame edge. The
    /// answer reads off the state field: null → [`Drive::Done`] (and a
    /// registered awaiter, if any, re-enqueues), else [`Drive::Parked`].
    pub fn drive(&mut self, fut: Slot) -> Result<Drive, Trap> {
        if unsafe { fut.r.is_null() } {
            return Err(Trap::new(TrapKind::NilDeref, "drive on nil"));
        }
        let ty = cell_of(fut).ty;
        let fid = self
            .future_yield_slots
            .iter()
            .find_map(|&slot| {
                self.prog
                    .vtables
                    .get(ty as usize)
                    .and_then(|v| v.get(slot as usize))
                    .copied()
                    .flatten()
            })
            .ok_or_else(|| {
                Trap::new(
                    TrapKind::Invalid,
                    format!(
                        "drive: {} is not a future — no `Future::yield` row in its vtable",
                        self.prog.type_name(ty)
                    ),
                )
            })?;
        let cx_ty = self.cx_ty.ok_or_else(|| {
            Trap::new(
                TrapKind::Invalid,
                "drive: the program has no `RunContext` cx record",
            )
        })?;
        // the per-drive cx: core's `RunContext` struct, minted with its
        // hidden slot 0 holding the erasure box over the frame edge
        let cx = self.mint_run_context(cx_ty, fut, ty)?;
        let r = if self.prog.funcs[fid as usize].host_id.is_some() {
            // the engine-backed thunk: a bodyless FuncCode
            // whose host body implements `Future::yield` — the sleep
            // future's timer dance. Run the crossing directly on the
            // (frame, cx) pair: the crossing borrows both (the
            // op_call rc law — retain per ref param, release after).
            let host = self.host_slots[fid as usize];
            let params = self.prog.funcs[fid as usize].params.clone();
            const INLINE_ARITY: usize = 8;
            let mut snapshot = [Slot::null(); INLINE_ARITY];
            for (i, &s) in [fut, cx].iter().enumerate() {
                let ty = params.get(i).copied().unwrap_or(0);
                snapshot[i] = s;
                if self.is_ref(ty) {
                    self.heap.retain(s);
                }
            }
            let _ = (host.code)(self, &snapshot[..2], host.ctx);
            for (i, &s) in [fut, cx].iter().enumerate() {
                if self.is_ref(params.get(i).copied().unwrap_or(0)) {
                    self.heap.release(s);
                }
            }
            if let Some(t) = self.host_trap.take() {
                // the cx mint reference still belongs to this frame
                self.heap.release(cx);
                return Err(t);
            }
            Ok(RootRet::Captured)
        } else {
            // the call ABI (op_call_i's law): retain each argument the
            // callee's signature takes by reference; the callee's root
            // ret releases them — drive adds no references of its own
            let mut regs: Vec<Slot> = vec![fut, cx];
            for (i, &s) in regs.clone().iter().enumerate() {
                if self.is_ref(self.param_ty(fid, i)) {
                    self.heap.retain(s);
                }
            }
            let nregs = self.prog.funcs[fid as usize].regs.len();
            regs.resize(nregs, Slot::int(0));
            if self.running {
                // nested entry (a drive inside a drive — the host-fn
                // lane): stash the outer cursor, run the callee to its
                // root ret on a clean frame stack, restore either way
                let outer = InterpCursor {
                    frames: std::mem::take(&mut self.frames),
                    func: self.cur_func,
                    pc: self.cur_pc,
                    regs: std::mem::take(&mut self.cur_regs),
                    ret_dst: self.cur_ret_dst,
                };
                self.running = false;
                self.enter(fid, regs, None);
                let r = self.run_loop();
                // queued `dispose` calls run before the cursor restore —
                // a cancellation checkpoint's released locals dispose here
                let r = self.drain_disposal(r);
                self.frames = outer.frames;
                self.cur_func = outer.func;
                self.cur_pc = outer.pc;
                self.cur_regs = outer.regs;
                self.cur_ret_dst = outer.ret_dst;
                self.running = true;
                r
            } else {
                self.enter(fid, regs, None);
                let r = self.run_loop();
                self.drain_disposal(r)
            }
        };
        // the per-drive cx's mint reference is this frame's: the callee's
        // root ret releases its own param retain, not this one — release
        // it here so the cx (and the frame box it carries) dies with the
        // drive, never pinning the frame past the struct cell
        self.heap.release(cx);
        // a trap (including OutOfFuel) parks the frame at pc; a root
        // answer is discarded (a ref value's pending reference is ours)
        self.discard_root_ret(r?);
        let st = cell_of(fut);
        let _ = st;
        // the outcome is the state field
        let cell = cell_of(fut);
        let CellData::Record { fields } = &cell.data else {
            return Err(Trap::new(
                TrapKind::Invalid,
                "drive: future is not a record",
            ));
        };
        let state = fields
            .borrow()
            .get(rut_core::async_frame::STATE_FIELD as usize)
            .unwrap_or(Slot::null());
        if unsafe { state.r.is_null() } {
            // completion wakes the awaiter: re-enqueue (the queue takes
            // its own reference) and clear the edge — one future, one
            // awaiter, set only on the park path
            let awaiter = fields
                .borrow()
                .get(rut_core::async_frame::AWAITER_FIELD as usize)
                .unwrap_or(Slot::null());
            if unsafe { !awaiter.r.is_null() } {
                // the launch owns its reference BEFORE the edge is
                // cleared: the edge can be the awaiter's last owner, so
                // clearing first would free it mid-wake
                self.launch(awaiter);
                self.set_record_field(
                    fut,
                    rut_core::async_frame::AWAITER_FIELD as usize,
                    Slot::null(),
                );
            }
            Ok(Drive::Done)
        } else {
            // the park: host-future bookkeeping. A parked HOST future
            // joins the poll set itself (a launch-driven host future is
            // only ever seen here); a woven frame parked on one joins
            // ITS pending edge (the await site parks in compiled code,
            // so the poll set would otherwise never learn of it). The
            // disclosed double-await misuse is absorbed by the dedup.
            self.note_host_park(ty, fut);
            if !self.host_frames.contains(&ty) {
                // the pending CHAIN walk: a woven awaiter's own park is
                // compiled ops (the VM only sees THIS frame's park), so
                // a chain of nested awaits hides the host future at its
                // bottom — job parks on outer, outer on inner, inner on
                // the host future. Each intermediate frame's pending
                // edge leads deeper; the walk follows them until it
                // finds the host frame to join (the poll set's whole
                // business). Bounded — a misuse cycle cannot spin it.
                let mut pend = fields
                    .borrow()
                    .get(rut_core::async_frame::PENDING_FIELD as usize)
                    .unwrap_or(Slot::null());
                let mut guard = 0u32;
                while !unsafe { pend.r.is_null() } && guard < 64 {
                    let pty = cell_of(pend).ty;
                    if self.host_frames.contains(&pty) {
                        self.note_host_park(pty, pend);
                        break;
                    }
                    pend = cell_of(pend)
                        .record_get(rut_core::async_frame::PENDING_FIELD)
                        .unwrap_or(Slot::null());
                    guard += 1;
                }
            }
            Ok(Drive::Parked)
        }
    }

    /// The poll-set insert: one reference, one entry (the dedup makes
    /// a double park on the same future a no-op — the disclosed v1
    /// misuse, not a leak — and keeps the poll spin's own re-walk from
    /// duplicating the entry it is still holding).
    fn note_host_park(&mut self, ty: u32, fut: Slot) {
        if !self.host_frames.contains(&ty) {
            return;
        }
        if self.host_pending.iter().any(|s| Slot::same_ref(*s, fut)) {
            return;
        }
        self.heap.retain(fut);
        self.host_pending.push(fut);
    }

    /// One poll spin over the host-pending set: drive each frame once
    /// (its `Future::yield` vtable fill — the minted wrapper — runs the
    /// cancel probe / the `__yield` resumption probe). Completed frames
    /// leave the set (the entry's reference released); pending frames
    /// stay for the next spin. The walk keeps each entry IN the set
    /// while it drives, so the drive's own re-park note dedups against
    /// it, and an index walk (never `mem::take`) means a propagated
    /// trap — the fail path through `__take` — leaves every reference
    /// exactly where it belongs. Answers whether any frame COMPLETED,
    /// so `run_ready` can drain the woken awaiters in the same pass.
    fn poll_hosts(&mut self) -> Result<bool, Trap> {
        let mut completed = false;
        let mut i = 0usize;
        while i < self.host_pending.len() {
            let fut = self.host_pending[i];
            match self.drive(fut) {
                Ok(Drive::Done) => {
                    self.host_pending.remove(i);
                    self.heap.release(fut);
                    completed = true;
                }
                Ok(Drive::Parked) => i += 1,
                Err(t) => return Err(t),
            }
        }
        Ok(completed)
    }

    /// The ready queue's drain (the `run_ready` body, split so the
    /// host-poll spin can re-drain after a completion wake).
    fn drain_ready(&mut self) -> Result<usize, Trap> {
        let mut n = 0;
        while let Some(fut) = self.ready.pop_front() {
            let r = self.drive(fut);
            self.heap.release(fut);
            r?;
            n += 1;
        }
        Ok(n)
    }

    /// The queued host-future slots, front first — the test/tooling
    /// read for a frame the embedder wants to `cancel` (the
    /// `first_ready` precedent, host side).
    pub fn first_host_pending(&self) -> Option<Slot> {
        self.host_pending.first().copied()
    }
}
