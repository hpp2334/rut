//! rut-vm — the execution crate: the RC heap with Slot /
//! Value / Trap, the load-time verifier (RFC
//! 0033 §2), and the interpreter with fuel+heap budgets.

pub mod heap;
pub mod interp;

mod host;
pub(crate) mod verify;

#[cfg(test)]
pub(crate) mod testing;

pub use heap::{HostPayload, OpaqueRef, Slot, Trap, TrapKind};
pub use host::{Opaque, Value};
pub use interp::{
    builder::{IntoVmParts, VmBuilder, VmError, VmErrorKind, VmParts},
    Completer, HostPkg, HostPkgContext, HostWakes, HostWakesHandle, FAILED, PENDING, READY,
};
