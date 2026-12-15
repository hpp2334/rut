//! the VM drive: boot on the compiled run, call the offer, drive to
//! idle through the engine's protocol.

use super::RunError;

/// Boot the VM, call the designated offer fn, then run the engine's
/// driving protocol ([`rut_vm::interp::Vm::run_until_idle`]) to idle.
pub fn run_offer(
    compiled: rut_driver::Compiled,
    offer: &str,
    fuel: Option<u64>,
) -> Result<(), RunError> {
    let limits = rut_vm::interp::Limits {
        fuel,
        heap_limit_bytes: Some(64 * 1024 * 1024),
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
    vm.call::<_, ()>(offer, ()).map_err(|t| RunError::Trap {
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
