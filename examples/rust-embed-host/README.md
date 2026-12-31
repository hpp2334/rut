# rust-embed-host — a Rust binary supplying a package's host rows

`src/index.rut` is the rut program; `rust_host/` is a local dependency
package whose manifest declares its host provider with the exact closed
in-process row `{ "kind": "rust", "abi": 1 }` (no target, artifact, or
imports, and no artifact file under `host/`). The Rust binary in
`src/lib.rs` supplies the package's `ping`, async `load`, and opaque
`box_new`/`box_get` rows as a value built from
`rut_host::rust::RustProvider`.

The embedding path is the normal one: pack and parse this directory into
a `Bundle`, compile it through `Session`, enumerate
`CompiledRun::rust_provider_targets()` for the exact package `Spec` hash,
turn the compiled program into `EngineInput`, and register the provider on
the native engine builder:

```rust
let compiled = Session::builder().bundle(load_project()?).build().compile()?;
let targets = compiled.rust_provider_targets().to_vec();
let input = compiled.into_engine_input()?;
let engine = rut_wasmtime::Engine::builder(input)
    .rust_provider_for(targets[0].package_hash, provider(None))
    .build()?;
```

No provider artifact is built, locked, or loaded, and the engine never
falls back to wasi/native when the Rust registration is missing.

```
cargo run -p rust-embed-host
cargo test -p rust-embed-host
```
