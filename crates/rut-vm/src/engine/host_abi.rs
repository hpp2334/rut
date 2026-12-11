//! The engine's host dispatch-row ABI: a code pointer, a state word, and the
//! declared return's ref verdict. The engine never learns what shape produced
//! the entry — the host ring's adapters do (`HostHandler::entry`).
//!
//! A host fn is one dispatch-table entry — the same unit every other table in
//! the VM trades in (threaded op handlers, vtables): a code pointer, a state
//! word, and the frozen `is_ref` bit for the refcount law.

use crate::engine::Vm;
use crate::heap::Slot;

pub type Ctx = *const ();
pub type HostCode = fn(&mut Vm, &[Slot], Ctx) -> Slot;

/// The dispatch-table row, dense by func idx after the join. Copy: the hot
/// path copies one entry out and dispatches.
#[derive(Clone, Copy)]
pub(crate) struct HostSlot {
    pub(crate) code: HostCode,
    pub(crate) ctx: Ctx,
    /// the join's verdict on `ret` — the `Vm::is_ref` predicate frozen once
    /// per binding: the write-back refcount law in `call_host` reads this bit
    /// instead of doing a per-call `type_repr` lookup. The bool packs into
    /// the struct's existing padding hole, so the entry stays small and
    /// `Copy`.
    pub(crate) ret_is_ref: bool,
}

impl HostSlot {
    /// Build one row from the join's resolved binding.
    pub(crate) fn new(code: HostCode, ctx: Ctx, ret_is_ref: bool) -> HostSlot {
        HostSlot {
            code,
            ctx,
            ret_is_ref,
        }
    }

    /// filler for non-host funcs — never dispatched (the `host_id`
    /// discriminant in the `FuncCode` routes, as in `hotpath(2)`)
    fn never(_vm: &mut Vm, _slots: &[Slot], _ctx: Ctx) -> Slot {
        debug_assert!(false, "non-host funcs never dispatch through host_slots");
        Slot::int(0)
    }
    pub const NEVER: HostSlot = HostSlot {
        code: Self::never,
        ctx: std::ptr::null(),
        ret_is_ref: false,
    };
}
