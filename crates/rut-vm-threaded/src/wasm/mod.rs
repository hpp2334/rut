//! Portable backend — a loop over the same [`Machine`] op methods.
//!
//! Used on wasm and any target without verified `become` lowering. It reads
//! the same threaded state snapshot and calls the same `Machine::op_*`
//! methods; the tag match is generated from [`rut_ir::op_table!`] and an
//! unknown tag is an immediate panic, never a silent no-op.

use crate::api::*;
use rut_ir::ops::tags::*;

pub fn build_table<M: Machine>() -> Table<M> {
    Table(core::marker::PhantomData)
}

pub fn run<M: Machine>(m: &mut M, pc0: u32, _table: &Table<M>) -> Result<M::Out, M::Err> {
    let st = m.thread_state();
    let (mut code, mut tags, mut regs) = (st.code, st.tags, st.regs);
    let mut pc = pc0;
    let mut fuel = st.fuel;
    let mut used = st.fuel_used;
    loop {
        let tag = unsafe { *tags.add(pc as usize) };
        used += 1;
        if fuel == 0 {
            return Err(m.park(pc, used));
        }
        if fuel > 0 {
            fuel -= 1;
        }
        let op = unsafe { &*code.add(pc as usize) };
        macro_rules! wasm_dispatch {
            ($(($tag:ident, $num:literal, $method:ident, $t:ident, $pat:pat)),* $(,)?) => {
                match tag {
                    $($tag => unsafe { m.$method(op, regs, pc)? },)*
                    _ => unreachable!("unknown op tag"),
                }
            };
        }
        let flow = rut_ir::op_table!(wasm_dispatch);
        match flow {
            Flow::Next(n) => pc = n,
            // the root `Ret`: the LAST writeback of the run — without it
            // a clean exit drops the locals and `fuel_used` reads 0
            Flow::Done(o) => {
                m.sync_fuel(fuel, used);
                return Ok(o);
            }
            Flow::Redispatch => {
                let (c, t, r, p) = m.frame_ptrs();
                code = c;
                tags = t;
                regs = r;
                pc = p;
            }
        }
    }
}
