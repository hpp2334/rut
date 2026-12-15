//! `impl rut_vm_threaded::Machine for Vm` — the threaded ABI.
//!
//! The bodies are inherent `t_*` methods in the family modules (`scalar`,
//! `object`, `array`, `call`); this file is the machine's ABI surface: the
//! hot-state hooks plus one inlined delegate per op.
//!
//! These methods are the **single source of truth** for the threaded op
//! behavior, called by both the native `become` handlers and the portable
//! wasm loop. They read/write registers through the `regs` pointer passed
//! as an argument (not through the frame's window on the stack), so the hot
//! loop keeps state in registers.
//!
//! Ops not implemented here map to `T_SLOW` and run through the match
//! interpreter in `run_loop`/`step_one`.

#[macro_use]
mod macros;

mod array;
mod call;
mod object;
mod scalar;

use super::*;
use rut_vm_threaded::{Flow, Machine, ThreadState};

impl Machine for Vm {
    type Out = RootRet;
    type Err = Trap;
    type Word = Slot;

    fn thread_state(&mut self) -> ThreadState<Slot> {
        let func = self.top_rut().func;
        let pc = self.top_rut().pc;
        let base = self.top_rut().base as usize;
        let f = &self.prog.funcs[func as usize];
        let code = f.code.as_ptr();
        ThreadState {
            code,
            tags: self.image.op_tags[func as usize].as_ptr(),
            // SAFETY: `base` is the active frame's window start inside
            // `stack` (its end is the stack top by the invariant).
            regs: unsafe { self.stack.as_mut_ptr().add(base) },
            pc,
            fuel: self
                .budget
                .fuel
                .map(|f| f.min(i64::MAX as u64) as i64)
                .unwrap_or(-1),
            fuel_used: self.budget.fuel_used,
        }
    }

    fn sync(&mut self, pc: u32, fuel: i64, fuel_used: u64) {
        self.top_rut_mut().pc = pc;
        self.budget.fuel_used = fuel_used;
        self.budget.fuel = if fuel < 0 { None } else { Some(fuel as u64) };
    }

    fn park(&mut self, pc: u32, fuel_used: u64) -> Trap {
        self.top_rut_mut().pc = pc;
        self.budget.fuel_used = fuel_used;
        self.budget.fuel = Some(0);
        Trap::new(
            TrapKind::OutOfFuel,
            "fuel exhausted — the frame is parked; add fuel and resume()",
        )
    }

    fn sync_fuel(&mut self, fuel: i64, fuel_used: u64) {
        self.budget.fuel_used = fuel_used;
        self.budget.fuel = if fuel < 0 { None } else { Some(fuel as u64) };
    }

    fn frame_ptrs(&mut self) -> (*const Op, *const u8, *mut Slot, u32) {
        let func = self.top_rut().func;
        let base = self.top_rut().base as usize;
        let f = &self.prog.funcs[func as usize];
        let code = f.code.as_ptr();
        (
            code,
            self.image.op_tags[func as usize].as_ptr(),
            // SAFETY: `base` is the active frame's window start inside
            // `stack` (its end is the stack top by the invariant).
            unsafe { self.stack.as_mut_ptr().add(base) },
            self.top_rut().pc,
        )
    }

    threaded_delegate!(op_mov => t_mov);
    threaded_delegate!(op_constraw => t_constraw);
    threaded_delegate!(op_not => t_not);
    threaded_delegate!(op_addi => t_addi);
    threaded_delegate!(op_subi => t_subi);
    threaded_delegate!(op_waddi => t_waddi);
    threaded_delegate!(op_wsubi => t_wsubi);
    threaded_delegate!(op_wmuli => t_wmuli);
    threaded_delegate!(op_lti => t_lti);
    threaded_delegate!(op_addf => t_addf);
    threaded_delegate!(op_subf => t_subf);
    threaded_delegate!(op_mulf => t_mulf);
    threaded_delegate!(op_br => t_br);
    threaded_delegate!(op_jmp => t_jmp);
    threaded_delegate!(op_loophead => t_loophead);
    threaded_delegate!(op_arr_get => t_arr_get);
    threaded_delegate!(op_arr_set => t_arr_set);
    threaded_delegate!(op_arr_get_f => t_arr_get_f);
    threaded_delegate!(op_arr_set_f => t_arr_set_f);
    threaded_delegate!(op_getf => t_getf);
    threaded_delegate!(op_setf => t_setf);
    threaded_delegate!(op_call => t_call);
    threaded_delegate!(op_call_i => t_call_i);
    threaded_delegate!(op_call_fn => t_call_fn);
    threaded_delegate!(op_call_nat => t_call_nat);
    threaded_delegate!(op_ret => t_ret);
    threaded_delegate!(op_muli => t_muli);
    threaded_delegate!(op_divi => t_divi);
    threaded_delegate!(op_modi => t_modi);
    threaded_delegate!(op_andi => t_andi);
    threaded_delegate!(op_ori => t_ori);
    threaded_delegate!(op_xori => t_xori);
    threaded_delegate!(op_shli => t_shli);
    threaded_delegate!(op_shri => t_shri);
    threaded_delegate!(op_wrapshli => t_wrapshli);
    threaded_delegate!(op_eqi => t_eqi);
    threaded_delegate!(op_nei => t_nei);
    threaded_delegate!(op_gti => t_gti);
    threaded_delegate!(op_lei => t_lei);
    threaded_delegate!(op_gei => t_gei);
    threaded_delegate!(op_negi => t_negi);
    threaded_delegate!(op_divf => t_divf);
    threaded_delegate!(op_modf => t_modf);
    threaded_delegate!(op_negf => t_negf);
    threaded_delegate!(op_eqf => t_eqf);
    threaded_delegate!(op_nef => t_nef);
    threaded_delegate!(op_ltf => t_ltf);
    threaded_delegate!(op_gtf => t_gtf);
    threaded_delegate!(op_lef => t_lef);
    threaded_delegate!(op_gef => t_gef);
    threaded_delegate!(op_movref => t_movref);
    threaded_delegate!(op_const => t_const);
    threaded_delegate!(op_strcmp => t_strcmp);
    threaded_delegate!(op_arraycmp => t_arraycmp);
    threaded_delegate!(op_refeq => t_refeq);
    threaded_delegate!(op_optcmp => t_optcmp);
    threaded_delegate!(op_brtable => t_brtable);
    threaded_delegate!(op_newcell => t_newcell);
    threaded_delegate!(op_makerecord => t_makerecord);
    threaded_delegate!(op_own => t_own);
    threaded_delegate!(op_arrnew => t_arrnew);
    threaded_delegate!(op_arrlit => t_arrlit);
    threaded_delegate!(op_enumnew => t_enumnew);
    threaded_delegate!(op_tidof => t_tidof);
    threaded_delegate!(op_unbox => t_unbox);
    threaded_delegate!(op_box => t_box);
    threaded_delegate!(op_makeclosure => t_makeclosure);
    threaded_delegate!(op_panic => t_panic);
    threaded_delegate!(op_conv => t_conv);
    threaded_delegate!(op_strcodeat => t_strcodeat);
}
