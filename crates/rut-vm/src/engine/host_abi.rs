//! The engine's host dispatch-row ABI: a code pointer, a state word, and the
//! declared return's ref verdict. The engine never learns what shape produced
//! the entry — the host ring's adapters do (`HostHandler::entry`).
//!
//! A host fn is one dispatch-table entry — the same unit every other table in
//! the VM trades in (threaded op handlers, vtables): a code pointer, a state
//! word, and the frozen `is_ref` bit for the refcount law.

use super::frame::Frame;
use super::*;
use crate::engine::Vm;
use crate::heap::Slot;
use std::any::Any;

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

    /// filler for non-host funcs — never dispatched (the `host`
    /// discriminant in the `FuncCode` routes, as in `hotpath(2)`)
    fn never(_vm: &mut Vm, _slots: &[Slot], _ctx: Ctx) -> Slot {
        debug_assert!(false, "non-host funcs never dispatch through the host lane");
        Slot::int(0)
    }
    pub const NEVER: HostSlot = HostSlot {
        code: Self::never,
        ctx: std::ptr::null(),
        ret_is_ref: false,
    };
}

/// The host lane — everything the machine keeps for host dispatch: the
/// dense row table, the boxed bodies its `ctx` words point into, the
/// trap channel, and the arg-spill scratch. Private to this module: the
/// engine reaches a host body ONLY through `Vm::call_host` /
/// `Vm::call_host_entry` and reports ONLY through `Vm::trap`.
pub(in crate::engine) struct HostLane {
    slots: Vec<HostSlot>,
    /// the boxed host bodies — `slots[i].ctx` points into these; owning
    /// them keeps every ctx word valid for the machine's lifetime
    #[allow(dead_code)] // nothing reads it — owning the boxes is its whole job
    keep: Vec<Box<dyn Any>>,
    trap: Option<Trap>,
    /// reused arg-snapshot spill for host arities past `INLINE_ARITY`
    scratch: Vec<Slot>,
}

impl HostLane {
    /// The one constructor — the boot join's resolved rows and keeps.
    pub(in crate::engine) fn new(slots: Vec<HostSlot>, keep: Vec<Box<dyn Any>>) -> HostLane {
        HostLane {
            slots,
            keep,
            trap: None,
            scratch: Vec::new(),
        }
    }
}

impl Vm {
    /// Dispatch `Op::Call` to a host function. The binding was resolved
    /// at the boot join: one `HostSlot` copy, one arg snapshot, one
    /// indirect call — no Rc, no name work, no `Value` enum, no envelope.
    /// The adapter (`HostHandler::entry`) reads the typed args itself and
    /// reports traps through the channel (§3.7 of the boundary plan).
    ///
    /// The crossing IS a stack frame: `Frame::Host` pushes for the
    /// body's duration, so a nested rut call stacks above it and the
    /// trace sees the crossing.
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
        let slot = self.hosts.slots[func as usize];
        // the operand span, sliced from the program's argv table. The
        // old shape paid an `Rc::clone` (+ drop) per call purely to
        // split borrows: the slice had to outlive the `&mut self` the
        // snapshot below takes. The raw pointer carries it instead.
        // SAFETY: `self.prog` is assigned once, at boot, and never
        // reassigned — the `Rc` holds its pointee for the Vm's whole
        // life, so the slice stays valid through the end of this call;
        // only immutable argv-table words are read through it (the
        // program is frozen after construction — the same trust the
        // threaded loop's raw pointers run on).
        let args: &[Reg] = unsafe {
            let prog = &*Rc::as_ptr(&self.prog);
            let f = self.top_rut().func as usize;
            &prog.funcs[f].argv[argv_off as usize..argv_off as usize + argc as usize]
        };
        // snapshot the args: the stack may move inside the body (nested
        // calls). `Slot` is Copy (one machine word).
        const INLINE_ARITY: usize = 8;
        let mut inline = [Slot::null(); INLINE_ARITY];
        let mut spill: Vec<Slot> = Vec::new();
        let snapshot: &[Slot] = if args.len() <= INLINE_ARITY {
            for (i, a) in args.iter().enumerate() {
                inline[i] = self.reg(*a);
            }
            &inline[..args.len()]
        } else {
            spill = std::mem::take(&mut self.hosts.scratch); // reused, never in practice
            spill.extend(args.iter().map(|a| self.reg(*a)));
            &spill
        };
        // ONE indirect call — the same unit an op dispatch pays. The
        // adapter converts, invokes the body, and reports traps through
        // the channel.
        self.frames.push(Frame::Host {
            func,
            sp: self.stack.len() as u32,
        });
        let out = (slot.code)(self, snapshot, slot.ctx);
        let popped = self.frames.pop();
        debug_assert!(
            matches!(popped, Some(Frame::Host { func: f, .. }) if f == func),
            "the host crossing's frame is the stack top"
        );
        if args.len() > INLINE_ARITY {
            self.hosts.scratch = spill;
        }
        if let Some(t) = self.hosts.trap.take() {
            return Err(t);
        }
        // the returned slot's reference count IS the register's —
        // transfer, not borrow (crossing-ownership law).
        // The is-ref verdict is the join's bit (phase 2) — no
        // `type_repr` lookup on the hot path.
        if let Some(d) = reg_opt(dst) {
            if slot.ret_is_ref {
                let old = self.swap_reg(d, out);
                self.heap.release(old);
            } else {
                self.set_reg(d, out);
            }
        }
        Ok(())
    }

    /// Invoke a host slot's body directly on prepared argument slots —
    /// the engine's one host-call unit for the drive lane's thunk crossing
    /// and the test row lane (`crate::testing::call_row`); the hot op
    /// path is [`Vm::call_host`], which owns the register write-back. The
    /// binding was resolved at boot; a body reports its trap through the
    /// channel. The crossing's `Frame::Host` pushes for the body's
    /// duration (the same law `call_host` keeps), so a nested rut call
    /// stacks above it and the trace sees the crossing. The answer is
    /// the raw out slot plus the join's frozen ret-is-ref bit — the
    /// caller owns the reference.
    pub(crate) fn call_host_entry(
        &mut self,
        func: u32,
        args: &[Slot],
    ) -> Result<(Slot, bool), Trap> {
        let slot = self.hosts.slots[func as usize];
        self.frames.push(Frame::Host {
            func,
            sp: self.stack.len() as u32,
        });
        let out = (slot.code)(self, args, slot.ctx);
        let popped = self.frames.pop();
        debug_assert!(
            matches!(popped, Some(Frame::Host { func: f, .. }) if f == func),
            "the host crossing's frame is the stack top"
        );
        if let Some(t) = self.hosts.trap.take() {
            return Err(t);
        }
        Ok((out, slot.ret_is_ref))
    }

    pub(crate) fn trap_taken(&mut self, t: Trap) -> Slot {
        self.hosts.trap = Some(t);
        Slot::int(0)
    }
}
