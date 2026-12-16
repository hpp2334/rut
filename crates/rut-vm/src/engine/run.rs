//! The `run_loop` driver.
//!
//! `rut-vm-threaded` runs stretches of threaded (scalar) ops with a
//! tail-call dispatcher that carries the frame state in arguments. When it
//! reaches an unthreaded op it syncs the machine and returns
//! [`rut_vm_threaded::ThreadOut::Bail`]; this driver executes exactly that
//! one op with the match interpreter (`step_one`) and re-enters threading.
use super::*;

impl Vm {
    /// `pc` is always in range: the load gate refuses a function that is
    /// neither a host thunk nor a body (the body law).
    pub(super) fn run_loop(&mut self) -> Result<RootRet, Trap> {
        loop {
            let pc = self.top_rut().pc;
            let table = self.thread_table; // Copy — `run` takes `&mut self` and the table together
            match rut_vm_threaded::run(self, pc, &table)? {
                rut_vm_threaded::ThreadOut::Done(v) => return Ok(v),
                rut_vm_threaded::ThreadOut::Bail => {}
            }
            if let Some(v) = self.step_one()? {
                return Ok(v);
            }
        }
    }

    /// Execute exactly one op with the match interpreter. Returns
    /// `Some(root)` if this was the root `ret`.
    pub(super) fn step_one(&mut self) -> Result<Option<RootRet>, Trap> {
        let prog = Rc::clone(&self.prog);
        let (func, pc) = (self.top_rut().func, self.top_rut().pc);
        let op = &prog.funcs[func as usize].code[pc as usize];
        self.tick(pc)?;
        // `Ret` is the one op that can end the run — handle it here so the
        // root return value surfaces cleanly
        if let Op::Ret { val } = op {
            let v = val.map(|r| self.reg(r)).unwrap_or(Slot::int(0));
            return Ok(self.do_ret(v));
        }
        match op {
            Op::ArrGet {
                dst,
                arr,
                idx,
                repr,
            } => {
                self.op_arr_get(*dst, *arr, *idx, *repr)?;
                self.top_rut_mut().pc += 1;
            }
            Op::ArrSet {
                arr,
                idx,
                val,
                repr,
            } => {
                self.op_arr_set(*arr, *idx, *val, *repr)?;
                self.top_rut_mut().pc += 1;
            }
            Op::ArrGetF {
                dst,
                obj,
                field,
                idx,
                repr,
            } => {
                self.op_arr_get_f(*dst, *obj, *field, *idx, *repr)?;
                self.top_rut_mut().pc += 1;
            }
            Op::ArrSetF {
                obj,
                field,
                idx,
                val,
                repr,
            } => {
                self.op_arr_set_f(*obj, *field, *idx, *val, *repr)?;
                self.top_rut_mut().pc += 1;
            }
            Op::GetF {
                dst,
                obj,
                field,
                repr,
            } => {
                self.op_getf(*dst, *obj, *field, *repr)?;
                self.top_rut_mut().pc += 1;
            }
            Op::SetF {
                obj,
                field,
                val,
                repr,
            } => {
                self.op_setf(*obj, *field, *val, *repr)?;
                self.top_rut_mut().pc += 1;
            }
            Op::MakeRecord {
                dst,
                ty,
                argv_off,
                argc,
            } => {
                self.op_make_record(*dst, *ty, *argv_off, *argc)?;
                self.top_rut_mut().pc += 1;
            }
            Op::Call {
                func,
                argv_off,
                argc,
                dst,
            } => {
                if self.prog.funcs[*func as usize].host.is_some() {
                    // run with the frame AT this op: a trap (including a
                    // nested `vm.call` that ran out of fuel) parks here, so
                    // `resume()` re-runs the host fn instead of skipping it
                    self.call_host(*func, *argv_off, *argc, *dst)?;
                    self.top_rut_mut().pc += 1;
                } else {
                    self.top_rut_mut().pc += 1;
                    self.op_call(*func, *argv_off, *argc, *dst);
                }
            }
            Op::CallI {
                slot,
                argv_off,
                argc,
                dst,
            } => {
                // the body owns the pc law: it pins the frame at the op
                // for the crossing, advances past it before the enter
                let pc = self.top_rut().pc;
                self.op_call_i(*slot, *argv_off, *argc, *dst, pc)?;
            }
            Op::CallFn {
                fval,
                argv_off,
                argc,
                dst,
            } => {
                self.top_rut_mut().pc += 1;
                self.op_call_fn(*fval, *argv_off, *argc, *dst)?;
            }
            Op::CallNat {
                nat,
                recv,
                argv_off,
                argc,
                dst,
            } => {
                self.call_nat(*nat, *recv, *argv_off, *argc, *dst)?;
                self.top_rut_mut().pc += 1;
            }
            Op::ArrLit {
                dst,
                ty,
                argv_off,
                argc,
            } => {
                self.op_arr_lit(*dst, *ty, *argv_off, *argc)?;
                self.top_rut_mut().pc += 1;
            }
            Op::BrTable {
                idx,
                table_off,
                count,
                default,
            } => {
                let table = &self.prog.funcs[self.top_rut().func as usize].labels
                    [*table_off as usize..*table_off as usize + *count as usize];
                let raw = self.reg(*idx);
                // null names no member: the default arm (the async weave
                // retires a frame by nulling its state field — a re-drive
                // lands here)
                self.top_rut_mut().pc = if unsafe { raw.r.is_null() } {
                    *default
                } else {
                    let Some(member) = cell_of(raw).as_enum_member() else {
                        unreachable!("BrTable: the register is the checkpoint enum (verifier)")
                    };
                    table[member as usize]
                };
            }
            _ => {
                self.top_rut_mut().pc += 1;
                self.step(op.clone())?;
            }
        }
        Ok(None)
    }
}
