//! The machine struct and its accessors. The cursor, the image tables,
//! the host dispatch rows, and the async queues are `pub(in crate::engine)`
//! (the capsule law); only `prog`, `fuel_used`, and `heap` are visible
//! above the engine.

use super::frame::SavedFrame;
use super::*;
use crate::image::Image;

pub struct Vm {
    pub prog: Rc<Program>,
    pub(crate) heap: Heap,
    /// the precomputed executable image (ring 1)
    pub(in crate::engine) image: Image,
    pub(in crate::engine) frames: Vec<SavedFrame>,
    // active frame
    pub(in crate::engine) cur_func: u32,
    pub(in crate::engine) cur_pc: u32,
    pub(in crate::engine) cur_regs: Vec<Slot>,
    pub(in crate::engine) cur_ret_dst: Option<Reg>,
    pub(in crate::engine) running: bool,
    /// the raw-root-ret capture for the dispatch lane's nested run
    /// ([`Vm::call_fid_ret_slot`]): when set, the root `Ret` lands its
    /// slot here (the pending reference transfers) instead of decoding
    /// through the host `Value` row
    pub(in crate::engine) root_ret_raw: bool,
    pub(in crate::engine) root_ret_slot: Option<Slot>,
    pub(in crate::engine) fuel: Option<u64>,
    pub fuel_used: u64,
    pub(in crate::engine) interrupt_every: u32,
    pub(in crate::engine) since_check: u32,
    /// the dispatch table, dense by func idx — the boot join
    /// built it from the registry; the hot path copies one
    /// `HostSlot` (a code pointer, a state word, the declared return)
    /// and dispatches. No Rc, no name work, no allocation.
    pub(in crate::engine) host_slots: Vec<HostSlot>,
    /// the boxed host bodies — `host_slots[i].ctx` points into these;
    /// owning them keeps every ctx word valid for the machine's lifetime
    /// (single thread)
    /// (dead_code is the point: nothing reads it — owning the boxes
    /// keeps every `host_slots[i].ctx` word valid for the machine's
    /// lifetime)
    #[allow(dead_code)]
    pub(in crate::engine) host_keep: Vec<Box<dyn std::any::Any>>,
    /// the trap channel: a host body records its trap here instead of
    /// returning `Result`; `call_host` checks the flag the moment the
    /// body returns — the trap fires before the dst write
    pub(in crate::engine) host_trap: Option<Trap>,
    /// reused arg-snapshot spill for host arities past `INLINE_ARITY`
    /// (never taken in practice; the stack covers the common case)
    pub(in crate::engine) slot_scratch: Vec<Slot>,
    pub(in crate::engine) const_slots: Vec<Slot>,
    /// recycled per-frame register files (avoids a Vec alloc per call)
    pub(in crate::engine) reg_pool: Vec<Vec<Slot>>,
    /// threaded handler table, built once and reused across bails
    pub(in crate::engine) thread_table: rut_vm_threaded::Table<Vm>,
    // ---- the async driving loop ----
    /// launched/parked frames to (re)drive — plain cell handles, each
    /// queue entry owning one reference (retained on enqueue, released
    /// on pop)
    pub(in crate::engine) ready: std::collections::VecDeque<Slot>,
    /// sleep deadlines (the VM's virtual clock) → the frames they wake
    pub(in crate::engine) timers: std::collections::BTreeMap<u64, Vec<Slot>>,
    /// the virtual clock (deterministic: hosts advance it explicitly)
    pub(in crate::engine) now_ms: u64,
    /// host futures parked on their Completers — the driving loop's
    /// poll set. Each entry owns one reference (as `ready` does); the
    /// poll drives each once per spin, releases on completion, and
    /// keeps pending entries for the next spin.
    pub(in crate::engine) host_pending: Vec<Slot>,
    /// the machine's ONE wake cell — the registry's Arc, carried over
    /// by the boot join. Every host future's settle bumps it
    /// (`Completer::complete`/`fail` → `HostWakes::bump`), so a
    /// driving loop parked on it wakes exactly when a settle lands.
    /// One cell per machine, shared by every host future in it.
    pub(in crate::engine) host_wakes: HostWakesHandle,
    /// the wake-cell epoch the CURRENT driving turn's poll started at:
    /// `run_until_idle` snapshots it before each `run_ready`, and
    /// `wait_hosts` parks for a settle SINCE it. A settle that lands
    /// between the poll and the park moves the cell past this epoch,
    /// so the park answers at once and the loop re-polls (the
    /// race-free re-check — a park against the post-poll epoch could
    /// hang on work that already landed). Single-threaded machine:
    /// a `Cell`, no sync.
    pub(in crate::engine) host_seen: std::cell::Cell<u64>,
}

impl Vm {
    /// The machine's ONE wake cell (a clone of the Arc the boot join
    /// carried over from the registry) — the sugars mint every host
    /// future's `Completer` against
    /// it, and the driving loop's park lane (`wait_hosts`, ridden by
    /// `run_until_idle`) waits on it. Every settle bumps the
    /// generation; a waiter that parked before it wakes.
    pub fn host_wakes(&self) -> HostWakesHandle {
        self.host_wakes.clone()
    }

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

    /// Take the trap the last host body recorded — the test-visible twin of
    /// the dispatch check (`call_host`/`call_host_entry` take it themselves).
    #[cfg(test)]
    pub(crate) fn take_host_trap(&mut self) -> Option<Trap> {
        self.host_trap.take()
    }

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

    pub(in crate::engine) fn regs_ty(&self, r: Reg) -> TypeId {
        self.prog.funcs[self.cur_func as usize]
            .regs
            .get(r as usize)
            .copied()
            .unwrap_or(TY_ANY)
    }

    /// A scalar-repr vtable receiver's static type, if it is one.
    /// A primitive trait-impl target widens as a raw
    /// word — the slot names no cell, so the static register type (the
    /// verifier enforces registers hold their declared types) is the dispatch key. `None` = a ref-repr register: the cell
    /// handle's own type reaches the vtable.
    pub(in crate::engine) fn scalar_recv_ty(&self, recv: Reg) -> Option<TypeId> {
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
        self.image.is_ref(ty)
    }
}
