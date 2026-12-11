//! Ring 2: the machine. Frames, op bodies, natives, the async driving
//! loop, disposal, stack traces — and the raw root answer ([`RootRet`]).
//!
//! The engine speaks `Slot` only: it names the heap below it and the
//! image's precomputed tables, never a host type. Its cursor and queues
//! are `pub(in crate::engine)` (the capsule law); the host ring reaches
//! the machine only through the `pub(crate)` doors re-exported here.
//!
//! `mod.rs` is a surface: module declarations, the runtime `Limits` the
//! machine boots with, and the re-exports.

use std::rc::Rc;
use std::time::Duration;

use rut_core::binary::{ConstVal, Program};
use rut_core::ops::*;
use rut_core::types::{PrimTy, Repr, TyKind, TypeId};

use crate::heap::{cell_of, CellData, CellVal, Heap, OpaqueRef, Slot, Trap, TrapKind};

mod boot;
mod call;
mod consts;
pub(crate) mod disposal;
mod drive;
mod frame;
pub(crate) mod host_abi;
mod native;
mod ops;
mod records;
mod run;
mod scalar;
mod step;
mod threaded;
pub(crate) mod trace;
pub(crate) mod util;
mod vm;
mod wake;

#[cfg(test)]
mod tests;

pub use drive::{Drive, Idle, Wait};
pub use vm::Vm;
pub use wake::{HostWakes, HostWakesHandle};

pub(crate) use boot::BootParts;
pub(crate) use call::RootRet;
pub(crate) use host_abi::{Ctx, HostCode, HostSlot};

// the const-generic op codes and the untyped sentinel
use consts::*;

// free helpers live in the submodules; pull them into the engine root so
// the sibling modules reach them through `use super::*`
use util::*;

// the host ring converts host values under a declared type; the integer
// fit check is the engine's one numeric gate for that crossing (the
// `Value` encode walks `scalar::fits`)
pub(crate) use scalar::fits;

/// The machine's runtime budgets. `fuel: None` and
/// `heap_limit_bytes: None` are uncapped (the mechanism law); the
/// interrupt cadence only drives the hosted lanes' checks.
#[derive(Clone, Debug)]
pub struct Limits {
    pub fuel: Option<u64>,
    pub heap_limit_bytes: Option<u64>,
    pub interrupt_every: u32,
}

impl Default for Limits {
    fn default() -> Limits {
        Limits {
            fuel: None,
            heap_limit_bytes: None,
            interrupt_every: 1024,
        }
    }
}
