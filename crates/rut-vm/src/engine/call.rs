//! The engine's call doors and its raw root answer.
//!
//! [`RootRet`] is what a root `Ret` produces: the slot and its declared
//! type, never the host's tagged `Value` row. [`Vm::call_slot`] /
//! [`Vm::resume_slot`] answer it; [`Vm::call_fid_ret_slot`] returns the
//! callee's root slot.

use super::*;

/// The engine's root answer: the root slot plus its declared return type.
///
/// The loop never decodes its answer through the host `Value` row — it
/// hands the caller the root `Slot` and its declared `TypeId`. When the
/// type is ref-repr the pending reference transfers to the caller, which
/// decodes it and releases it (the retain-once-before-frame-release law).
// `pub` (not `pub(crate)`) only because `impl Machine for Vm` names it as
// the trait's `Out` — a private-in-public rejection otherwise. The module
// is private and the `engine` re-export is `pub(crate)`, so the type is
// unnameable outside the crate.
#[derive(Clone, Copy)]
pub struct RootRet {
    /// the root value's slot; the pending reference (when the type is
    /// ref-repr) is the caller's.
    pub slot: Slot,
    /// the callee's declared return type (the ref verdict's key)
    pub ty: TypeId,
}

/// The outcome of one task step (the parked-stack law's step): the
/// machine's run loop answers one of these per drive. `Machine::Out`
/// for [`Vm`] — a root run cannot park or cancel in this phase, so the
/// root doors map [`Step::Ret`] and treat the other arms as
/// unreachable.
pub enum Step {
    /// the active frame stack ran to a root `Ret` — the answer is the
    /// root's.
    Ret(RootRet),
    /// the running task parked on a future (`Op::Await`): its stack is
    /// stowed, its park is [`Park::Waiting`].
    Parked,
    /// the running task was cancelled at its own await: the op tore the
    /// task down and cleared `active`.
    Cancelled,
}

impl Vm {
    /// Call an offered function with prepared argument slots — the raw
    /// host lane ([`Vm::call`] is the typed twin; the caller owns the
    /// argument refs). The answer is the root slot plus its declared
    /// type; the pending reference (when the type is ref-repr) transfers
    /// to the caller.
    ///
    /// Traps unwind here. Re-entrant: a host fn holding `&mut Vm` may
    /// call back into rut — the nested run stacks directly above the
    /// crossing's `Frame::Host` under the same budget, and a propagated
    /// nested trap unwinds only the nested frames (the outer run stays
    /// resumable; resuming re-runs the host fn from its op, the standing
    /// host-fn-trap rule).
    pub(crate) fn call_slot(&mut self, offer: &str, args: &[Slot]) -> Result<RootRet, Trap> {
        let Some(func) = self.code().program().offer(offer) else {
            return Err(Trap::new(
                TrapKind::Invalid,
                format!("no offered function `{offer}`"),
            ));
        };
        let nparams = self.code().program().funcs[func as usize].params.len();
        if args.len() != nparams {
            return Err(Trap::new(
                TrapKind::Invalid,
                format!("`{offer}` takes {nparams} params, {} given", args.len()),
            ));
        }
        self.run_root(func, args)
    }

    /// Call a compiled function id with prepared argument slots — the
    /// nested-run door the reflect dispatch row rides ([`Vm::call_slot`]
    /// minus the offer lookup; the caller owns the arg refs). The
    /// answer is the callee's ROOT SLOT with its pending
    /// reference — never decoded through the host
    /// `Value` row: an honestly sealed composite would not survive the
    /// lossy round-trip.
    pub(crate) fn call_fid_ret_slot(&mut self, func: u32, args: Vec<Slot>) -> Result<Slot, Trap> {
        let nparams = self.code().program().funcs[func as usize].params.len();
        if args.len() != nparams {
            return Err(Trap::new(
                TrapKind::Invalid,
                format!("call takes {nparams} params, {} given", args.len()),
            ));
        }
        Ok(self.run_root(func, &args)?.slot)
    }

    /// Drop a root answer the caller does not want. A ref-typed answer's
    /// pending reference is released (the caller owns it — the
    /// retain-once law).
    pub(super) fn discard_root_ret(&mut self, r: RootRet) {
        if self.is_ref(r.ty) {
            self.heap().release(r.slot);
        }
    }

    /// Resume after a budget trap (the parked frame stack IS the loop
    /// state). The answer is the root slot plus its declared type; the
    /// pending reference transfers to the caller (see [`RootRet`]). A
    /// fuel-parked TASK resumes instead: its stack is already the
    /// active one, the step continues in place, and the door answers
    /// the unit root.
    pub(crate) fn resume_slot(&mut self) -> Result<RootRet, Trap> {
        if let Some(id) = self.sched().fuel_parked {
            // the fuel-parked task's stack IS the active stack (the fuel
            // park kept it in) — the step continues at its pc; the
            // parked-stack charge refunds first (the task runs again)
            self.task_refund(id);
            let out = self.run_loop();
            return match self.end_step(id, out) {
                Ok(()) => Ok(RootRet {
                    slot: Slot::int(0),
                    ty: rut_ir::types::TY_NIL,
                }),
                Err(t) => Err(t),
            };
        }
        // the re-entrancy guard: a task step in progress refuses the
        // loop's doors (a host body may not drive the loop)
        if self.sched().active.is_some() && !self.is_parked() {
            return Err(Trap::new(
                TrapKind::Invalid,
                "the driving loop is already running — a host body may not re-enter it",
            ));
        }
        if !self.is_parked() {
            return Err(Trap::new(TrapKind::Invalid, "nothing to resume"));
        }
        match self.run_loop() {
            Ok(Step::Ret(v)) => self.drain_disposal(v),
            Ok(_) => unreachable!("a root run cannot park or cancel (Phase 1)"),
            Err(t) => {
                if t.kind != TrapKind::OutOfFuel {
                    self.unwind_to(0);
                }
                Err(t)
            }
        }
    }

    pub(crate) fn offer_ret_ty(&self, offer: &str) -> Result<TypeId, Trap> {
        let f = self.program().offer(offer).ok_or_else(|| {
            Trap::new(TrapKind::Invalid, format!("no offered function `{offer}`"))
        })?;
        Ok(self.code().ret_ty(f))
    }
}
