//! The typed call doors: [`Vm::call`] and [`Vm::resume`]. Ring 3's
//! half of the crossing — host values in (`convert::value_in`), the
//! engine's raw root answer out (`call_slot` / `resume_slot`), and the
//! decode back to Rust types (`Ret::from_slot`). A decoded root slot
//! that owns a reference is released here: the raw answer transfers
//! the pending reference to this caller (the retain-once-before-frame-
//! release law).

use crate::engine::{RootRet, Vm};
use crate::heap::{Trap, TrapKind};
use crate::host::args::CallArgs;
use crate::host::convert::value_in;
use crate::host::ret::Ret;

impl Vm {
    /// The typed host boundary: call an offered function with Rust values,
    /// get a Rust value back — `Value`/`Slot` are internal marshaling formats,
    /// never seen by the embedder. Re-entrancy, budgets, and trap
    /// semantics are exactly the raw `Vm::call_slot` lane's.
    ///
    /// The root slot decodes ONCE, directly (`Ret::from_slot`), instead of
    /// through a `Value` round trip — a composite keeps its honest heap
    /// shape. The decoded slot's pending reference (when the return type
    /// is ref-repr) is released after the decode: `from_slot` cloned its
    /// own handle/copy.
    pub fn call<A: CallArgs, R: Ret>(&mut self, offer: &str, args: A) -> Result<R, Trap> {
        let values = args.into_values();
        // the engine door owns the "no offered function" text; this read
        // supplies the declared return/param types for the crossing
        let ty = self.offer_ret_ty(offer)?;
        let func = self
            .program()
            .offer(offer)
            .expect("offer_ret_ty resolved the offered function");
        let nparams = match &self.program().funcs[func as usize] {
            rut_ir::program::Func::Rut(f) => f.params.len(),
            rut_ir::program::Func::Host(h) => h.params.len(),
        };
        if values.len() != nparams {
            return Err(Trap::new(
                TrapKind::Invalid,
                format!("`{offer}` takes {nparams} params, {} given", values.len()),
            ));
        }
        let mut slots = Vec::with_capacity(nparams);
        for (i, v) in values.iter().enumerate() {
            let pty = self.param_ty(func, i);
            slots.push(value_in(self, v, pty).map_err(|m| {
                Trap::new(TrapKind::Invalid, format!("`{offer}` argument {i}: {m}"))
            })?);
        }
        let RootRet { slot, .. } = self.call_slot(offer, &slots)?;
        let out = R::from_slot(self, slot, ty)?;
        if self.is_ref(ty) {
            self.heap().release(slot);
        }
        Ok(out)
    }

    /// Resume a budget-parked call, in Rust types. The parked function's
    /// declared return type rides the raw answer; the decoded slot's
    /// pending reference is released after the decode.
    pub fn resume<R: Ret>(&mut self) -> Result<R, Trap> {
        let RootRet { slot, ty } = self.resume_slot()?;
        let out = R::from_slot(self, slot, ty)?;
        if self.is_ref(ty) {
            self.heap().release(slot);
        }
        Ok(out)
    }
}
