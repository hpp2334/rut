//! The example's gate: drive the rut library from the host side and
//! assert the full CRUD session — `cargo test --workspace` runs it.

use rut_host::{HostEngine, Limits, ProviderPolicy, RutStringHandle};
use std::path::Path;

/// This example declares no url deps (no committed dist mirror
/// exists), so its offline closed-world depot is empty and the gate
/// cannot network by construction — no env, no set_var races.
fn warm(base: &Path) -> rut_native::MemDepot {
    let manifest_text = std::fs::read_to_string(base.join("rut.jsonc")).expect("rut.jsonc");
    let manifest = rut_driver::parse_manifest(&manifest_text).expect("parse rut.jsonc");
    assert!(
        manifest.deps.values().all(|d| d.url().is_none()),
        "{} has no url deps to prime (no committed dist mirror)",
        manifest.name.as_deref().unwrap_or("example")
    );
    rut_native::MemDepot::new()
}

fn load() -> rut_driver::Bundle {
    let base = Path::new(env!("CARGO_MANIFEST_DIR"));
    let depot = warm(base);
    let fs = rut_native::Disk::new();
    let root = rut_native::resolve_cwd(base).expect("resolve the module dir");
    let packed = rut_driver::Packer::builder(&fs, &depot)
        .build()
        .pack(&root)
        .expect("pack the module dir");
    rut_driver::Bundle::parse(packed.bytes()).expect("load the module dir")
}

fn engine() -> rut_wasmtime::Engine {
    let loaded = load();
    let compiled = rut_driver::Session::builder()
        .bundle(loaded)
        .build()
        .compile()
        .expect("compile the module dir");
    assert!(compiled.diags().is_empty());
    let limits = Limits {
        fuel: 1_000_000,
        cancel_fuel: 1_000_000,
        heap_limit_bytes: Some(4 * 1024 * 1024),
    };
    rut_wasmtime::Engine::builder(compiled.into_engine_input().expect("input"))
        .provider_policy(ProviderPolicy::new())
        .limits(limits)
        .build()
        .unwrap()
}

#[test]
fn demo_session_renders_the_todo_list() {
    let mut engine = engine();
    let rendered: RutStringHandle = engine.call_offer("demo", ()).unwrap();
    assert_eq!(
        rendered.as_str(),
        "TodoList[2]\n  #2 [x] implement the VM\n  #3 [ ] ship the demo"
    );
}

#[test]
fn wrong_argument_shape_traps_cleanly() {
    let mut engine = engine();
    let err = engine
        .call_offer::<_, RutStringHandle>("demo", (false,))
        .unwrap_err();
    assert!(!err.message.is_empty(), "{}", err.message);
}
