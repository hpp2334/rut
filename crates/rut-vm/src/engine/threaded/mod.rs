//! `impl rut_vm_threaded::Machine for Vm` — the threaded ABI.
//!
//! The bodies are inherent `t_*` methods in the family modules (`scalar`,
//! `object`, `array`, `call`, `map`); this file is the machine's ABI
//! surface: the hot-state hooks plus one inlined delegate per op, generated
//! from the single `rut_ir::op_table!` list.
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
mod future;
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
    type Out = Step;
    type Err = Trap;
    type Word = Slot;

    fn thread_state(&mut self) -> ThreadState<Slot> {
        let d = self.domains();
        let func = d.stack.top_rut().func;
        let pc = d.stack.top_rut().pc;
        let base = d.stack.top_rut().base as usize;
        let code = match &d.code.program().funcs[func as usize] {
            rut_ir::program::Func::Rut(f) => f.code.as_ptr(),
            rut_ir::program::Func::Host(_) => unreachable!("host rows own no ops"),
        };
        ThreadState {
            code,
            tags: d.code.op_tags(func),
            regs: d.stack.window_ptr(base),
            pc,
            fuel: d.budget.fuel_arg(),
            fuel_used: d.budget.used(),
        }
    }

    fn park(&mut self, pc: u32, fuel_used: u64) -> Trap {
        let d = self.domains();
        d.stack.top_rut_mut().pc = pc;
        d.budget.park(fuel_used);
        Trap::new(
            TrapKind::OutOfFuel,
            "fuel exhausted — the frame is parked; add fuel and resume()",
        )
    }

    fn sync_fuel(&mut self, fuel: i64, fuel_used: u64) {
        self.domains().budget.sync(fuel, fuel_used);
    }

    fn frame_ptrs(&mut self) -> (*const Op, *const u8, *mut Slot, u32) {
        let d = self.domains();
        let func = d.stack.top_rut().func;
        let base = d.stack.top_rut().base as usize;
        let code = match &d.code.program().funcs[func as usize] {
            rut_ir::program::Func::Rut(f) => f.code.as_ptr(),
            rut_ir::program::Func::Host(_) => unreachable!("host rows own no ops"),
        };
        let tags = d.code.op_tags(func);
        let regs = d.stack.window_ptr(base);
        let pc = d.stack.top_rut().pc;
        (code, tags, regs, pc)
    }

    rut_ir::op_table!(op_delegates);
}

impl Vm {
    /// The one run door: enter the threaded dispatcher at the active
    /// frame's pc. Every real op is handled by its sole threaded body.
    /// The answer is the STEP: a root `Ret`, a task park, or a task
    /// cancellation (a root run answers only the first).
    pub(super) fn run_loop(&mut self) -> Result<Step, Trap> {
        let (pc, table) = {
            let d = self.domains();
            (d.stack.top_rut().pc, d.code.thread_table())
        };
        rut_vm_threaded::run(self, pc, &table)
    }
}
