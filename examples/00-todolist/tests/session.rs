//! The example's gate: drive the rut library from the host side and
//! assert the full CRUD session — `cargo test --workspace` runs it.

use rut_driver::Depot;
use rut_vm::OpaqueRef;
use std::path::Path;

/// dist/std-v23 plays the depot: the PINNED artifacts (the published
/// std-v23 bytes the manifest rows name) prime a closed-world
/// [`rut_native::MemDepot`] (the dep is data — the artifact bytes and
/// their extracted tree; the sha derives at the put), so this gate
/// cannot network by construction — no env, no set_var races.
/// The walk over the primed depot is the same embedder shape
/// src/main.rs spells, with the closed world swapped in.
fn warm(base: &Path) -> rut_native::MemDepot {
    let manifest_text = std::fs::read_to_string(base.join("rut.jsonc")).expect("rut.jsonc");
    let manifest = rut_driver::bundle::parse_manifest(&manifest_text).expect("parse rut.jsonc");
    let dist = base.join("../../dist/std-v23");
    let mut depot = rut_native::MemDepot::new();
    for (spec, desc) in &manifest.deps {
        let Some(url) = desc.get("url") else { continue };
        let artifact = url.rsplit('/').next().unwrap_or_default();
        let bytes = std::fs::read(dist.join(artifact))
            .unwrap_or_else(|e| panic!("the committed artifact is the depot — {artifact}: {e}"));
        let tree = tree_of(url, &bytes);
        depot
            .put(spec, url, &bytes, &tree)
            .expect("prime the depot");
    }
    depot
}

/// The staged tree a dep artifact rides: a source zip's entries via
/// the driver's pure reader, a bundle's entries via the container
/// parse — laid verbatim.
fn tree_of(url: &str, bytes: &[u8]) -> Vec<(String, Vec<u8>)> {
    match rut_native::cache_ext(url) {
        ".zip" => rut_driver::bundle::read_srczip(bytes).expect("unzip the source zip"),
        _ => rut_driver::bundle::Bundle::parse(bytes)
            .expect("parse the bundle")
            .entries()
            .to_vec(),
    }
}

fn load() -> rut_driver::Walk {
    let base = Path::new(env!("CARGO_MANIFEST_DIR"));
    let depot = warm(base);
    let fs = rut_native::Disk::new();
    let key = base.to_string_lossy().into_owned();
    let lock = rut_driver::pack::read_lock(&fs, &key).expect("read rut.lock");
    let mut world = rut_driver::pack::World::new(&depot);
    let root =
        rut_driver::pack::walk_dir(&mut world, &fs, &key, &lock).expect("load the module dir");
    world.into_loaded(root)
}

fn vm() -> (rut_vm::interp::Vm, OpaqueRef) {
    // the manifest lane: `rut.jsonc` carries the deps (pouch rides its
    // CDN bundle, pinned), the walk yields the pkgs — then the chain
    // (the core prelude auto-offers at `.compile()`)
    let loaded = load();
    let compiled = loaded
        .pkgs
        .iter()
        .fold(rut_driver::RutRun::new(), |r, p| r.mount(p.clone()))
        .entrypoint(&loaded.root)
        .compile()
        .expect("compile the module dir");
    assert!(compiled.graph.diags.is_empty());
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
    let c: OpaqueRef = vm.call("createContainer", ()).unwrap();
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
