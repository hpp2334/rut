//! The engine drive: convert the compiled artifact to neutral `EngineInput`,
//! build a native wasmtime engine under the host policy/limits, call the
//! designated offer, and drive pending work to idle.

use rut_driver::ProviderKind;
use rut_host::{DriveOutcome, HostEngine, Limits, ProviderPolicy, Wait};

use super::RunError;

fn trap_err(reporter: &rut_driver::CompiledRun, t: rut_host::Trap) -> RunError {
    let report = reporter.render_trap(&t);
    RunError::Trap { trap: t, report }
}

/// Boot the native engine, call the offer, drive to idle, and forward the
/// captured provider output lines to `log`.
pub fn run_offer(
    compiled: rut_driver::CompiledRun,
    offer: &str,
    fuel: Option<u64>,
    allow_native: &[String],
    log: &mut dyn FnMut(&str),
) -> Result<(), RunError> {
    let targets = compiled.provider_targets().to_vec();
    let mut policy = ProviderPolicy::new();
    for name in allow_native {
        let mut found = false;
        for t in &targets {
            if &t.package_name == name && t.kind == ProviderKind::Native {
                policy
                    .allow_native(&t.package_name, t.package_hash, t.artifact_sha256)
                    .map_err(|e| RunError::Policy(e.0))?;
                found = true;
            }
        }
        if !found {
            return Err(RunError::Policy(format!(
                "package `{name}` declares no native provider target in this bundle"
            )));
        }
    }
    let reporter = compiled.clone();
    let input = compiled
        .into_engine_input()
        .map_err(|e| RunError::Compile(e.msg))?;
    let limits = Limits {
        fuel: fuel.unwrap_or(0),
        cancel_fuel: 1_000_000,
        heap_limit_bytes: Some(64 * 1024 * 1024),
    };
    let mut engine = rut_wasmtime::Engine::builder(input)
        .provider_policy(policy)
        .limits(limits)
        .build()
        .map_err(|t| RunError::Boot(t.message))?;
    let call_res = engine
        .call_offer_value(offer, &[])
        .map(|_| ())
        .map_err(|t| trap_err(&reporter, t));
    for line in engine.take_output_lines() {
        log(&line);
    }
    call_res?;
    let mut turns = 0usize;
    let drive_result: Result<(), RunError> = loop {
        match engine.drive(Wait::Block) {
            Ok(DriveOutcome::Idle) => break Ok(()),
            Ok(DriveOutcome::Blocked { .. }) => {
                turns += 1;
                if turns > 1_000_000 {
                    let t =
                        rut_host::Trap::new(rut_host::TrapKind::Busy, "driver made no progress");
                    break Err(trap_err(&reporter, t));
                }
            }
            Ok(DriveOutcome::Unwakeable) => {
                let t = rut_host::Trap::new(
                    rut_host::TrapKind::UnwakeablePending,
                    "pending work has no wake source",
                );
                break Err(trap_err(&reporter, t));
            }
            Err(t) => break Err(trap_err(&reporter, t)),
        }
    };
    for line in engine.take_output_lines() {
        log(&line);
    }
    drive_result
}
