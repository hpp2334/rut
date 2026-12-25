//! The source-zip mount from BYTES: the driver's source walk over an
//! in-memory archive, no filesystem at load — a source root, its
//! embedded source groups, and a run through the same `Vm` path
//! `RutEngine::run` drives. No rut-wasm API is exercised here: the
//! test composes the driver's mount, the native pack (host-side — the
//! wasm lane cannot pack) and the vm's verify/run shapes, which is the
//! stack the wasm engine sits on.

use std::rc::Rc;

use rut_compiler::Spec;

/// A tiny linkable world (root + one dep), packed as a source zip.
fn pack_world() -> Vec<u8> {
    let base = rut_testkit::Scratch::new("wasm-source-zip");
    let lib = base.join("lib");
    std::fs::create_dir_all(lib.join("src")).unwrap();
    std::fs::write(lib.join("rut.jsonc"), r#"{"name": "lib"}"#).unwrap();
    std::fs::write(
        lib.join("src/index.rut"),
        "export function four() -> i64 { return 4; }\n",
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
        app.join("src/index.rut"),
        "import { four } from \"lib\";\noffer function main() -> i64 { return four(); }\n",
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
    assert_eq!(bundle.root_spec().map(Spec::pkg), Some("app"));
    // the root and its dep mounted as SOURCE bodies — the packed source
    // is the body. The embedded group mounts under its ROW KEY (the
    // declaring manifest's `deps` spelling), so the lookup goes by name
    let app = bundle
        .pkgs()
        .iter()
        .find(|p| p.name() == "app")
        .expect("the root mounted");
    assert!(
        app.src().contains("offer function main"),
        "source bodies, not binaries"
    );
    let lib = bundle
        .pkgs()
        .iter()
        .find(|p| p.name() == "lib")
        .expect("the lib group mounted");
    assert!(
        lib.src().contains("function four"),
        "source bodies, not binaries"
    );
    // the ordinary pipeline takes over: compose the program and compile
    let mut program = rut_driver::Bundle::builder()
        .root(bundle.root_spec().expect("a parsed archive names its root"));
    for p in bundle.pkgs() {
        program = program.pkg(p.clone());
    }
    program =
        program.pkg(rut_native::tree_pkg("strbuild").expect("the toolchain tree's rut/strbuild"));
    let g = rut_driver::Session::builder()
        .bundle(program.build())
        .build()
        .compile()
        .expect("compile the walk");
    assert!(g.graph.diags.is_empty(), "{:?}", g.graph.diags);
    let prog = g.graph.program.expect("linked program");
    let limits = rut_vm::interp::Limits {
        fuel: Some(1_000_000),
        heap_limit_bytes: Some(4 * 1024 * 1024),
    };
    let mut vm = rut_vm::interp::Vm::builder()
        .program(Rc::new(prog))
        .limits(limits)
        .hosts(rut_vm::interp::HostRegistry::new())
        .build()
        .expect("vm");
    assert_eq!(vm.call::<_, i64>("main", ()).expect("run"), 4);
}
