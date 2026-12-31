//! The example's gate: the real `kind: "rust"` package compiles with no
//! artifact file and runs through the native wasmtime engine with one
//! explicit in-process `RustProvider` registration.

use std::sync::{Arc, Mutex};

use rust_embed_host::{compile, limits, provider, Sink};
use rut_host::{HostEngine, RutStringHandle, Wait};

#[test]
fn rust_provider_example_compiles_and_runs_sync_async_and_opaque() {
    let compiled = compile().expect("compile example project");
    assert!(
        compiled.provider_targets().is_empty(),
        "a rust declaration has no artifact ProviderTarget row"
    );
    let targets = compiled.rust_provider_targets().to_vec();
    assert_eq!(targets.len(), 1);
    assert_eq!(targets[0].package_name, "rust_host");
    assert_eq!(targets[0].row_count, 4);
    let hash = targets[0].package_hash;
    let input = compiled.into_engine_input().expect("engine input");
    assert!(
        input.providers.is_empty(),
        "a rust declaration carries no artifact bytes"
    );
    assert_eq!(input.rust_declarations.len(), 1);
    assert_eq!(input.rust_declarations[0].package_name, "rust_host");
    assert_eq!(input.rust_declarations[0].package_hash, hash);

    let sink: Sink = Arc::new(Mutex::new(Vec::new()));
    let mut engine = rut_wasmtime::Engine::builder(input)
        .limits(limits())
        .rust_provider(provider(Some(sink.clone())))
        .build()
        .expect("build native engine");

    assert_eq!(engine.call_offer::<_, i32>("add_one", (41,)).unwrap(), 42);
    assert_eq!(
        engine.call_offer::<_, i32>("box_roundtrip", (9,)).unwrap(),
        9,
        "opaque box_new/box_get round-trips through the shared opaque table"
    );
    engine
        .call_offer::<_, ()>("boot", (RutStringHandle::from("demo"),))
        .expect("boot async load job");
    for _ in 0..100 {
        let _ = engine.drive(Wait::NonBlock).expect("drive");
        if engine.pending() == 0 {
            break;
        }
    }
    assert_eq!(engine.pending(), 0, "the async rust row settled");
    assert_eq!(
        *sink.lock().unwrap(),
        vec!["loaded:demo".to_string()],
        "the async row's Ready answer reached the guest and the sink once"
    );
}

#[test]
fn missing_rust_registration_fails_boot_loudly() {
    let compiled = compile().expect("compile example project");
    let input = compiled.into_engine_input().expect("engine input");
    let err = rut_wasmtime::Engine::builder(input)
        .limits(limits())
        .build()
        .err()
        .expect("missing rust registration must fail boot");
    assert!(
        err.message.contains("missing rust provider registration"),
        "{}",
        err.message
    );
    assert!(err.message.contains("rust_host"), "{}", err.message);
}
