//! Shared test fixtures and the test-only row door: every test machine
//! boots through the builder — the one load door — so a fixture cannot
//! skip the verifier.

use std::rc::Rc;

use rut_ir::program::Program;

use crate::heap::{Slot, Trap, TrapKind};
use crate::host::convert::{slot_to_value, value_in};
use crate::interp::{HostRegistry, Vm};
use crate::Value;

/// A bare machine: the boot type table, no funcs, no consts, no host
/// rows.
pub(crate) fn bare_vm() -> Vm {
    let prog = Program {
        types: rut_ir::types::TypeTable::boot(),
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

/// Direct dispatch of a REGISTERED host row by its registration
/// name (`Vm::call_slot` is the entry-point twin; the compiler-minted
/// row thunks — the host future lane's `__start`/`__yield`/`__take`/
/// `__cancel` — are bodyless and carry no entry-table row). The args
/// convert through the row's declared params (`value_in`), the body
/// runs on the VM thread, and the answer decodes positionally
/// (`slot_to_value`). A test/tooling read, like `first_ready`.
pub(crate) fn call_row(vm: &mut Vm, row: &str, args: &[Value]) -> Result<Value, Trap> {
    let func = vm
        .prog
        .funcs
        .iter()
        .position(|f| {
            if f.host_id.is_none() {
                return false;
            }
            // minted thunks carry the registration name as their
            // FuncCode name; decl rows carry it as the host_id (the
            // FuncCode name stays the bare decl name)
            vm.prog.interner.name(f.name) == row
                || f.host_id.is_some_and(|h| vm.prog.interner.name(h) == row)
        })
        .ok_or_else(|| Trap::new(TrapKind::Invalid, format!("no host row `{row}`")))?
        as u32;
    let (params, ret) = {
        let f = &vm.prog.funcs[func as usize];
        (f.params.clone(), f.ret)
    };
    if args.len() != params.len() {
        return Err(Trap::new(
            TrapKind::Invalid,
            format!(
                "`{row}` takes {} params, {} given",
                params.len(),
                args.len()
            ),
        ));
    }
    let mut snapshot: Vec<Slot> = Vec::with_capacity(args.len());
    for (i, a) in args.iter().enumerate() {
        snapshot.push(
            value_in(vm, a, params[i])
                .map_err(|m| Trap::new(TrapKind::Invalid, format!("`{row}` argument {i}: {m}")))?,
        );
    }
    let (out, ret_is_ref) = vm.call_host_entry(func, &snapshot)?;
    // the answer decodes positionally; the out slot's reference is
    // ours (the crossing-ownership law) — released after the decode
    let v = slot_to_value(out, ret, &vm.prog, &vm.heap);
    if ret_is_ref {
        vm.heap.release(out);
    }
    Ok(v)
}
