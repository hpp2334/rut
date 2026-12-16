//! `impl rut_vm_threaded::Machine for Vm` — the threaded ABI.
//!
//! The bodies are inherent `t_*` methods in the family modules (`scalar`,
//! `object`, `array`, `call`, `map`); this file is the machine's ABI
//! surface: the hot-state hooks plus one inlined delegate per op, generated
//! from the single `rut_vm_threaded::op_table!` list.
//!
//! These methods are the **single and only source of truth** for the op
//! behavior, called by both the native `become` handlers and the portable
//! wasm loop. They read/write registers through the `regs` pointer passed
//! as an argument (not through the frame's window on the stack), so the hot
//! loop keeps state in registers. There is no slow path, no bail, and no
//! parallel match interpreter.

#[macro_use]
mod macros;

mod array;
mod call;
mod map;
mod object;
mod scalar;

use super::*;
use rut_vm_threaded::{Flow, Machine, ThreadState};

/// The `Machine` delegate view of the one op table: every row expands to
/// the thin `threaded_delegate!($op => $t)` forwarder for its body.
macro_rules! op_delegates {
    ($(($tag:ident, $num:literal, $op:ident, $t:ident, $pat:pat)),* $(,)?) => {
        $(
            threaded_delegate!($op => $t);
        )*
    };
}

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

    rut_vm_threaded::op_table!(op_delegates);
}

impl Vm {
    /// The one run door: enter the threaded dispatcher at the active
    /// frame's pc. Every real op is handled by its sole threaded body.
    pub(super) fn run_loop(&mut self) -> Result<RootRet, Trap> {
        let pc = self.top_rut().pc;
        let table = self.thread_table;
        rut_vm_threaded::run(self, pc, &table)
    }
}
