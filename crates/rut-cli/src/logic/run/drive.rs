//! The engine drive: convert the compiled artifact to neutral `EngineInput`,
//! build a native wasmtime engine under the host policy/limits, call the
//! designated offer, and drive pending work to idle.

use rut_driver::ProviderKind;
use rut_host::{DriveOutcome, HostEngine, Limits, ProviderPolicy, Wait};

use super::RunError;

fn trap_err(t: rut_host::Trap) -> RunError {
    RunError::Trap {
        name: format!("{:?}", t.kind),
        msg: t.message,
    }
}

/// Boot the native engine, call the offer, drive to idle, and forward the
/// captured provider output lines to `log`.
pub fn run_offer(
    compiled: rut_driver::Compiled,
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
        .map_err(trap_err);
    for line in engine.take_output_lines() {
        log(&line);
    }
    call_res?;
    let mut turns = 0usize;
    loop {
        match engine.drive(Wait::Block).map_err(trap_err)? {
            DriveOutcome::Idle => break,
            DriveOutcome::Blocked { .. } => {
                turns += 1;
                if turns > 1_000_000 {
                    return Err(RunError::Trap {
                        name: "Busy".into(),
                        msg: "driver made no progress".into(),
                    });
                }
            }
            DriveOutcome::Unwakeable => {
                return Err(RunError::Trap {
                    name: "UnwakeablePending".into(),
                    msg: "pending work has no wake source".into(),
                });
            }
        }
    }
    for line in engine.take_output_lines() {
        log(&line);
    }
    Ok(())
}
