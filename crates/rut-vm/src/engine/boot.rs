//! The engine's constructor: [`BootParts`] carries everything the host
//! ring already resolved (the image, the dense host rows and their keeps,
//! the one wake cell), and [`Vm::boot`] materializes the heap, the const
//! slots, and the threaded handler table.
//!
//! Ring 2 never names the registry: the join happened above it.

use std::any::Any;
use std::rc::Rc;

use rut_ir::program::{ConstVal, Program};

use crate::heap::{Heap, ReleasePlan, Slot, Trap, TrapKind};
use crate::image::Image;

use super::{HostSlot, HostWakesHandle, Limits, Vm};

/// Everything the boot split hands the engine: the verified program and
/// its image, the runtime limits, the resolved host rows, and the
/// machine's one wake cell.
pub(crate) struct BootParts {
    pub(crate) program: Rc<Program>,
    pub(crate) limits: Limits,
    pub(crate) image: Image,
    pub(crate) host_slots: Vec<HostSlot>,
    pub(crate) host_keep: Vec<Box<dyn Any>>,
    pub(crate) host_wakes: HostWakesHandle,
}

/// A const-pool string materialized into a heap slot at load (immortal:
/// the module keeps the Slot alive for the program's lifetime).
fn const_to_slot(c: &ConstVal, heap: &Heap) -> Result<Slot, String> {
    Ok(match c {
        ConstVal::I64(v) => Slot::int(*v),
        ConstVal::F64(v) => Slot::float(*v),
        ConstVal::Bool(v) => Slot::bool(*v),
        ConstVal::Str(s) => heap
            .alloc_str(s.clone())
            .map_err(|t| format!("load: {}", t.msg))?,
        ConstVal::TypeId(t) => Slot::int(t.as_bits() as i64),
    })
}

impl Vm {
    /// Materialize the machine over an already-verified image and a
    /// resolved host join. Crate-internal — [`Vm::builder`] is the only
    /// construction door.
    pub(crate) fn boot(parts: BootParts) -> Result<Vm, Trap> {
        let BootParts {
            program,
            limits,
            image,
            host_slots,
            host_keep,
            host_wakes,
        } = parts;
        let heap = Heap::new(
            limits.heap_limit_bytes,
            ReleasePlan::build(&program.types, &program.funcs),
            program.disposal_impls.clone(),
        );
        let mut const_slots = Vec::with_capacity(program.consts.len());
        for c in &program.consts {
            let s = const_to_slot(c, &heap).map_err(|m| Trap::new(TrapKind::Invalid, m))?;
            const_slots.push(s);
        }
        let thread_table = rut_vm_threaded::build_table::<Vm>();
        Ok(Vm {
            prog: program,
            heap,
            image,
            frames: Vec::new(),
            cur_func: 0,
            cur_pc: 0,
            cur_regs: Vec::new(),
            cur_ret_dst: None,
            running: false,
            root_ret_raw: false,
            root_ret_slot: None,
            fuel: limits.fuel,
            fuel_used: 0,
            interrupt_every: limits.interrupt_every.max(1),
            since_check: 0,
            host_slots,
            host_keep,
            host_trap: None,
            slot_scratch: Vec::new(),
            const_slots,
            reg_pool: Vec::new(),
            thread_table,
            ready: std::collections::VecDeque::new(),
            timers: std::collections::BTreeMap::new(),
            now_ms: 0,
            host_pending: Vec::new(),
            host_wakes,
            host_seen: std::cell::Cell::new(0),
        })
    }
}
