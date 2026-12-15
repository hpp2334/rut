//! rut-vm — the execution crate: the RC heap with Slot /
//! Value / Trap, the load-time verifier (now the image's gate), and the
//! interpreter with fuel+heap budgets.
//!
//! Four rings behind two public faces: `heap` (the value vocabulary) and
//! [`interp`] (the machine API). `image`, `engine`, and `host` are private.

mod engine;
pub mod heap;
mod host;
mod image;
pub mod interp;

#[cfg(feature = "test-internal")]
pub mod testing;

pub use heap::{HostPayload, OpaqueRef, Slot, Trap, TrapKind};
pub use host::{Opaque, Value};
pub use interp::{
    Completer, HostPkg, HostPkgContext, HostWakes, HostWakesHandle, IntoVmParts, VmBuilder,
    VmError, VmErrorKind, VmParts, FAILED, PENDING, READY,
};
