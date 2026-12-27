//! rut-vm — the execution crate: the RC heap with Slot /
//! Value / Trap, and the interpreter with fuel+heap budgets.
//!
//! Three rings behind two public faces: `heap` (the value vocabulary) and
//! [`interp`] (the machine API). `engine` and `host` are private.

mod engine;
pub mod heap;
mod host;
pub mod interp;

pub use heap::{HostPayload, OpaqueRef, Slot, Trap, TrapKind};
pub use host::{Hosted, Opaque, Value};
pub use interp::{
    oneshot, BoundHostPkg, Canceled, HostLocator, HostPkg, HostPkgContext, HostWakes,
    HostWakesHandle, IntoVmParts, Receiver, Sender, VmBuilder, VmError, VmParts,
};
