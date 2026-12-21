//! Native backend — `become`-threaded dispatch with state in arguments.
//!
//! Each handler performs one op via the shared [`Machine`] method, then
//! **tail-calls** the next op's handler, carrying code/tags/regs/pc/fuel in
//! register arguments. `become` replaces the caller's frame with the
//! callee's, so a long scalar stretch never grows the stack and touches no
//! shared `self` memory.
//!
//! There is one `op_handler!` function per row of [`rut_ir::op_table!`] and
//! one dense table over [`NTAGS`]; withdrawn tag gaps carry the cold
//! `h_unreachable` function.

use crate::api::*;
use rut_ir::ops::{tags::*, Op, NTAGS};

macro_rules! op_handler {
    ($method:ident) => {
        extern "rust-preserve-none" fn $method<M: Machine>(
            m: *mut M,
            table: *const (),
            code: *const Op,
            tags: *const u8,
            regs: *mut M::Word,
            pc: u32,
            fuel: i64,
            fuel_used: u64,
        ) -> Result<M::Out, M::Err> {
            let used = fuel_used + 1;
            if fuel == 0 {
                return Err(unsafe { (*m).park(pc, used) });
            }
            let next_fuel = if fuel < 0 { fuel } else { fuel - 1 };
            let op = unsafe { &*code.add(pc as usize) };
            match unsafe { (*m).$method(op, regs, pc)? } {
                Flow::Next(n) => {
                    let tag = unsafe { *tags.add(n as usize) } as usize;
                    let h = unsafe { *(table as *const Handler<M>).add(tag) };
                    become h(m, table, code, tags, regs, n, next_fuel, used)
                }
                // the root `Ret`: the LAST writeback of the run — without
                // it a clean exit drops the register-resident fuel
                // counters and `fuel_used` reads 0
                Flow::Done(o) => {
                    unsafe { (*m).sync_fuel(next_fuel, used) };
                    return Ok(o);
                }
                Flow::Redispatch => {
                    let (c, t, r, p) = unsafe { (*m).frame_ptrs() };
                    let tag = unsafe { *t.add(p as usize) } as usize;
                    let h = unsafe { *(table as *const Handler<M>).add(tag) };
                    become h(m, table, c, t, r, p, next_fuel, used)
                }
            }
        }
    };
}

/// Cold handler for unused tag slots (withdrawn gaps and the layout pin).
#[cold]
#[inline(never)]
extern "rust-preserve-none" fn h_unreachable<M: Machine>(
    _m: *mut M,
    _table: *const (),
    _code: *const Op,
    _tags: *const u8,
    _regs: *mut M::Word,
    _pc: u32,
    _fuel: i64,
    _fuel_used: u64,
) -> Result<M::Out, M::Err> {
    panic!("unknown op tag")
}

macro_rules! emit_handlers {
    ($(($tag:ident, $num:literal, $method:ident, $t:ident, $pat:pat)),* $(,)?) => {
        $( op_handler!($method); )*
    };
}
rut_ir::op_table!(emit_handlers);

fn table<M: Machine>() -> Table<M> {
    let mut t: [Handler<M>; NTAGS] = [h_unreachable::<M>; NTAGS];
    macro_rules! emit_table {
        ($(($tag:ident, $num:literal, $method:ident, $t:ident, $pat:pat)),* $(,)?) => {
            $(
                t[$tag as usize] = $method::<M>;
            )*
        };
    }
    rut_ir::op_table!(emit_table);
    Table { entries: t }
}

/// Build the handler table once (store it alongside the `Machine`).
pub fn build_table<M: Machine>() -> Table<M> {
    table::<M>()
}

/// Run a threaded stretch from `pc`.
pub fn run<M: Machine>(m: &mut M, pc: u32, table: &Table<M>) -> Result<M::Out, M::Err> {
    let st = m.thread_state();
    let mp = m as *mut M;
    let tp = table.entries.as_ptr() as *const ();
    let tag = unsafe { *st.tags.add(pc as usize) } as usize;
    let h = unsafe { *(tp as *const Handler<M>).add(tag) };
    h(mp, tp, st.code, st.tags, st.regs, pc, st.fuel, st.fuel_used)
}
