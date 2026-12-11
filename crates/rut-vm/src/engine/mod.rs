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

/// Const-generic op codes for the scalar op bodies: the opcode is
/// the operation, so each specialized `addi`/`andi`/`lti`/... instantiates a
/// monomorphic body and the `match OP` folds without relying on inlining.
/// (Enums can't be const generic params on stable, hence the `i32` codes.)
const IOP_ADD: i32 = 0;
const IOP_SUB: i32 = 1;
const IOP_MUL: i32 = 2;
const IOP_DIV: i32 = 3;
const IOP_MOD: i32 = 4;

const BOP_AND: i32 = 0;
const BOP_OR: i32 = 1;
const BOP_XOR: i32 = 2;
const BOP_SHL: i32 = 3;
const BOP_SHR: i32 = 4;
const BOP_WRAPSHL: i32 = 5;

/// Compare codes are shared by the int and float bodies (the operation is the
/// same, only the operand interpretation differs).
const COP_EQ: i32 = 0;
const COP_NE: i32 = 1;
const COP_LT: i32 = 2;
const COP_GT: i32 = 3;
const COP_LE: i32 = 4;
const COP_GE: i32 = 5;

const FOP_ADD: i32 = 0;
const FOP_SUB: i32 = 1;
const FOP_MUL: i32 = 2;
const FOP_DIV: i32 = 3;
const FOP_MOD: i32 = 4;

const TY_ANY: TypeId = u32::MAX;
