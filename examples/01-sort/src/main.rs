//! 01-sort — a Rust app embedding rut.
//!
//! `mod.rut` is the application: a sorting library — five algorithms
//! (insertion / bubble / selection / quicksort / merge sort) behind one
//! `entry fn` dispatcher. This file is the embedder: compile, verify,
//! then drive the library — the host owns the session, holds the opaque
//! bank, and reads results back as one JSON array string (`serialize`);
//! `Vec<i32>` itself never crosses.

use std::path::Path;

/// The embedder's ENTIRE load half — the walk door over the two seams.
/// The project is this directory; the deps ride the DEPOT — the
/// conventional embedder depot, `FileDepot::at(&fs, &rut_home())`
/// (install-first: `rut install` fills it; a miss is the walk's loud
/// install recipe, never a network call).
fn load(base: &Path) -> Result<rut_driver::Walk, rut_driver::RunError> {
    let fs = rut_native::Disk::new();
    let key = base.to_string_lossy().into_owned();
    let lock = rut_driver::pack::read_lock(&fs, &key)?;
    let mut depot_fs = rut_native::Disk::new();
    let depot = rut_driver::FileDepot::at(&mut depot_fs, &rut_native::rut_home());
    let mut world = rut_driver::pack::World::new(&depot);
    let root = rut_driver::pack::walk_dir(&mut world, &fs, &key, &lock)?;
    Ok(world.into_loaded(root))
}

fn main() {
    // the manifest lane: this dir's `rut.jsonc` carries the deps —
    // calc is a DECLARED head like the rest (its path row into the
    // toolchain tree), so the walk mounts exactly the declared closure
    // and yields the pkgs — then the chain (the core prelude
    // auto-rides; no hand offers: the declared rows are the whole
    // world), verify, drive
    let loaded = load(Path::new(env!("CARGO_MANIFEST_DIR"))).expect("load the module dir");
    let compiled = loaded
        .pkgs
        .iter()
        .fold(rut_driver::RutRun::new(), |r, p| r.mount(p.clone()))
        .pkg(rut_std::math::pkg()) // calc: .d.rut ↔ bodies, checked at the install
        .entrypoint(&loaded.root)
        .compile()
        .expect("compile the module dir");
    assert!(compiled.graph.diags.is_empty());
    rut_vm::verify::verify(compiled.graph.program.as_ref().expect("no binary emitted")).unwrap();
    let limits = rut_vm::interp::Limits {
        fuel: Some(5_000_000),
        heap_limit_bytes: Some(8 * 1024 * 1024),
        interrupt_every: 1024,
    };
    let mut vm = rut_vm::interp::Vm::builder()
        .compiled(compiled)
        .limits(limits)
        .build()
        .unwrap();

    // the session: one bank, exact values in, JSON out — typed
    let c: rut_vm::OpaqueRef = vm.call("create", ()).unwrap();
    let ser = |vm: &mut rut_vm::interp::Vm| -> String {
        vm.call::<_, String>("serialize", (c.clone(),)).unwrap()
    };

    // an exact host-supplied input, sorted by hand-picked algorithms
    for x in [5i32, 2, 9, 2] {
        vm.call::<_, ()>("push", (c.clone(), x)).unwrap();
    }
    println!("pushed: {}", ser(&mut vm));
    vm.call::<_, String>("sort", (c.clone(), "insertion"))
        .unwrap();
    println!("after insertion: {}", ser(&mut vm));

    // the full sweep: same deterministic input, every algorithm, fuel
    // per call (the session runs under budgets)
    println!("fill(16, seed=42), each algorithm:");
    for algo in ["insertion", "bubble", "selection", "quick", "merge"] {
        vm.call::<_, ()>("fill", (c.clone(), 16u32, 42u32)).unwrap();
        let before = vm.fuel_used;
        vm.call::<_, String>("sort", (c.clone(), algo)).unwrap();
        let sorted: bool = vm.call("is_sorted", (c.clone(),)).unwrap();
        println!(
            "  {algo:<9} {sorted}  fuel {:>6}  {}",
            vm.fuel_used - before,
            ser(&mut vm)
        );
    }

    // unknown names are values, not traps
    println!(
        "sort(bogus) = {:?}",
        vm.call::<_, String>("sort", (c.clone(), "bogus")).unwrap()
    );

    println!("fuel used: {} of {:?}", vm.fuel_used, Some(5_000_000u64));
}
