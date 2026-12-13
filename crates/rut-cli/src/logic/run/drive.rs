//! the VM drive: boot on the compiled run, call the entry, drive to
//! idle through the engine's protocol.

use super::RunError;

/// Boot the VM, call the designated entry fn, then run the engine's
/// driving protocol ([`rut_vm::interp::Vm::run_until_idle`]) to idle.
pub(crate) fn run_entry(
    compiled: rut_driver::Compiled,
    entry: &str,
    fuel: Option<u64>,
) -> Result<(), RunError> {
    let limits = rut_vm::interp::Limits {
        fuel,
        heap_limit_bytes: Some(64 * 1024 * 1024),
        interrupt_every: 1024,
    };
    // the installs rode the chain (`.pkg(..)`); the compiled run
    // carries the joined registry — the builder door takes it whole and
    // gates the program before any `Vm` exists
    let mut vm = rut_vm::interp::Vm::new_from_compiled(compiled)
        .map_err(|e| RunError::Boot(e.msg))?
        .limits(limits)
        .build()
        .map_err(|e| match e.kind {
            rut_vm::VmErrorKind::Verify => RunError::Verify(e.msg),
            rut_vm::VmErrorKind::Boot => RunError::Boot(e.msg),
        })?;
    // (the host bindings were installed against the rows snapshot at
    // `.compile()`; the registry came back on `Compiled`)
    vm.call::<_, ()>(entry, ()).map_err(|t| RunError::Trap {
        name: t.name().to_string(),
        msg: t.msg,
    })?;
    // the async driving loop, the engine's protocol at the
    // [`rut_vm::interp::Wait::Block`] policy — the native embedder's
    // lane: drain the ready queue, advance the virtual clock to the
    // next sleep deadline, and park on the wake cell while host
    // futures settle on their workers. Idle is the honest return;
    // under Block the only exits are idle or trap: a host future
    // that never completes hangs the run by law (the wait-forever
    // law — no budget, no hang guard; best-effort cancellation is
    // the disclosed contract).
    vm.run_until_idle(rut_vm::interp::Wait::Block)
        .map_err(|t| RunError::Trap {
            name: t.name().to_string(),
            msg: t.msg,
        })?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use rut_ir::program::{FuncCode, Program};
    use rut_ir::types::{TypeTable, TY_NIL};
    use rut_ir::IdentId;

    /// The builder's gate refusal keeps the CLI's own class — the
    /// verifier's message surfaces under `verify:`.
    #[test]
    fn a_gate_refusal_is_the_verify_class() {
        let types = TypeTable::boot();
        // the probe: an id whose scope the boot-only table never
        // mounted — the unmounted-scope falsifier (the load gate
        // refuses it by name)
        let unmounted = rut_ir::types::TypeId::pack(9, 0);
        let prog = Program {
            types,
            funcs: vec![FuncCode {
                name: IdentId(0),
                params: Vec::new(),
                ret: TY_NIL,
                n_captures: 0,
                regs: vec![unmounted],
                argv: Vec::new(),
                labels: Vec::new(),
                code: Vec::new(),
                spans: Vec::new(),
                pos: Vec::new(),
                host_id: None,
            }],
            ..Program::default()
        };
        let compiled = rut_driver::Compiled {
            graph: rut_compiler::GraphOutput {
                diags: Vec::new(),
                program: Some(prog),
            },
            hosts: rut_vm::interp::HostRegistry::new(),
        };
        match run_entry(compiled, "main", None) {
            Err(RunError::Verify(msg)) => {
                assert!(msg.contains("names no mounted row"), "{msg}")
            }
            other => panic!("a gate refusal must be RunError::Verify, got {other:?}"),
        }
    }
}
