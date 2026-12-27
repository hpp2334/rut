//! The machine face: the public API of the rut VM.
//!
//! An embedder names [`Vm`], boots it through the [`VmBuilder`] (the one
//! load door — the builder expects a finished program: the compiler's
//! Linker's `Program::finish` ends by finishing it, and a hand-built
//! fixture calls `finish()` itself), registers host functions into a
//! [`HostRegistry`], calls exports with Rust types through [`Ret`] /
//! [`CallArg`], and drives async work with [`Wait`] / [`Idle`].
//!
//! This module is a face, not a ring: the implementation lives in the
//! crate's private rings (`engine`, `host`, `heap`), and every
//! item below is a re-export.

pub use crate::engine::{HostWakes, HostWakesHandle, Idle, Limits, Vm, Wait};
pub use crate::host::args::{CallArg, CallArgs};
pub use crate::host::boot::{IntoVmParts, VmBuilder, VmError, VmParts};
pub use crate::host::oneshot::{oneshot, Canceled, Receiver, Sender};
pub use crate::host::pkg::{BoundHostPkg, HostLocator, HostPkg, HostPkgContext};
pub use crate::host::registry::{ExpectedHostFns, HostRegistry};
pub use crate::host::ret::{Answer, Ret};
