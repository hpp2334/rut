//! The boot door: [`VmBuilder`], its three parts ([`VmParts`] /
//! [`IntoVmParts`]), the boot error ([`VmError`]), and the host join
//! ([`resolve_hosts`]). Ring 3 owns the whole construction lane: the
//! builder expects a FINISHED program (the compiler's walk —
//! `Program::finish` — the Linker ends by finishing it; a hand-built fixture
//! calls `finish()` itself), joins every declared host thunk against the registry, and only then
//! does ring 2 materialize the machine.
//!
//! ```ignore
//! let vm = Vm::builder()
//!     .program(program)     // the raw shape's head
//!     .limits(limits)       // unset ⇒ Limits::default() — uncapped
//!     .hosts(registry)
//!     .build()?;
//! ```
//!
//! A value that hands over its parts as a whole — the driver's
//! `RutRun::new()..compile()` product — seeds a builder through
//! [`Vm::new_from_compiled`]; `.limits(..)`/`.hosts(..)` on the
//! returned builder override the seeded values. The seam trait is
//! defined HERE, in rut-vm, and implemented in the driver (the
//! orphan-legal direction): rut-driver depends on rut-vm, so `Vm`
//! cannot name `Compiled` — the trait is the bridge.

use std::any::Any;
use std::rc::Rc;

use rut_ir::program::Program;

use crate::engine::{BootParts, HostSlot, Limits, Vm};
use crate::heap::{Trap, TrapKind};
use crate::host::registry::HostRegistry;

/// Why a [`VmBuilder::build`] refused: boot (a declared host fn never
/// bound, a const that cannot materialize) or a shape failure (no
/// program was ever given).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VmError {
    pub msg: String,
}

impl VmError {
    pub fn new(msg: impl Into<String>) -> VmError {
        VmError { msg: msg.into() }
    }
}

impl std::fmt::Display for VmError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.msg)
    }
}

impl std::error::Error for VmError {}

/// The three construction parts, handed over as one value by anything
/// implementing [`IntoVmParts`].
pub struct VmParts {
    pub program: Rc<Program>,
    pub limits: Limits,
    pub hosts: HostRegistry,
}

/// The seam: hand over a [`VmParts`]. Defined in rut-vm, implemented by
/// the driver (for its `Compiled`) — the value flows compile → boot
/// without the driver ever naming `Vm`'s fields.
pub trait IntoVmParts {
    fn into_vm_parts(self) -> Result<VmParts, VmError>;
}

/// The fluent builder — `Vm::builder()`. Unset `limits` mean
/// `Limits::default()` (uncapped — the mechanism law), unset `hosts`
/// means its default.
#[derive(Default)]
pub struct VmBuilder {
    program: Option<Rc<Program>>,
    limits: Option<Limits>,
    hosts: Option<HostRegistry>,
}

impl VmBuilder {
    /// The program to boot — the raw shape's head.
    pub fn program(mut self, program: Rc<Program>) -> Self {
        self.program = Some(program);
        self
    }

    /// Fuel/heap budgets. Unset ⇒ uncapped.
    pub fn limits(mut self, limits: Limits) -> Self {
        self.limits = Some(limits);
        self
    }

    /// The host-fn binding table, joined against the program's host
    /// thunks at boot.
    pub fn hosts(mut self, hosts: HostRegistry) -> Self {
        self.hosts = Some(hosts);
        self
    }

    /// Boot. The builder expects a finished program — the compiler's
    /// Linker's `Program::finish` ends by finishing it, and a hand-built
    /// fixture calls `finish()` itself — then the join: every host thunk the
    /// program declares must resolve against the registry, so a
    /// declared-but-unbound fn is a construction error, never a mid-run
    /// trap.
    pub fn build(self) -> Result<Vm, VmError> {
        let program = self.program.ok_or_else(|| {
            VmError::new("no program — the builder needs .program(..) or .new_from_compiled(..)")
        })?;
        let mut registry = self.hosts.unwrap_or_default();
        // the machine's ONE wake cell — the registry mints it, the
        // builder carries it to the machine (the identity law: the
        // registry's Arc and the Vm's are the same object)
        let wakes = registry.wakes();
        let (host_slots, host_keep) =
            resolve_hosts(&program, &mut registry).map_err(|t| VmError::new(t.msg))?;
        Vm::boot(BootParts {
            program,
            limits: self.limits.unwrap_or_default(),
            host_slots,
            host_keep,
            host_wakes: wakes,
        })
        .map_err(|t| VmError::new(t.msg))
    }
}

/// The host join (the boot law): resolve every host thunk's binding NOW.
/// Slots are dense by func idx, one row each — the adapter code pointer,
/// the boxed body's ctx word, the declared return for the refcount law,
/// and the return's is-ref verdict frozen as a bit. A declared-but-unbound
/// fn is a construction error, never a mid-run trap.
// the (rows, keeps) pair is the boot spec's shape
#[allow(clippy::type_complexity)]
pub(crate) fn resolve_hosts(
    prog: &Program,
    registry: &mut HostRegistry,
) -> Result<(Vec<HostSlot>, Vec<Box<dyn Any>>), Trap> {
    let mut host_slots: Vec<HostSlot> = Vec::with_capacity(prog.funcs.len());
    let mut host_keep: Vec<Box<dyn Any>> = Vec::new();
    for f in prog.funcs.iter() {
        match f {
            rut_ir::program::Func::Host(h) => {
                let b = registry.take_binding(h.binding).ok_or_else(|| {
                    Trap::new(
                        TrapKind::Invalid,
                        format!(
                            "host function `{}` is declared by the program but never bound — \
                             register the body in the HostRegistry before Vm::new",
                            h.label
                        ),
                    )
                })?;
                if let Some(k) = b.keep {
                    host_keep.push(k);
                }
                // the DECLARED return rides the entry (L5d): the adapter
                // writes the answer under the row's own return id;
                // the exact `is_ref` predicate, evaluated once here —
                // the compiler guarantees the ret id names a mounted row
                host_slots.push(HostSlot::new(b.code, b.ctx, h.ret, prog.is_ref(h.ret)));
            }
            rut_ir::program::Func::Rut(_) => host_slots.push(HostSlot::NEVER),
        }
    }
    Ok((host_slots, host_keep))
}

impl Vm {
    /// The construction door — `Vm::builder().program(..)..build()` for
    /// the raw shape, `Vm::new_from_compiled(..)` for a compiled value.
    /// The builder is the ONE load door: it expects a finished program
    /// and joins the hosts.
    pub fn builder() -> VmBuilder {
        VmBuilder::default()
    }

    /// Seed a builder from a value that hands over its parts — the
    /// driver's `Compiled`. The conversion runs HERE, eagerly: a
    /// compiled value with no program is an error now, not at
    /// `.build()`. `.limits(..)`/`.hosts(..)` on the returned builder
    /// override the seeded values.
    pub fn new_from_compiled(parts: impl IntoVmParts) -> Result<VmBuilder, VmError> {
        let parts = parts.into_vm_parts()?;
        Ok(VmBuilder {
            program: Some(parts.program),
            limits: Some(parts.limits),
            hosts: Some(parts.hosts),
        })
    }
}
