//! The machine struct and its accessors. The image tables and the four
//! domain groups (`Frame` stack, `Budget`, `HostLane`, `Sched`) are
//! `pub(in crate::engine)` (the capsule law); only `prog` and `heap` are
//! visible above the engine, and an embedder reads the machine through
//! its doors.

use super::budget::Budget;
use super::drive::Sched;
use super::frame::Frame;
use super::host_abi::HostLane;
use super::*;
use crate::image::Image;

pub struct Vm {
    pub prog: Rc<Program>,
    pub(crate) heap: Heap,
    /// the precomputed executable image (ring 1)
    pub(in crate::engine) image: Image,
    /// the frame machine: the ONE call stack, the active frame at `last()`
    pub(crate) frames: Vec<Frame>,
    /// the per-op fuel countdown + the ops-spent counter
    pub(in crate::engine) budget: Budget,
    /// the host dispatch rows, their bodies, the trap channel
    pub(in crate::engine) hosts: HostLane,
    pub(in crate::engine) const_slots: Vec<Slot>,
    /// the ONE call stack: every frame's register window lives here
    /// (`stack[base + r]` — the one-stack law)
    pub(crate) stack: Vec<Slot>,
    /// the threaded handler table, built once at boot; there is no bail path
    pub(in crate::engine) thread_table: rut_vm_threaded::Table<Vm>,
    /// the async driving loop's queues, clock, and wake cell
    pub(in crate::engine) sched: Sched,
}

impl Vm {
    pub fn heap_usage(&self) -> u64 {
        self.heap.used_bytes()
    }

    /// VM-heap high-water mark — the peak live
    /// heap over the run, for embedding/benching hosts.
    pub fn heap_peak(&self) -> u64 {
        self.heap.peak_bytes()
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
        let slot = self.heap.alloc_str(s)?;
        let p = self.heap.alloc_opaque(slot, rut_ir::types::TY_STR)?;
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

    /// A register's declared static type. The index is a register operand
    /// — the load gate range-checks every operand against the signature.
    pub(in crate::engine) fn regs_ty(&self, r: Reg) -> TypeId {
        self.prog.funcs[self.top_rut().func as usize].regs[r as usize]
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
        self.prog.funcs[func as usize].params[i]
    }

    pub(crate) fn is_ref(&self, ty: TypeId) -> bool {
        self.image.is_ref(ty)
    }
}
