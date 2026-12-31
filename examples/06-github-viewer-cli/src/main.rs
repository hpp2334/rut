//! 06-github-viewer-cli — the Rust half of `rgh`: load, compile, drive.
//! The brain is `index.rut`; HTTP rides the repo `http` package's committed
//! WASI component, CLI I/O is the example-local `rgh_host` package supplied
//! in-process by this binary's typed `kind: "rust"` rows.

use rut_host::{HostEngine, Limits, ProviderPolicy, RutStringHandle, Wait};

mod rgh;
mod world;

fn main() {
    let args = std::env::args().skip(1).collect::<Vec<_>>().join("\n");
    let program = match world::load_project() {
        Ok(p) => p,
        Err(e) => {
            eprintln!("{e}");
            std::process::exit(2);
        }
    };
    let compiled = match rut_driver::Session::builder()
        .bundle(program)
        .build()
        .compile()
    {
        Ok(c) => c,
        Err(e) => {
            eprintln!("rgh: {e}");
            std::process::exit(1);
        }
    };
    if !compiled.diags().is_empty() {
        eprint!("{}", compiled.render_diags());
        std::process::exit(1);
    }
    let rust_targets = compiled.rust_provider_targets().to_vec();
    let limits = Limits {
        fuel: 250_000_000,
        cancel_fuel: 1_000_000,
        heap_limit_bytes: Some(64 * 1024 * 1024),
    };
    let input = match compiled.into_engine_input() {
        Ok(i) => i,
        Err(e) => {
            eprintln!("rgh: {e}");
            std::process::exit(1);
        }
    };
    let Some(target) = rust_targets.iter().find(|t| t.package_name == "rgh_host") else {
        eprintln!("rgh: boot: no rust provider target for `rgh_host`");
        std::process::exit(1);
    };
    let mut engine = match rut_wasmtime::Engine::builder(input)
        .provider_policy(ProviderPolicy::new())
        .rust_provider_for(target.package_hash, rgh::provider())
        .limits(limits)
        .build()
    {
        Ok(e) => e,
        Err(t) => {
            eprintln!("rgh: boot: {}", t.message);
            std::process::exit(1);
        }
    };
    if let Err(t) = engine.call_offer::<_, ()>("boot", (RutStringHandle::from(args),)) {
        eprintln!("rgh: boot function: {:?} — {}", t.kind, t.message);
        std::process::exit(1);
    }
    match engine.drive(Wait::Block) {
        Ok(rut_host::DriveOutcome::Idle) => {
            eprintln!("rgh: the brain retired without exit (a brain bug)");
            std::process::exit(1);
        }
        Ok(_) => {
            eprintln!("rgh: unexpected drive state");
            std::process::exit(1);
        }
        Err(t) => {
            eprintln!("rgh: trap: {:?} — {}", t.kind, t.message);
            std::process::exit(1);
        }
    }
}
