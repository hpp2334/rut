//! The source-zip mount from BYTES: the driver's source walk over an
//! in-memory archive, no filesystem at load — a source root, its
//! embedded source groups, and a run through the same `Vm` path
//! `RutEngine::run` drives. No rut-wasm API is exercised here: the
//! test composes the driver's mount, the native pack (host-side — the
//! wasm lane cannot pack) and the vm's verify/run shapes, which is the
//! stack the wasm engine sits on.

use std::rc::Rc;

/// A tiny linkable world (root + one dep), packed as a source zip.
fn pack_world() -> Vec<u8> {
    let base = rut_testkit::Scratch::new("wasm-source-zip");
    let lib = base.join("lib");
    std::fs::create_dir_all(lib.join("src")).unwrap();
    std::fs::write(lib.join("rut.jsonc"), r#"{"name": "lib"}"#).unwrap();
    std::fs::write(
        lib.join("src/mod.rut"),
        "pub fn four() -> i64 { return 4; }\n",
    )
    .unwrap();
    let app = base.join("app");
    std::fs::create_dir_all(app.join("src")).unwrap();
    std::fs::write(
        app.join("rut.jsonc"),
        r#"{"name": "app", "deps": {"lib": {"path": "../lib"}}}"#,
    )
    .unwrap();
    std::fs::write(
        app.join("src/mod.rut"),
        "use lib::{ four };\nentry fn main() -> i64 { return four(); }\n",
    )
    .unwrap();
    let fs = rut_native::Disk::new();
    let depot = rut_native::MemDepot::new();
    rut_driver::Packer::builder(&fs, &depot)
        .build()
        .pack(&app.to_string_lossy())
        .expect("pack")
        .bytes()
        .to_vec()
}

#[test]
fn source_zip_mounts_from_bytes_and_runs() {
    let bytes = pack_world();
    // the mount: bytes in, no fs — the source tree stages once, the
    // program's reads answer what mounted
    let bundle = rut_driver::Bundle::parse(&bytes).expect("load");
    assert_eq!(bundle.root(), "app");
    // the root and its dep mounted as SOURCE bodies — the packed source
    // is the body. The dep group mounts under its content identity, so
    // the lookup goes by the bare name half
    let app = bundle
        .pkgs()
        .iter()
        .find(|p| p.name() == "app")
        .expect("the root mounted");
    assert!(
        app.src().contains("entry fn main"),
        "source bodies, not binaries"
    );
    let lib = bundle
        .pkgs()
        .iter()
        .find(|p| rut_driver::bundle::parse_identity(p.name()).map(|(n, _)| n) == Some("lib"))
        .expect("the lib group mounted");
    assert!(lib.src().contains("fn four"), "source bodies, not binaries");
    // the ordinary pipeline takes over: compose the program and compile
    let mut program = rut_driver::Bundle::builder();
    for p in bundle.pkgs() {
        program = program.pkg(p.clone());
    }
    program = program.pkg(
        rut_native::tree_pkg("strbuild_host").expect("the toolchain tree's rut/strbuild_host"),
    );
    let g = rut_driver::Session::builder()
        .bundle(program.build())
        .entrypoint(bundle.root())
        .build()
        .compile()
        .expect("compile the walk");
    assert!(g.graph.diags.is_empty(), "{:?}", g.graph.diags);
    let flat = rut_core::link::flatten(g.graph.program.expect("linked program"));
    rut_vm::verify::verify(&flat).expect("verify");
    let limits = rut_vm::interp::Limits {
        fuel: Some(1_000_000),
        heap_limit_bytes: Some(4 * 1024 * 1024),
        interrupt_every: 1024,
    };
    let mut vm = rut_vm::interp::Vm::builder()
        .program(Rc::new(flat))
        .limits(limits)
        .hosts(rut_vm::interp::HostRegistry::new())
        .build()
        .expect("vm");
    assert_eq!(vm.call::<_, i64>("main", ()).expect("run"), 4);
}
