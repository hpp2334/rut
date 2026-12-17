//! The engine's constructor: [`BootParts`] carries everything the host
//! ring already resolved (the image, the dense host rows and their keeps,
//! the one wake cell), and [`Vm::boot`] materializes the heap, the const
//! slots, and the threaded handler table.
//!
//! Ring 2 never names the registry: the join happened above it.

use std::any::Any;
use std::rc::Rc;

use rut_ir::program::Program;

use crate::heap::{Heap, ReleasePlan, Trap};
use crate::image::Image;

use super::budget::Budget;
use super::code::Code;
use super::drive::Sched;
use super::frame::CallStack;
use super::host_abi::HostLane;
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
        let code = Code::new(program, image, &heap)?;
        Ok(Vm::from_domains(
            code,
            heap,
            CallStack::new(),
            Budget::new(limits.fuel),
            HostLane::new(host_slots, host_keep),
            Sched::new(host_wakes),
        ))
    }
}
