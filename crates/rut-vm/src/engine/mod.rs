//! Ring 2: the machine. Frames, op bodies, natives, the async driving
//! loop, disposal, stack traces — and the raw root answer ([`RootRet`]).
//!
//! The engine speaks `Slot` only: it names the heap below it and the
//! program's machine tables, never a host type. Its domain capsules
//! are private behind named doors (the capsule law); the host ring
//! reaches the machine only through the `pub(crate)` doors re-exported
//! here.
//!
//! `mod.rs` is a surface: module declarations, the runtime `Limits` the
//! machine boots with, and the re-exports.

use rut_ir::ops::*;
use rut_ir::program::Program;
use rut_ir::types::{PrimTy, TyKind, TypeId};

use crate::heap::{
    cell_of, CellData, CellVal, Driver, FutureState, Heap, OpaqueRef, Settled, Slot, Source, Trap,
    TrapKind,
};

mod boot;
mod budget;
mod call;
mod code;
mod consts;
pub(crate) mod disposal;
mod drive;
pub(crate) mod frame;
mod future;
pub(crate) use host_future::Polled;
pub(crate) mod host_abi;
mod host_future;
pub(crate) mod native;
mod race;
mod records;
mod scalar;
mod task;
mod threaded;
pub(crate) mod trace;
pub(crate) mod util;
mod vm;
mod wake;

pub use drive::{Idle, Wait};
pub use vm::Vm;
pub use wake::{HostWakes, HostWakesHandle};

pub(crate) use boot::BootParts;
pub use call::{RootRet, Step};
pub(crate) use host_abi::{Ctx, HostCode, HostSlot};

// the ONE payload reader for a present `?T` slot (L4b) — the host ring
// (the typed boundary's decode) goes through this door like the engine's
// own opt arms do
pub(crate) use util::opt_payload;

// the const-generic op codes
use consts::*;

// free helpers live in the submodules; pull them into the engine root so
// the sibling modules reach them through `use super::*`
use util::*;

// the host ring converts host values under a declared type; the integer
// fit check is the engine's one numeric gate for that crossing (the
// `Value` encode walks `scalar::fits`)
pub(crate) use scalar::fits;

/// The machine's runtime budgets. `fuel: None` and
/// `heap_limit_bytes: None` are uncapped (the mechanism law).
#[derive(Clone, Debug, Default)]
pub struct Limits {
    pub fuel: Option<u64>,
    pub heap_limit_bytes: Option<u64>,
}
