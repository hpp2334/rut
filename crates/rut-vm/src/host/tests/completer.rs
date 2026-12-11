//! The completer's registry/identity tests: one wake cell per machine (the
//! registry's Arc IS the Vm's), and the sugar's mint rides the machine's
//! cell.

use std::rc::Rc;
use std::sync::Arc;

use rut_core::binary::Program;

use crate::engine::Vm;
use crate::host::completer::Completer;
use crate::host::registry::HostRegistry;

/// One cell per machine: the registry's Arc and the Vm's Arc are
/// the same object — the builder carries the registry's cell onto
/// the machine, so every host future minted through the sugars
/// bumps the cell the driving loop parks on.
#[test]
fn one_cell_per_machine_the_registry_and_the_vm_share_it() {
    let hosts = HostRegistry::new();
    let registry_wakes = hosts.wakes();
    let prog = rut_core::binary::Program {
        types: rut_core::types::TypeTable::boot(),
        ..rut_core::binary::Program::default()
    };
    let vm = Vm::builder()
        .program(Rc::new(prog))
        .hosts(hosts)
        .build()
        .expect("bare vm");
    assert!(
        Arc::ptr_eq(&registry_wakes, &vm.host_wakes()),
        "the registry's wake cell IS the machine's"
    );
}

/// A sugar-minted cell is wired: the exact mint the sugars'
/// `__start` rows emit — `Completer::with_wake(vm.host_wakes())` —
/// rides the machine's cell, so a body that settles its handed
/// completer from a worker bumps the SAME Arc the registry handed
/// the Vm. (The macro expansion itself is compile-checked by the
/// registration tests; dispatch needs a compiled program, which is
/// the driver tests' lane.)
#[test]
fn a_sugar_minted_completer_bumps_the_machines_cell() {
    let hosts = HostRegistry::new();
    let machine_wakes = hosts.wakes();
    let prog = Program {
        types: rut_core::types::TypeTable::boot(),
        ..Program::default()
    };
    let vm = Vm::builder()
        .program(Rc::new(prog))
        .hosts(hosts)
        .build()
        .expect("bare vm");

    // the sugar's `__start` mint, verbatim
    let c: Completer<i64> = Completer::with_wake(vm.host_wakes());
    assert_eq!(machine_wakes.generation(), 0, "nothing settled yet");

    // the body hands a clone to its worker; the worker settles
    let w = c.clone();
    std::thread::spawn(move || w.complete(5));

    // the MACHINE's cell moved — the driving loop's park would wake
    assert_eq!(machine_wakes.wait_since(0), 1);
    assert_eq!(c.poll(), 1);
    assert_eq!(c.take_result().expect("the answer"), 5);
}
