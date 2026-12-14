//! The engine's call doors and its raw root answer.
//!
//! [`RootRet`] is what a root `Ret` produces: the slot and its declared
//! type, never the host's tagged `Value` row. [`Vm::call_slot`] /
//! [`Vm::resume_slot`] answer it; [`Vm::call_fid_ret_slot`] returns the
//! callee's root slot.

use super::*;

/// The engine's root answer: a raw slot, or none.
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
pub enum RootRet {
    /// The root value's slot and its declared return type; the pending
    /// reference (when the type is ref-repr) is the caller's.
    Value { slot: Slot, ty: TypeId },
    /// No value crosses — a driven host thunk (`Vm::drive`'s host
    /// branch) or a step on an idle machine.
    None,
}

impl Vm {
    /// Call an offered fn with prepared argument slots — the raw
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
    pub(crate) fn call_slot(&mut self, offer: &str, args: &[Slot]) -> Result<RootRet, Trap> {
        let Some(func) = self.prog.offer(offer) else {
            return Err(Trap::new(
                TrapKind::Invalid,
                format!("no offered fn `{offer}`"),
            ));
        };
        let nparams = self.prog.funcs[func as usize].params.len();
        if args.len() != nparams {
            return Err(Trap::new(
                TrapKind::Invalid,
                format!("`{offer}` takes {nparams} params, {} given", args.len()),
            ));
        }
        let nregs = self.prog.funcs[func as usize].regs.len();
        let mut regs = self.take_regs(nregs);
        for (i, a) in args.iter().enumerate() {
            regs[i] = *a;
        }
        self.run_to_root(func, regs)
    }

    /// Call a compiled function id with prepared argument slots — the
    /// nested-run door the reflect dispatch row rides ([`Vm::call_slot`]
    /// minus the offer lookup; the caller owns the arg refs). The
    /// answer is the callee's ROOT SLOT with its pending
    /// reference — never decoded through the host
    /// `Value` row: an honestly sealed composite would not survive the
    /// lossy round-trip.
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
        let r = self.run_to_root(func, regs)?;
        let RootRet::Value { slot, .. } = r else {
            unreachable!("a root ret that ran a frame carries the root slot")
        };
        Ok(slot)
    }

    /// Drop a root answer the caller does not want. A `Value`'s pending
    /// reference is released (the caller owns it — the retain-once law);
    /// `None` holds nothing.
    pub(super) fn discard_root_ret(&mut self, r: RootRet) {
        if let RootRet::Value { slot, ty } = r {
            if self.is_ref(ty) {
                self.heap.release(slot);
            }
        }
    }

    /// Resume after a budget trap (the frame IS the loop state). The
    /// answer is the root slot plus its declared type; the pending
    /// reference transfers to the caller (see [`RootRet`]).
    pub(crate) fn resume_slot(&mut self) -> Result<RootRet, Trap> {
        if !self.cursor.running {
            return Err(Trap::new(TrapKind::Invalid, "nothing to resume"));
        }
        self.run_loop()
    }

    pub(crate) fn offer_ret_ty(&self, offer: &str) -> Result<TypeId, Trap> {
        let f = self
            .prog
            .offer(offer)
            .ok_or_else(|| Trap::new(TrapKind::Invalid, format!("no offered fn `{offer}`")))?;
        Ok(self.prog.funcs[f as usize].ret)
    }
}
