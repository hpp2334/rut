//! Call op bodies: the direct call, the interface call, and the closure
//! call. The pool span IS the callee's parameter list, so one uniform copy
//! loop covers every direct call.
use super::*;

impl Vm {
    /// The op's operand span, sliced from the CURRENT function's pool —
    /// ops address their argument lists by `(off, argc)`.
    #[inline(always)]
    pub(in crate::engine) fn cur_argv<'p>(
        &self,
        prog: &'p Program,
        off: u32,
        argc: u16,
    ) -> &'p [Reg] {
        &prog.funcs[self.top_rut().func as usize].argv[off as usize..off as usize + argc as usize]
    }

    /// `Call` — shared by `step` and the `run_loop` fast path.
    /// The pool span IS the callee's parameter list (a method's
    /// receiver is `argv[0]`), so one uniform copy loop covers every
    /// direct call.
    #[inline(always)]
    pub(in crate::engine) fn op_call(&mut self, func: u32, argv_off: u32, argc: u16, dst: Reg) {
        let prog = Rc::clone(&self.prog);
        let args = self.cur_argv(&prog, argv_off, argc);
        self.enter(func, args, reg_opt(dst));
        for i in 0..args.len() {
            if self.is_ref(self.param_ty(func, i)) {
                self.heap.retain(self.reg(i as Reg));
            }
        }
    }

    /// `CallI` — shared by `step` and the `run_loop` fast path; the
    /// receiver is `argv[0]`. The caller hands in the op's own `pc` (the
    /// threaded dispatchers carry it in an argument — the frame's stored
    /// pc may be stale) and the body owns the pc law: the frame is pinned
    /// AT this op for a trap (the host crossing or the enter prep), and
    /// advances past it on success before a rut frame is pushed.
    #[inline(always)]
    pub(in crate::engine) fn op_call_i(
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
        let prog = Rc::clone(&self.prog);
        let args = self.cur_argv(&prog, argv_off, argc);
        let recv = args[0];
        let ty = self
            .scalar_recv_ty(recv)
            .unwrap_or_else(|| self.effective_ty(self.reg(recv)));
        // the declared-fill law: every declared (type × interface) pair
        // answers EVERY slot of that interface — link checks it at boot
        let Some(fid) =
            self.prog.vtables[ty.scope_id() as usize][ty.local_id() as usize][slot as usize]
        else {
            unreachable!("declared-fill law, link.rs:972")
        };
        // an engine-backed thunk: a bodyless FuncCode whose
        // `host` names the registered body — the sleep future's
        // `Future::yield`. Run the host crossing; there is no frame to
        // enter (the same law `Op::Call` applies to host fns).
        if self.prog.funcs[fid as usize].host.is_some() {
            self.call_host(fid, argv_off, argc, dst)?;
            self.top_rut_mut().pc = pc + 1;
            return Ok(());
        }
        self.top_rut_mut().pc = pc + 1;
        self.enter(fid, args, reg_opt(dst));
        let nparams = self.prog.funcs[fid as usize].params.len();
        for i in 0..args.len() {
            // the pool span always carries the receiver (argv[0]) — a
            // STATIC interface member spells no receiver param
            // (`trait_static.rs`'s `takes_recv`), so argv may run one past
            // the callee's params. The signature takes no reference to a
            // non-param slot: only a real param index decides the retain.
            if i < nparams && self.is_ref(self.param_ty(fid, i)) {
                self.heap.retain(self.reg(i as Reg));
            }
        }
        Ok(())
    }

    /// `CallFn` — shared by `step` and the `run_loop` fast path. Reads the
    /// captures by reference (no per-call `Vec` clone).
    #[inline(always)]
    pub(in crate::engine) fn op_call_fn(
        &mut self,
        fval: Reg,
        argv_off: u32,
        argc: u16,
        dst: Reg,
    ) -> Result<(), Trap> {
        let prog = Rc::clone(&self.prog);
        let args = self.cur_argv(&prog, argv_off, argc);
        let cell = cell_of(self.reg(fval));
        let CellData::Closure { func, captures } = &cell.data else {
            unreachable!("CallFn on a non-fn register (verifier)")
        };
        let (fid, captures): (u32, &[Slot]) = (*func, captures.as_slice());
        let nparams = self.prog.funcs[fid as usize].params.len();
        let ncaptures = self.prog.funcs[fid as usize].n_captures as usize;
        let declared = nparams.saturating_sub(ncaptures);
        let nregs = self.prog.funcs[fid as usize].regs.len();
        let copied = args.len().min(declared);
        self.enter(fid, &args[..copied], reg_opt(dst));
        for i in 0..copied {
            if self.is_ref(self.param_ty(fid, i)) {
                self.heap.retain(self.reg(i as Reg));
            }
        }
        for (i, &c) in captures.iter().enumerate() {
            if declared + i < nregs {
                self.set_reg((declared + i) as Reg, c);
                if self.is_ref(self.param_ty(fid, declared + i)) {
                    self.heap.retain(c);
                }
            }
        }
        Ok(())
    }
}
