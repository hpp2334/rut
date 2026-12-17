//! The machine struct and its accessors. `Vm` is a composition root of six
//! closed capsules — boot-frozen code, the RC heap, the one call stack, the
//! budget, the host lane, and the scheduler. The layout is private to this
//! module; no `pub(in)` leaf is handed out. Every cross-module read or write
//! crosses a named capsule door; `Domains` is the one simultaneous-borrow
//! door. Only `program()` (public) and `heap()` (crate-internal) rise above
//! the engine.

use super::budget::Budget;
use super::code::Code;
use super::drive::Sched;
use super::frame::{CallStack, Frame, RutFrame};
use super::host_abi::HostLane;
use super::*;

pub struct Vm {
    /// the boot-frozen code capsule: linked program + image + consts +
    /// threaded table
    code: Code,
    /// the RC heap — refcounted, self-managed
    heap: Heap,
    /// the ONE call stack: frame records + register windows
    stack: CallStack,
    /// the per-op fuel countdown + the ops-spent counter
    budget: Budget,
    /// the host dispatch rows, their bodies, the trap channel
    hosts: HostLane,
    /// the async driving loop's queues, clock, and wake cell
    sched: Sched,
}

/// The one simultaneous-borrow door: disjoint references to every domain
/// capsule. A caller keeps the borrow in a short scope and drops it before
/// calling back into `&mut Vm` methods.
pub(in crate::engine) struct Domains<'a> {
    pub(in crate::engine) code: &'a Code,
    pub(in crate::engine) heap: &'a Heap,
    pub(in crate::engine) stack: &'a mut CallStack,
    pub(in crate::engine) budget: &'a mut Budget,
    pub(in crate::engine) hosts: &'a mut HostLane,
    pub(in crate::engine) sched: &'a mut Sched,
}

impl Vm {
    /// The one construction path — boot hands over the six capsules.
    pub(in crate::engine) fn from_domains(
        code: Code,
        heap: Heap,
        stack: CallStack,
        budget: Budget,
        hosts: HostLane,
        sched: Sched,
    ) -> Vm {
        Vm {
            code,
            heap,
            stack,
            budget,
            hosts,
            sched,
        }
    }

    /// The linked program (read-only, boot-frozen).
    pub fn program(&self) -> &Program {
        self.code().program()
    }

    /// The heap capsule (read-only; the heap mutates through interior
    /// mutability). Crate-internal — the host ring's capability.
    pub(crate) fn heap(&self) -> &Heap {
        &self.heap
    }

    /// The boot-frozen code capsule.
    pub(in crate::engine) fn code(&self) -> &Code {
        &self.code
    }

    /// The call-stack capsule (read-only).
    pub(in crate::engine) fn stack(&self) -> &CallStack {
        &self.stack
    }

    /// The budget capsule (read-only).
    pub(in crate::engine) fn budget(&self) -> &Budget {
        &self.budget
    }

    /// The scheduler capsule (read-only).
    pub(in crate::engine) fn sched(&self) -> &Sched {
        &self.sched
    }

    /// The frame records (outermost first, active at `last()`).
    pub(crate) fn frames(&self) -> &[Frame] {
        self.stack.frames()
    }

