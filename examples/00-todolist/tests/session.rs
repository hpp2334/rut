//! The example's gate: drive the rut library from the host side and
//! assert the full CRUD session — `cargo test --workspace` runs it.

use rut_vm::OpaqueRef;
use std::path::Path;

/// This example declares no url deps (no committed dist mirror
/// exists), so its offline closed-world depot is empty and the gate
/// cannot network by construction — no env, no set_var races.
fn warm(base: &Path) -> rut_native::MemDepot {
    let manifest_text = std::fs::read_to_string(base.join("rut.jsonc")).expect("rut.jsonc");
    let manifest = rut_driver::bundle::parse_manifest(&manifest_text).expect("parse rut.jsonc");
    assert!(
        manifest.deps.values().all(|d| d.get("url").is_none()),
        "{} has no url deps to prime (no committed dist mirror)",
        manifest.name.as_deref().unwrap_or("example")
    );
    rut_native::MemDepot::new()
}

fn load() -> rut_driver::Bundle {
    let base = Path::new(env!("CARGO_MANIFEST_DIR"));
    let depot = warm(base);
    let fs = rut_native::Disk::new();
    let key = base.to_string_lossy().into_owned();
    let packed = rut_driver::Packer::builder(&fs, &depot)
        .build()
        .pack(&key)
        .expect("pack the module dir");
    rut_driver::Bundle::parse(packed.bytes()).expect("load the module dir")
}

fn vm() -> (rut_vm::interp::Vm, OpaqueRef) {
    // the manifest lane: `rut.jsonc` carries the deps (none today — the
    // builtin `[T]` is the whole surface), the walk yields the pkgs —
    // then the chain (the core prelude auto-offers at `.compile()`)
    let loaded = load();
    let compiled = rut_driver::Session::builder()
        .bundle(loaded)
        .build()
        .compile()
        .expect("compile the module dir");
    assert!(compiled.graph.diags.is_empty());
    let limits = rut_vm::interp::Limits {
        fuel: Some(1_000_000),
        heap_limit_bytes: Some(4 * 1024 * 1024),
    };
    let mut vm = rut_vm::interp::Vm::new_from_compiled(compiled)
        .expect("compiled parts")
        .limits(limits)
        .build()
        .unwrap();
    let c: OpaqueRef = vm.call("create_container", ()).unwrap();
    (vm, c)
}

#[test]
fn crud_session() {
    let (mut vm, c) = vm();
    let list: u32 = vm.call("create", (c.clone(),)).unwrap();

    assert_eq!(
        vm.call::<_, i32>("add", (c.clone(), list, "write the RFC"))
            .unwrap(),
        1
    );
    assert_eq!(
        vm.call::<_, i32>("add", (c.clone(), list, "implement the VM"))
            .unwrap(),
        2
    );
    assert_eq!(
        vm.call::<_, i32>("add", (c.clone(), list, "ship the demo"))
            .unwrap(),
        3
    );
    assert_eq!(vm.call::<_, i32>("len", (c.clone(), list)).unwrap(), 3);

    assert!(vm
        .call::<_, bool>("set_done", (c.clone(), list, 2i32, true))
        .unwrap());
    assert_eq!(
        vm.call::<_, String>("title_of", (c.clone(), list, 2i32))
            .unwrap(),
        "implement the VM"
    );
    assert_eq!(
        vm.call::<_, String>("title_of", (c.clone(), list, 42i32))
            .unwrap(),
        ""
    );
    assert!(vm
        .call::<_, bool>("has_title", (c.clone(), list, 2i32))
        .unwrap());
    assert!(!vm
        .call::<_, bool>("has_title", (c.clone(), list, 42i32))
        .unwrap());

    assert!(vm
        .call::<_, bool>("remove", (c.clone(), list, 1i32))
        .unwrap());
    assert!(!vm
        .call::<_, bool>("remove", (c.clone(), list, 1i32))
        .unwrap());
    assert_eq!(vm.call::<_, i32>("len", (c.clone(), list)).unwrap(), 2);

    assert_eq!(
        vm.call::<_, String>("render", (c.clone(), list)).unwrap(),
        "TodoList[2]\n  #2 [x] implement the VM\n  #3 [ ] ship the demo"
    );

    // a second list in the same container is independent
    let h2: u32 = vm.call("create", (c.clone(),)).unwrap();
    assert_eq!(vm.call::<_, i32>("len", (c.clone(), h2)).unwrap(), 0);
    assert_eq!(vm.call::<_, i32>("len", (c.clone(), list)).unwrap(), 2);
}

#[test]
fn wrong_box_traps_cleanly() {
    let (mut vm, c) = vm();
    let _ = c;
    // passing a bool where the opaque container is expected is an
    // embedder mistake: a named trap, not a panic or silent zero
    let err = vm.call::<_, u32>("create", (false,)).unwrap_err();
    assert!(err.msg.contains("argument"), "{}", err.msg);
}
