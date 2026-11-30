//! 00-todolist — a Rust app embedding rut.
//!
//! `mod.rut` is the application: a todo-list library with full CRUD.
//! This file is the embedder: compile, verify, then drive the library
//! through its `entry fn` surface — the host owns the session, holds the
//! opaque container and the list handles, and every call crosses with
//! plain values only.

use std::path::Path;

/// The embedder's ENTIRE load half — the walk door over the two seams.
/// The project is this directory; the deps ride the DEPOT — the
/// conventional embedder depot, `FileDepot::at(&fs, &rut_home())`
/// (install-first: `rut install` in this directory fills it; a miss is
/// the walk's loud install recipe, never a network call).
///
/// NOTE (the packer switch): this lane keeps the mount-only walk ON
/// PURPOSE. The Packer spelling (`Packer::pack` → `Bundle::parse` →
/// `Session::builder()..compile()`) compiles this app clean but its
/// packed archive FAILS the embedder's own verify
/// (`arrnew repr does not match the element type` in the app's
/// `with_capacity` instantiation) — proven byte-identical at the
/// pre-Packer HEAD, a bundle-flow bug, not this lane's. The sibling
/// examples (01/02/03/06) already ride the Packer; this one switches
/// with the fix.
fn load(base: &Path) -> Result<rut_driver::Bundle, rut_driver::RunError> {
    let fs = rut_native::Disk::new();
    let key = base.to_string_lossy().into_owned();
    let mut depot_fs = rut_native::Disk::new();
    let depot = rut_driver::FileDepot::at(&mut depot_fs, &rut_native::rut_home());
    let packed = rut_driver::Packer::builder(&fs, &depot)
        .mode(rut_driver::PackMode::Source)
        .build()
        .pack(&key)
        .map_err(|e| rut_driver::RunError::law(e.to_string()))?;
    rut_driver::Bundle::parse_srczip(packed.bytes())
}

fn main() {
    // the manifest lane: this dir's `rut.jsonc` carries the deps, the
    // walk runs its passes and yields the pkgs — then the chain (the
    // core prelude auto-offers at `.compile()`; `pouch` rode the
    // manifest — a third-party pkg the app declares, which the driver
    // does not know by name), verify, drive
    let program =
        load(std::path::Path::new(env!("CARGO_MANIFEST_DIR"))).expect("load the module dir");
    let root = program.root().to_string();
    let compiled = rut_driver::Session::builder()
        .bundle(program)
        .entrypoint(&root)
        .build()
        .compile()
        .expect("compile the module dir");
    assert!(
        compiled.graph.diags.is_empty(),
        "{}",
        compiled
            .graph
            .diags
            .iter()
            .map(|d| d.msg.clone())
            .collect::<Vec<_>>()
            .join("; ")
    );
    rut_vm::verify::verify(compiled.graph.program.as_ref().expect("no binary emitted")).unwrap();
    let limits = rut_vm::interp::Limits {
        fuel: Some(1_000_000),
        heap_limit_bytes: Some(4 * 1024 * 1024),
        interrupt_every: 1024,
    };
    let mut vm = rut_vm::interp::Vm::builder()
        .compiled(compiled)
        .limits(limits)
        .build()
        .unwrap();

    // the session: container in, handles out, values back — typed
    let c: rut_vm::OpaqueRef = vm.call("createContainer", ()).unwrap();
    let list: u32 = vm.call("create", (c.clone(),)).unwrap();

    let mut add =
        |title: &str| -> i32 { vm.call::<_, i32>("add", (c.clone(), list, title)).unwrap() };
    let rfc = add("write the RFC");
    let vmf = add("implement the VM");
    let demo = add("ship the demo");
    println!("added: #{rfc}, #{vmf}, #{demo}");

    vm.call::<_, bool>("set_done", (c.clone(), list, vmf, true))
        .unwrap();
    println!("set_done(#{vmf}, true)");

    println!(
        "title_of(#{vmf}) = {:?}",
        vm.call::<_, String>("title_of", (c.clone(), list, vmf))
            .unwrap()
    );
    println!(
        "title_of(42) = {:?}",
        vm.call::<_, String>("title_of", (c.clone(), list, 42))
            .unwrap()
    );

    println!(
        "remove(#{rfc}) = {:?}",
        vm.call::<_, bool>("remove", (c.clone(), list, rfc))
            .unwrap()
    );
    println!(
        "remove(#{rfc}) again = {:?}",
        vm.call::<_, bool>("remove", (c.clone(), list, rfc))
            .unwrap()
    );

    let text: String = vm.call("render", (c.clone(), list)).unwrap();
    println!("{text}");

    // a second list in the same container — handles are independent
    let other: u32 = vm.call("create", (c.clone(),)).unwrap();
    let n: i32 = vm.call("len", (c.clone(), other)).unwrap();
    println!("second list #{other}: {n} todos");

    println!("fuel used: {} of {:?}", vm.fuel_used, Some(1_000_000u64));
}