    /// The one simultaneous-borrow door over the six capsules.
    pub(in crate::engine) fn domains(&mut self) -> Domains<'_> {
        Domains {
            code: &self.code,
            heap: &self.heap,
            stack: &mut self.stack,
            budget: &mut self.budget,
            hosts: &mut self.hosts,
            sched: &mut self.sched,
        }
    }

    // ---- the hot frame accessors (delegating to the CallStack capsule) ----

    /// The active rut frame — the stack top.
    #[inline(always)]
    pub(super) fn top_rut(&self) -> &RutFrame {
        self.stack.top_rut()
    }

    /// The active rut frame, mutably.
    #[inline(always)]
    pub(crate) fn top_rut_mut(&mut self) -> &mut RutFrame {
        self.stack.top_rut_mut()
    }

    /// Read the active frame's register `r`.
    #[inline(always)]
    pub(crate) fn reg(&self, r: Reg) -> Slot {
        self.stack.reg(r)
    }

    /// Write the active frame's register `r`.
    #[inline(always)]
    pub(crate) fn set_reg(&mut self, r: Reg, v: Slot) {
        self.stack.set_reg(r, v);
    }

    /// Replace the active frame's register `r`, answering the old slot
    /// (the release-on-replace sites' shape).
    #[inline(always)]
    pub(super) fn swap_reg(&mut self, r: Reg, v: Slot) -> Slot {
        self.stack.swap_reg(r, v)
    }

    /// The op's operand span, sliced from the CURRENT function's pool —
    /// ops address their argument lists by `(off, argc)`.
    #[inline(always)]
    pub(in crate::engine) fn cur_argv<'p>(
        &self,
        prog: &'p Program,
        off: u32,
        argc: u16,
    ) -> &'p [Reg] {
        self.stack.cur_argv(prog, off, argc)
    }

    pub fn heap_usage(&self) -> u64 {
        self.heap().used_bytes()
    }

    /// VM-heap high-water mark — the peak live
    /// heap over the run, for embedding/benching hosts.
    pub fn heap_peak(&self) -> u64 {
        self.heap().peak_bytes()
    }

    /// The in-crossing rc: a host body storing a rut
    /// value takes its own reference (`retain` — the "retain on store"
    /// law) and releases it when the value leaves the store (`release`
    /// — "release on replace/remove"; §0.8 i's release-context
    /// law: rc work happens with the `Vm` at hand, inside the crossing).
    pub fn retain(&self, s: Slot) {
        self.heap().retain(s);
    }
    /// The in-crossing release — see [`Vm::retain`].
    pub fn release(&self, s: Slot) {
        self.heap().release(s);
    }

    /// The rut-visible runtime type of a value slot (a Rut box answers
    /// its payload type, a host box `TY_OPAQUE`, a cell its own type).
    pub fn value_ty(&self, s: Slot) -> TypeId {
        self.effective_ty(s)
    }

    /// The rut-visible type of a value slot: a rut-value
    /// box answers its payload's runtime type, a host payload box the box
    /// itself (TY_OPAQUE — `opaque::downcast<T>` answers `nil` for every
    /// rut T), anything else its cell's own type. Store entries (the P2
    /// repr) read through the tag; cells fall through.
    pub(in crate::engine) fn effective_ty(&self, s: Slot) -> TypeId {
        if let Some(e) = crate::heap::store::store_entry(s) {
            return match &e.e {
                crate::heap::store::OpaqueEntry::Host(_) => rut_ir::types::TY_OPAQUE,
                crate::heap::store::OpaqueEntry::Rut(r) => r.val_ty,
            };
        }
        cell_of(s).ty
    }

    /// The TidOf/downcast law: a host payload box has no rut runtime type
    /// — report the sentinel so `downcast<T>` compares false for every T
    /// and yields None — never a trap.
    pub(crate) fn tid_ty(&self, s: Slot) -> TypeId {
        if let Some(e) = crate::heap::store::store_entry(s) {
            if let crate::heap::store::OpaqueEntry::Host(_) = &e.e {
                return rut_ir::types::HOST_BOX_TID;
            }
        }
        self.effective_ty(s)
    }

    /// A sequence cell's elements, copied. Panics on a nil slot, a store
    /// box, or a non-sequence cell — the door answers for a sequence
    /// cell; the callers hold the cohort's own type.
    pub fn seq_items_copy(&self, s: Slot) -> Vec<Slot> {
        assert!(
            !unsafe { s.r.is_null() } && crate::heap::store::store_entry(s).is_none(),
            "seq_items_copy on a nil slot or a store box"
        );
        cell_of(s).seq_items_copy()
    }

    /// Mint an `opaque` box owning a rut `str` — `opaque(str)` for
    /// hosts that hand rut a handle over host-built text (the logger's
    /// named logger). The handle owns one reference.
    pub fn alloc_opaque_str(&mut self, s: String) -> Result<OpaqueRef, Trap> {
        let heap = self.heap();
        let slot = heap.alloc_str(s)?;
        let p = heap.alloc_opaque(slot, rut_ir::types::TY_STR)?;
        Ok(heap.opaque_handle_take(unsafe { p.r }))
    }

    /// The growth-charge hook for host-owned state: [`Heap::charge_public`]
    /// flowed through the VM because the heap is crate-private. A host
    /// package that grows its own buffer (the strbuild builder) consults
    /// this BEFORE growing, so the wasm heap budget governs host growth
    /// exactly as it governs engine cells.
    pub fn charge_public(&mut self, bytes: u64) -> Result<(), Trap> {
        self.heap().charge_public(bytes)
    }

    /// A register's declared static type. The index is a register operand
    /// — the load gate range-checks every operand against the signature.
    pub(in crate::engine) fn regs_ty(&self, r: Reg) -> TypeId {
        self.code().reg_ty(self.top_rut().func, r)
    }

    /// A scalar-repr vtable receiver's static type, if it is one.
    /// A primitive trait-impl target widens as a raw
    /// word — the slot names no cell, so the static register type (the
    /// verifier enforces registers hold their declared types) is the dispatch key. `None` = a ref-repr register: the cell
    /// handle's own type reaches the vtable.
    pub(in crate::engine) fn scalar_recv_ty(&self, recv: Reg) -> Option<TypeId> {
        let rty = self.regs_ty(recv);
        (rty != TY_ABSENT && !self.is_ref(rty)).then_some(rty)
    }

    /// A parameter's declared static type — `i` is a callee register
    /// index the call lane derives from the callee's own arity.
    pub(crate) fn param_ty(&self, func: u32, i: usize) -> TypeId {
        self.code().param_ty(func, i)
    }

    pub(crate) fn is_ref(&self, ty: TypeId) -> bool {
        self.code().is_ref(ty)
    }
}
