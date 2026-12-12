//! The typed call doors: [`Vm::call`], [`Vm::resume`], and
//! [`Vm::call_host_row`]. Ring 3's half of the crossing — host values in
//! (`convert::value_in`), the engine's raw root answer out (`call_slot` /
//! `resume_slot` / `call_host_entry`), and the decode back to Rust types
//! (`Ret::from_slot` / `convert::slot_to_value`). A decoded root slot that
//! owns a reference is released here: the raw answer transfers the pending
//! reference to this caller (the retain-once-before-frame-release law).

use crate::engine::{RootRet, Vm};
use crate::heap::{Slot, Trap, TrapKind};
use crate::host::args::CallArgs;
use crate::host::convert::{slot_to_value, value_in};
use crate::host::ret::Ret;
use crate::host::Value;

impl Vm {
    /// The typed host boundary: call an entry point with Rust values,
    /// get a Rust value back — `Value`/`Slot` are internal marshaling formats,
    /// never seen by the embedder. Re-entrancy, budgets, and trap
    /// semantics are exactly the raw `Vm::call_slot` lane's.
    ///
    /// The root slot decodes ONCE, directly (`Ret::from_slot`), instead of
    /// through a `Value` round trip — a composite keeps its honest heap
    /// shape. The decoded slot's pending reference (when the return type
    /// is ref-repr) is released after the decode: `from_slot` cloned its
    /// own handle/copy.
    pub fn call<A: CallArgs, R: Ret>(&mut self, entry: &str, args: A) -> Result<R, Trap> {
        let values = args.into_values();
        // the engine door owns the "no entry point" text; this read
        // supplies the declared return/param types for the crossing
        let ty = self.entry_point_ret_ty(entry)?;
        let func = self
            .prog
            .entry_point(entry)
            .expect("entry_point_ret_ty resolved the entry point");
        let nparams = self.prog.funcs[func as usize].params.len();
        if values.len() != nparams {
            return Err(Trap::new(
                TrapKind::Invalid,
                format!("`{entry}` takes {nparams} params, {} given", values.len()),
            ));
        }
        let mut slots = Vec::with_capacity(nparams);
        for (i, v) in values.iter().enumerate() {
            let pty = self.param_ty(func, i);
            slots.push(value_in(self, v, pty).map_err(|m| {
                Trap::new(TrapKind::Invalid, format!("`{entry}` argument {i}: {m}"))
            })?);
        }
        let RootRet::Value { slot, .. } = self.call_slot(entry, &slots)? else {
            // only `call_fid_ret_slot` sets the capture lane
            unreachable!("the typed call lane never captures its root ret")
        };
        let out = R::from_slot(self, slot, ty)?;
        if self.is_ref(ty) {
            self.heap.release(slot);
        }
        Ok(out)
    }

    /// Resume a budget-parked call, in Rust types. The parked function's
    /// declared return type rides the raw answer; the decoded slot's
    /// pending reference is released after the decode.
    pub fn resume<R: Ret>(&mut self) -> Result<R, Trap> {
        let RootRet::Value { slot, ty } = self.resume_slot()? else {
            // the resume lane never captures its root ret
            unreachable!("the typed resume lane never captures its root ret")
        };
        let out = R::from_slot(self, slot, ty)?;
        if self.is_ref(ty) {
            self.heap.release(slot);
        }
        Ok(out)
    }

    /// Direct dispatch of a REGISTERED host row by its registration
    /// name (`Vm::call_slot` is the entry-point twin; the compiler-minted
    /// row thunks — the host future lane's `__start`/`__yield`/`__take`/
    /// `__cancel` — are bodyless and carry no entry-table row). The args
    /// convert through the row's declared params (`value_in`), the body
    /// runs on the VM thread, and the answer decodes positionally
    /// (`slot_to_value`). A test/tooling read, like `first_ready`.
    pub fn call_host_row(&mut self, row: &str, args: &[Value]) -> Result<Value, Trap> {
        let func = self
            .prog
            .funcs
            .iter()
            .position(|f| {
                if f.host_id.is_none() {
                    return false;
                }
                // minted thunks carry the registration name as their
                // FuncCode name; decl rows carry it as the host_id (the
                // FuncCode name stays the bare decl name)
                self.prog.interner.name(f.name) == row
                    || f.host_id.is_some_and(|h| self.prog.interner.name(h) == row)
            })
            .ok_or_else(|| Trap::new(TrapKind::Invalid, format!("no host row `{row}`")))?
            as u32;
        let (params, ret) = {
            let f = &self.prog.funcs[func as usize];
            (f.params.clone(), f.ret)
        };
        if args.len() != params.len() {
            return Err(Trap::new(
                TrapKind::Invalid,
                format!(
                    "`{row}` takes {} params, {} given",
                    params.len(),
                    args.len()
                ),
            ));
        }
        let mut snapshot: Vec<Slot> = Vec::with_capacity(args.len());
        for (i, a) in args.iter().enumerate() {
            snapshot.push(
                value_in(self, a, params[i]).map_err(|m| {
                    Trap::new(TrapKind::Invalid, format!("`{row}` argument {i}: {m}"))
                })?,
            );
        }
        let (out, ret_is_ref) = self.call_host_entry(func, &snapshot)?;
        // the answer decodes positionally; the out slot's reference is
        // ours (the crossing-ownership law) — released after the decode
        let v = slot_to_value(out, ret, &self.prog, &self.heap);
        if ret_is_ref {
            self.heap.release(out);
        }
        Ok(v)
    }
}
