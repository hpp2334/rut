//! 00-todolist — a Rust app embedding rut.
//!
//! `index.rut` is the application: a todo-list library with full CRUD.
//! This file is the embedder: compile, verify, then drive the library
//! through its `offer fn` surface — the host owns the session, holds the
//! opaque container and the list handles, and every call crosses with
//! plain values only.

use rut_host::{HostEngine, Limits, ProviderPolicy, RutStringHandle};
use std::path::Path;

/// The embedder's ENTIRE load half — the pack+parse door over the two
/// seams. The project is this directory; the deps ride the DEPOT — the
/// conventional embedder depot, `FileDepot::at(&mut fs, &rut_home_key()?)`
/// (install-first: `rut install` in this directory fills it; a miss is
/// the walk's loud install recipe, never a network call). The packed
/// archive parses back as the program value; the compile happens at
/// `.compile()`, and what the source lane computes the packed lane
/// runs (the record-shape gate lives at
/// `crates/rut-driver/tests/packed_record_shapes.rs`).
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
    let program =
        load(std::path::Path::new(env!("CARGO_MANIFEST_DIR"))).expect("load the module dir");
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
        fuel: 1_000_000,
        cancel_fuel: 1_000_000,
        heap_limit_bytes: Some(4 * 1024 * 1024),
    };
    let input = compiled.into_engine_input().expect("engine input");
    let mut engine = rut_wasmtime::Engine::builder(input)
        .provider_policy(ProviderPolicy::new())
        .limits(limits)
        .build()
        .expect("build engine");
    let rendered: RutStringHandle = engine.call_offer("demo", ()).expect("demo");
    println!("{rendered}");
    let fuel: u64 = engine.fuel_used();
    println!("fuel used: {fuel} of 1000000");
}
