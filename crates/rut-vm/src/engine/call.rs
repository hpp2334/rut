//! The engine's call doors and its raw root answer.
//!
//! [`RootRet`] is what a root `Ret` produces: the slot and its declared
//! type, never the host's tagged `Value` row. [`Vm::call_slot`] /
//! [`Vm::resume_slot`] answer it; [`Vm::call_fid_ret_slot`] keeps its raw
//! capture lane; [`Vm::call_host`] is the hot op-path crossing and
//! [`Vm::call_host_entry`] the direct one.

use super::frame::InterpCursor;
use super::*;

/// The engine's root answer: a raw slot, or the dispatch lane's capture.
///
/// The loop never decodes its answer through the host `Value` row — it
/// hands the caller the root `Slot` and its declared `TypeId`. When the
/// type is ref-repr the pending reference transfers to the caller, which
/// decodes it and releases it (the retain-once-before-frame-release law).
/// `Captured` is [`Vm::call_fid_ret_slot`]'s lane: the slot landed in
/// `root_ret_slot` instead of being answered.
// `pub` (not `pub(crate)`) only because `impl Machine for Vm` names it as
// the trait's `Out` — a private-in-public rejection otherwise. The module
// is private and the `engine` re-export is `pub(crate)`, so the type is
// unnameable outside the crate.
#[derive(Clone, Copy)]
pub enum RootRet {
    /// The root value's slot and its declared return type; the pending
    /// reference (when the type is ref-repr) is the caller's.
    Value { slot: Slot, ty: TypeId },
    /// The raw capture lane stored the slot itself (the caller reads
    /// `root_ret_slot`); no value crosses here.
    Captured,
}

impl Vm {
    /// Call an entry point with prepared argument slots — the raw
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
    pub(crate) fn call_slot(&mut self, entry: &str, args: &[Slot]) -> Result<RootRet, Trap> {
        let Some(func) = self.prog.entry_point(entry) else {
            return Err(Trap::new(
                TrapKind::Invalid,
                format!("no entry point `{entry}`"),
            ));
        };
        let nparams = self.prog.funcs[func as usize].params.len();
        if args.len() != nparams {
            return Err(Trap::new(
                TrapKind::Invalid,
                format!("`{entry}` takes {nparams} params, {} given", args.len()),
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

    /// Call a compiled function id with prepared argument slots — the
    /// nested-run door the reflect dispatch row rides ([`Vm::call_slot`]
    /// minus the entry-point lookup; the caller owns the arg refs, the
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
    pub(super) fn discard_root_ret(&mut self, r: RootRet) {
        if let RootRet::Value { slot, ty } = r {
            if self.is_ref(ty) {
                self.heap.release(slot);
            }
        }
    }

    /// Dispatch `Op::Call` to a host function. The binding was resolved
    /// at the boot join: one `HostSlot` copy, one arg snapshot, one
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
        // SAFETY: `self.prog` is assigned once, at boot, and never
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

    pub(crate) fn entry_point_ret_ty(&self, entry: &str) -> Result<TypeId, Trap> {
        let f = self
            .prog
            .entry_point(entry)
            .ok_or_else(|| Trap::new(TrapKind::Invalid, format!("no entry point `{entry}`")))?;
        Ok(self.prog.funcs[f as usize].ret)
    }
}
