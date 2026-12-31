//! rust-embed-host — compile the rut project, register the `kind: "rust"`
//! provider rows in-process on the native engine, and exercise the offers.

use rust_embed_host::{compile, limits, provider, Sink};
use rut_host::{HostEngine, RutStringHandle, Wait};

fn fail(what: &str, detail: impl std::fmt::Display) -> ! {
    eprintln!("rust-embed-host: {what}: {detail}");
    std::process::exit(1);
}

fn main() {
    let compiled = compile().unwrap_or_else(|e| fail("compile", e));
    let targets = compiled.rust_provider_targets().to_vec();
    if targets.is_empty() {
        fail("boot", "no manifest kind:\"rust\" provider targets");
    }
    let input = compiled
        .into_engine_input()
        .unwrap_or_else(|e| fail("input", e));
    let sink: Sink = Default::default();
    let mut builder = rut_wasmtime::Engine::builder(input).limits(limits());
    for target in &targets {
        if target.package_name == "rust_host" {
            println!(
                "rust host required: {} {:016x} ({} rows)",
                target.package_name, target.package_hash, target.row_count
            );
            builder = builder.rust_provider_for(target.package_hash, provider(Some(sink.clone())));
        }
    }
    let mut engine = builder.build().unwrap_or_else(|t| fail("boot", t.message));
    let added: i32 = engine
        .call_offer("add_one", (41,))
        .unwrap_or_else(|t| fail("add_one", t.message));
    let boxed: i32 = engine
        .call_offer("box_roundtrip", (7,))
        .unwrap_or_else(|t| fail("box_roundtrip", t.message));
    engine
        .call_offer::<_, ()>("boot", (RutStringHandle::from("example"),))
        .unwrap_or_else(|t| fail("boot", t.message));
    for _ in 0..100 {
        let _ = engine.drive(Wait::NonBlock);
        if engine.pending() == 0 {
            break;
        }
    }
    if engine.pending() != 0 {
        fail("drive", "async rust host job did not settle");
    }
    println!("add_one(41) = {added}");
    println!("box_roundtrip(7) = {boxed}");
    for doc in sink.lock().expect("sink lock").iter() {
        println!("loaded = {doc}");
    }
}
