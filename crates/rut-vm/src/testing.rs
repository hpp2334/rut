//! Shared test fixtures: every test machine boots through the builder —
//! the one load door — so a fixture cannot skip the verifier.

use std::rc::Rc;

use rut_core::binary::Program;

use crate::interp::{HostRegistry, Vm};

/// A bare machine: the boot type table, no funcs, no consts, no host
/// rows.
pub(crate) fn bare_vm() -> Vm {
    let prog = Program {
        types: rut_core::types::TypeTable::boot(),
        ..Program::default()
    };
    boot(prog, HostRegistry::new())
}

/// Boot `prog` with `hosts` through [`Vm::builder`].
pub(crate) fn boot(prog: Program, hosts: HostRegistry) -> Vm {
    Vm::builder()
        .program(Rc::new(prog))
        .hosts(hosts)
        .build()
        .expect("test fixture boots")
}
