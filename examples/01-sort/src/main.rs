//! 01-sort — a Rust app embedding rut.
//!
//! `index.rut` is the application: a sorting library — five algorithms
//! (insertion / bubble / selection / quicksort / merge sort) behind one
//! `offer fn` dispatcher. This file is the embedder: compile, verify,
//! then drive the library — the host owns the session, holds the opaque
//! bank, and reads results back as one JSON array string (`serialize`);
//! `Vec<i32>` itself never crosses.

use rut_host::{HostEngine, Limits, ProviderPolicy, RutStringHandle};
use std::path::Path;

/// The embedder's ENTIRE load half — the packer's one door: pack the
/// directory over the two seams and parse the bytes back. The project
/// is this directory; the deps ride the DEPOT — the conventional
/// embedder depot, `FileDepot::at(&mut fs, &rut_home_key()?)` (install-first:
/// `rut install` fills it; a miss is the loud install recipe, never a
/// network call).
fn load(base: &Path) -> Result<rut_driver::Bundle, rut_driver::RunError> {
    let fs = rut_native::Disk::new();
    let root = rut_native::resolve_cwd(base).map_err(|e| {
        rut_driver::RunError::law(format!("cannot resolve {}: {e}", base.display()))
    })?;
    let home = rut_native::rut_home_key()
        .map_err(|e| rut_driver::RunError::law(format!("cannot resolve the rut home: {e}")))?;
    let mut depot_fs = rut_native::Disk::new();
    let depot = rut_driver::FileDepot::at(&mut depot_fs, &home);
    let packed = rut_driver::Packer::builder(&fs, &depot)
        .build()
        .pack(&root)
        .map_err(|e| rut_driver::RunError::law(e.to_string()))?;
    rut_driver::Bundle::parse(packed.bytes())
}

fn main() {
    let program = load(Path::new(env!("CARGO_MANIFEST_DIR"))).expect("load the module dir");
    let compiled = rut_driver::Session::builder()
        .bundle(program)
        .build()
        .compile()
        .expect("compile the module dir");
    if !compiled.diags().is_empty() {
        eprint!("{}", compiled.render_diags());
        std::process::exit(1);
    }
    let limits = Limits {
        fuel: 500_000_000,
        cancel_fuel: 1_000_000,
        heap_limit_bytes: Some(64 * 1024 * 1024),
    };
    let mut engine = rut_wasmtime::Engine::builder(compiled.into_engine_input().expect("input"))
        .provider_policy(ProviderPolicy::new())
        .limits(limits)
        .build()
        .unwrap();

    let state: RutStringHandle = engine.call_offer("fill", (16u32, 42u32)).unwrap();
    println!(
        "fill(16, seed=42): {}",
        engine
            .call_offer::<_, RutStringHandle>("serialize", (state.clone(),))
            .unwrap()
    );
    for algo in ["insertion", "bubble", "selection", "quick", "merge"] {
        let (sorted, err): (RutStringHandle, RutStringHandle) = engine
            .call_offer("sort", (state.clone(), RutStringHandle::from(algo)))
            .unwrap();
        assert!(err.is_empty());
        let ok: bool = engine.call_offer("is_sorted", (sorted.clone(),)).unwrap();
        let rendered: RutStringHandle = engine.call_offer("serialize", (sorted,)).unwrap();
        println!("  {algo:<9} {ok}  {rendered}");
    }
    let (_, err): (RutStringHandle, RutStringHandle) = engine
        .call_offer("sort", (state, RutStringHandle::from("bogus")))
        .unwrap();
    println!("sort(bogus) = {:?}", err.as_str());
    println!("fuel used: {} of 500000000", engine.fuel_used());
}
