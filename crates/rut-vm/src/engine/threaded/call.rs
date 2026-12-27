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
    ) -> Result<Flow<Step>, Trap> {
        let Op::Call {
            func,
            argv_off,
            argc,
            dst,
        } = op
        else {
            unreachable_op!("op_call: unexpected op")
        };
        if matches!(
            self.code().program().funcs[*func as usize],
            rut_ir::program::Func::Host(_)
        ) {
            // park at this op on a trap — `resume()` re-runs the host fn
            // (including any nested `vm.call` it makes) rather than
            // skipping the call and losing its result.
            // The crossing itself is `Vm::call_host` — ONE
            // implementation shared by every call path, so every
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
            self.call_direct(*func, *argv_off, *argc, *dst);
            Ok(Flow::Redispatch)
        }
    }

    pub(super) unsafe fn t_call_i(
        &mut self,
        op: &Op,
        _regs: *mut Slot,
        pc: u32,
    ) -> Result<Flow<Step>, Trap> {
        let Op::CallI {
            slot,
            argv_off,
            argc,
            dst,
        } = op
        else {
            unreachable_op!("op_call_i: unexpected op")
        };
        // the body owns the pc law: it pins the frame at the op for the
        // crossing, advances past it before the enter or on the crossing's
        // success.
        self.call_interface(*slot, *argv_off, *argc, *dst, pc)?;
        // a crossing may relocate the stack — Redispatch re-derives the base
        Ok(Flow::Redispatch)
    }

    pub(super) unsafe fn t_call_fn(
        &mut self,
        op: &Op,
        _regs: *mut Slot,
        pc: u32,
    ) -> Result<Flow<Step>, Trap> {
        let Op::CallFn {
            fval,
            argv_off,
            argc,
            dst,
        } = op
        else {
            unreachable_op!("op_call_fn: unexpected op")
        };
        self.call_closure(*fval, *argv_off, *argc, *dst, pc)?;
        Ok(Flow::Redispatch)
    }

    pub(super) unsafe fn t_call_nat(
        &mut self,
        op: &Op,
        _regs: *mut Slot,
        pc: u32,
    ) -> Result<Flow<Step>, Trap> {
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
    ) -> Result<Flow<Step>, Trap> {
        let Op::Ret { val } = op else {
            unreachable_op!("op_ret: unexpected op")
        };
        let v = val
            .map(|r| unsafe { *regs.add(r as usize) })
            .unwrap_or(Slot::int(0));
        if let Some(out) = self.do_ret(v) {
            Ok(Flow::Done(Step::Ret(out)))
        } else {
            Ok(Flow::Redispatch)
        }
    }

    /// `Call` — direct call to a rut body. The pool span IS the callee's
    /// parameter list (a method's receiver is `argv[0]`), so one uniform
    /// copy loop covers every direct call.
    #[inline(always)]
    fn call_direct(&mut self, func: u32, argv_off: u32, argc: u16, dst: Reg) {
        let prog = self.code().program_rc();
        let args = self.cur_argv(&prog, argv_off, argc);
        self.enter(func, args, reg_opt(dst));
        for i in 0..args.len() {
            if self.is_ref(self.param_ty(func, i)) {
                self.heap().retain(self.reg(i as Reg));
            }
        }
    }

    /// `CallI` — the receiver is `argv[0]`. The caller hands in the op's own
    /// `pc` (the threaded dispatchers carry it in an argument — the frame's
    /// stored pc may be stale) and the body owns the pc law: the frame is
    /// pinned AT this op for a trap (the host crossing or the enter prep),
    /// and advances past it on success before a rut frame is pushed.
    #[inline(always)]
    fn call_interface(
        &mut self,
        slot: u32,
        argv_off: u32,
        argc: u16,
        dst: Reg,
        pc: u32,
    ) -> Result<(), Trap> {
        // pin the frame AT this op: a trap (inside the host crossing or
        // the enter prep) parks here, so `resume()` re-runs the call
        self.top_rut_mut().pc = pc;
        let prog = self.code().program_rc();
        let args = self.cur_argv(&prog, argv_off, argc);
        let recv = args[0];
        let ty = self
            .scalar_recv_ty(recv)
            .unwrap_or_else(|| self.effective_ty(self.reg(recv)));
        // the declared-fill law: every declared (type × interface) pair
        // answers EVERY slot of that interface — the walk's finish
        // (the Linker's `Program::finish`)
        let Some(fid) = self.code().program().vtables[ty.as_bits() as usize][slot as usize] else {
            unreachable!("declared-fill law, the Linker (Program::finish)")
        };
        // a host row reached through an itable slot: run the host
        // crossing; there is no frame to enter.
        if matches!(
            self.code().program().funcs[fid as usize],
            rut_ir::program::Func::Host(_)
        ) {
            self.call_host(fid, argv_off, argc, dst)?;
            self.top_rut_mut().pc = pc + 1;
            return Ok(());
        }
        self.top_rut_mut().pc = pc + 1;
        self.enter(fid, args, reg_opt(dst));
        let nparams = self.code().param_count(fid);
        for i in 0..args.len() {
            // the pool span always carries the receiver (argv[0]) — a
            // STATIC interface member spells no receiver param
            // (`trait_static.rs`'s `takes_recv`), so argv may run one past
            // the callee's params. The signature takes no reference to a
            // non-param slot: only a real param index decides the retain.
            if i < nparams && self.is_ref(self.param_ty(fid, i)) {
                self.heap().retain(self.reg(i as Reg));
            }
        }
        Ok(())
    }

    /// `CallFn` — closure call. Reads the captures by reference (no per-call
    /// `Vec` clone). A host-backed thunk reached through a closure value
    /// runs the host crossing (the same law `Call`/`CallI` keep).
    #[inline(always)]
    fn call_closure(
        &mut self,
        fval: Reg,
        argv_off: u32,
        argc: u16,
        dst: Reg,
        pc: u32,
    ) -> Result<(), Trap> {
        let prog = self.code().program_rc();
        let cell = cell_of(self.reg(fval));
        let CellData::Closure { func, captures } = &cell.data else {
            unreachable!("CallFn on a non-fn register (compiler-guaranteed)")
        };
        let fid = *func;
        let (host, captures): (bool, &[Slot]) = (
            matches!(prog.funcs[fid as usize], rut_ir::program::Func::Host(_)),
            captures.as_slice(),
        );
        if host {
            // a host function value carries zero captures; dispatch the
            // host crossing with the frame pinned at this op so a trap
            // resumes by re-running the call.
            debug_assert!(captures.is_empty(), "the host value carries zero captures");
            self.top_rut_mut().pc = pc;
            self.call_host(fid, argv_off, argc, dst)?;
            self.top_rut_mut().pc = pc + 1;
            return Ok(());
        }
        self.top_rut_mut().pc = pc + 1;
        let args = self.cur_argv(&prog, argv_off, argc);
        let (nparams, ncaptures, nregs) = match &prog.funcs[fid as usize] {
            rut_ir::program::Func::Rut(fc) => {
                (fc.params.len(), fc.n_captures as usize, fc.regs.len())
            }
            rut_ir::program::Func::Host(_) => unreachable!("the host arm returned above"),
        };
        let declared = nparams.saturating_sub(ncaptures);
        let copied = args.len().min(declared);
        self.enter(fid, &args[..copied], reg_opt(dst));
        for i in 0..copied {
            if self.is_ref(self.param_ty(fid, i)) {
                self.heap().retain(self.reg(i as Reg));
            }
        }
        for (i, &c) in captures.iter().enumerate() {
            if declared + i < nregs {
                self.set_reg((declared + i) as Reg, c);
                if self.is_ref(self.param_ty(fid, declared + i)) {
                    self.heap().retain(c);
                }
            }
        }
        Ok(())
    }
}
