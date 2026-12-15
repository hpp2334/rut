//! Threaded call/ret bodies: the call crossings (host and rut bodies), the
//! native call, and the frame-changing root return. A crossing may relocate
//! the stack — `Redispatch` re-derives the base.
use super::*;

impl Vm {
    // ---- calls / ret (frame change => Redispatch) ----

    pub(super) unsafe fn t_call(
        &mut self,
        op: &Op,
        _regs: *mut Slot,
        pc: u32,
    ) -> Result<Flow<RootRet>, Trap> {
        let Op::Call {
            func,
            argv_off,
            argc,
            dst,
        } = op
        else {
            unreachable_op!("op_call: unexpected op")
        };
        if self.prog.funcs[*func as usize].host.is_some() {
            // park at this op on a trap — `resume()` re-runs the host fn
            // (including any nested `vm.call` it makes) rather than
            // skipping the call and losing its result.
            // The crossing itself is `Vm::call_host` — ONE
            // implementation shared by both engines, so every
            // call-frame trim there lands here too (crossing-fastpath
            // phase 2: the Rc::clone borrow split and the write-back
            // `type_repr` lookup both live below that call).
            self.top_rut_mut().pc = pc;
            self.call_host(*func, *argv_off, *argc, *dst)?;
            self.top_rut_mut().pc = pc + 1;
            // a crossing may relocate the stack — Redispatch re-derives the base
            Ok(Flow::Redispatch)
        } else {
            self.top_rut_mut().pc = pc + 1;
            self.op_call(*func, *argv_off, *argc, *dst);
            Ok(Flow::Redispatch)
        }
    }

    pub(super) unsafe fn t_call_i(
        &mut self,
        op: &Op,
        _regs: *mut Slot,
        pc: u32,
    ) -> Result<Flow<RootRet>, Trap> {
        let Op::CallI {
            slot,
            argv_off,
            argc,
            dst,
        } = op
        else {
            unreachable_op!("op_call_i: unexpected op")
        };
        // the body owns the pc law (the same one `step_one` rides): it
        // pins the frame at the op for the crossing, advances past it
        // before the enter or on the crossing's success.
        self.op_call_i(*slot, *argv_off, *argc, *dst, pc)?;
        // a crossing may relocate the stack — Redispatch re-derives the base
        Ok(Flow::Redispatch)
    }

    pub(super) unsafe fn t_call_fn(
        &mut self,
        op: &Op,
        _regs: *mut Slot,
        pc: u32,
    ) -> Result<Flow<RootRet>, Trap> {
        let Op::CallFn {
            fval,
            argv_off,
            argc,
            dst,
        } = op
        else {
            unreachable_op!("op_call_fn: unexpected op")
        };
        self.top_rut_mut().pc = pc + 1;
        self.op_call_fn(*fval, *argv_off, *argc, *dst)?;
        Ok(Flow::Redispatch)
    }

    pub(super) unsafe fn t_call_nat(
        &mut self,
        op: &Op,
        _regs: *mut Slot,
        pc: u32,
    ) -> Result<Flow<RootRet>, Trap> {
        let Op::CallNat {
            nat,
            recv,
            argv_off,
            argc,
            dst,
        } = op
        else {
            unreachable_op!("op_call_nat: unexpected op")
        };
        // pin the frame to this op: the capture host crossing reads the
        // caller's pc as frame 0's call site, and a trap inside the nat
        // parks AT the nat (the same shape `call_host` keeps for its crossing)
        self.top_rut_mut().pc = pc;
        self.call_nat(*nat, *recv, *argv_off, *argc, *dst)?;
        self.top_rut_mut().pc = pc + 1;
        // a crossing may relocate the stack — Redispatch re-derives the base
        Ok(Flow::Redispatch)
    }

    pub(super) unsafe fn t_ret(
        &mut self,
        op: &Op,
        regs: *mut Slot,
        _pc: u32,
    ) -> Result<Flow<RootRet>, Trap> {
        let Op::Ret { val } = op else {
            unreachable_op!("op_ret: unexpected op")
        };
        let v = val
            .map(|r| unsafe { *regs.add(r as usize) })
            .unwrap_or(Slot::int(0));
        if let Some(out) = self.do_ret(v) {
            Ok(Flow::Done(out))
        } else {
            Ok(Flow::Redispatch)
        }
    }
}
