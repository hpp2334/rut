//! The VM's construction door — `Vm::builder()`, the
//! [`IntoVmParts`] seam, and the compiled-value constructor. `Vm::new`
//! is crate-internal now; every construction goes through the builder:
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

use std::rc::Rc;

use rut_core::binary::Program;

use super::{HostRegistry, Limits, Vm};

/// Why a [`VmBuilder::build`] refused: the load gate (the verifier
/// refused the program) or boot (a declared host fn never bound, a
/// const that cannot materialize) or a shape failure (no program was
/// ever given).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VmErrorKind {
    Verify,
    Boot,
}

/// Why a [`VmBuilder::build`] refused: a gate refusal, a boot failure,
/// or a shape failure. `.msg` is the text; boot-time traps carry their
/// message verbatim.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VmError {
    pub msg: String,
    pub kind: VmErrorKind,
}

impl VmError {
    pub fn new(msg: impl Into<String>) -> VmError {
        VmError {
            msg: msg.into(),
            kind: VmErrorKind::Boot,
        }
    }

    /// The load gate's refusal — the program the builder was handed
    /// does not verify.
    pub(crate) fn verify(msg: impl Into<String>) -> VmError {
        VmError {
            msg: msg.into(),
            kind: VmErrorKind::Verify,
        }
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

    /// Fuel/heap/interrupt budgets. Unset ⇒ uncapped.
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

    /// Boot. The load gate runs first — no `Vm` exists over an
    /// unverified program — then the join: every host thunk the program
    /// declares must resolve against the registry, so a
    /// declared-but-unbound fn is a construction error, never a mid-run
    /// trap.
    pub fn build(self) -> Result<Vm, VmError> {
        let program = self.program.ok_or_else(|| {
            VmError::new("no program — the builder needs .program(..) or .new_from_compiled(..)")
        })?;
        crate::verify::verify(&program).map_err(VmError::verify)?;
        Vm::new(
            program,
            &self.limits.unwrap_or_default(),
            self.hosts.unwrap_or_default(),
        )
        .map_err(|t| VmError::new(t.msg))
    }
}

impl Vm {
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

#[cfg(test)]
mod tests {
    use super::*;
    use rut_core::binary::{FuncCode, Program};
    use rut_core::types::{TypeTable, TY_NIL};
    use rut_core::IdentId;

    /// The load gate is the builder's: a program a hand edit corrupted
    /// (a register whose type id names no table row) is refused at
    /// build, and no `Vm` exists to run it.
    #[test]
    fn a_corrupt_program_is_refused_at_build() {
        let types = TypeTable::boot();
        let out_of_range = types.types.len() as u32 + 17;
        let f = FuncCode {
            name: IdentId(0),
            params: Vec::new(),
            ret: TY_NIL,
            n_captures: 0,
            regs: vec![out_of_range],
            argv: Vec::new(),
            labels: Vec::new(),
            code: Vec::new(),
            spans: Vec::new(),
            pos: Vec::new(),
            host_id: None,
        };
        let prog = Program {
            types,
            funcs: vec![f],
            ..Program::default()
        };
        let err = match Vm::builder().program(Rc::new(prog)).build() {
            Ok(_) => panic!("the gate must refuse a corrupt program"),
            Err(e) => e,
        };
        assert_eq!(err.kind, VmErrorKind::Verify, "{}", err.msg);
    }
}
