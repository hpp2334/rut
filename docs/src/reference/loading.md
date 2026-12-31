# Loading and the embed loop

Loading composes a finished program and compiles it to one guest core wasm
module plus metadata; it **executes nothing**. The host owns time, I/O,
and lifetime: the guest never reads the filesystem or a clock on its own,
and the host decides when (and whether) any rut code runs.

## From path to engine

```sh
rut run app/            # a directory with rut.jsonc
rut run app/app.zip     # its packed source zip
```

Turning a path into a booted engine is the walk (`rut-native`) feeding
the run chain (`rut-driver`) feeding the engine builder (`rut-wasmtime`
or `rut-wasmi`) — four steps:

| step | what happens |
|---|---|
| 1. the walk | A **directory is one package**: its `rut.jsonc` names the package (`name`), its body is the file tree under `src/` reached from the barrel `src/index.rut`, and its `deps`/`dev-deps` ride the manifest ([Project structure and rut.jsonc](project-structure.md)). Manifest/lock JSONC is parsed by the one located grammar (`path:line:col`, duplicate keys refused). A package that declares `host function` rows declares either its package-local external provider artifacts under `host/<channel>/…` (a portable WASI 0.3 component under `host/wasi/wasm32-wasip3/…`, a browser core module under `host/web-wasm/…`, or a trusted native library under `host/native/<triple>/…` — committed files built with the plain cargo recipe, [providers](providers.md#building-provider-artifacts-with-cargo)) or the declaration-only `{ "kind": "rust", "abi": 1 }` row (no artifact file/bytes; manifest bytes still ride `Spec`; pack/publish/install keep the declaration; no `provider.lock.json` entry and nothing to build). The walk packs the whole closure: `rut_driver::Packer::builder(&fs, &depot).build().pack(&root)` stages one package graph (a rooted `Key`) — rooted key identity, cycles refused (`path dependency cycle: ...`), plain-path name conflicts refused (`package name conflict: ...`), content-addressed identity dirs and url/registry rows coexisting by identity, name-mismatch an error — with the root's `rut.lock` as the pin law (absent is empty; unreadable/directory/dangling/non-UTF-8/parse errors refuse loudly; `pkg` must equal the manifest dep key, one url one package name), gating every url/registry dep against that lock (an unpinned url refuses, naming `rut install`) and verifying the fetched bytes against the pin at the depot door, staging the root's `[dev-deps]` with it ([Dependency kinds](dependency-kinds.md)). Source diagnostics precede the tree gates (parse → doubled module spellings → own-package specifiers/import cycles → reachability), rendered with `path:line:col` ([source zip](source-zip.md)). A url dep is a SOURCE zip — unzipped (CRC verified in-read, DEFLATE accepted, zip64 refused), mounted as the store's extracted tree (`<deps>/<name>@<sha16>/unpack/`) as an ordinary directory package. The pack never follows a packed artifact's own url rows. The yield is `Packed` (bytes); `rut_driver::Bundle::parse(&bytes)` answers the program value — or the one-call helper `rut_native::dir_pkgs(dir)`. `Bundle::parse` reads the source-zip entries and `bundle::load` turns them into parsed package model rows — one `Doc` per module parsed once into the package `Interner` (`PackageData`), with the package model owning the parsed `Manifest`, `Version`/`VersionRequest` values, identity strings/keys and provider declarations; nothing compiles and the compiler parses neither source nor manifest metadata. |
| 2. the program value | The world mounts as ONE value: `Session::builder().bundle(program)` consumes the frozen bundle into the run (mount order root first; the bundle's root package names the entrypoint). The `run` module owns only the compose/compile chain (`Session`, `SessionBuilder`, `CompiledRun`, `Diag`, `RunError`). `builtin` is mounted into every compile (the engine package, reserved against user packages); the closure check refuses an `import` name nothing offered resolves — and a head that IS mounted but undeclared by its consumer is the dedicated D5 diagnostic (nameability is declaration-scoped: `deps` ∪ root `dev-deps` ∪ `builtin`; [Dependency kinds](dependency-kinds.md)). |
| 3. compile | `.compile()` calls `Compiler::compile(&packages, &root)` once over the parsed package models through the static-dispatch `PackageInput` trait: the package model owns the `Doc::parse` call and package `Interner`; the compiler borrows the docs/names, gates every package's parse panel and import heads, compiles each package in topological order (declarations, typed IR, templates, bodies), link, and emit the structured core-wasm module plus `Emitted` metadata (module bytes, `static_end`, `table_size`, `offers`, `host_demands`). Host rows are single-body leaf rows: one `BodyKey::Node { node, type_args: [] }` with `type_params = generics.len()` regardless of generics, `Linkage::Host` binding ahead of genericity in named and namespace paths, and call-site type arguments as leading `u32` operands; cross-package generic sync/async host calls compile and bind. An unresolved body link failure is a source-spanned diagnostic naming the target package/declaration, never an unspanned internal tag. The driver folds package-keyed diagnostics, AST JSON, structured dump, external provider records, and rust declaration targets into `CompiledRun`. A package with an unclean parse panel never enters a compile. Cyclic imports/packages are compile diagnostics, never runtime events. |
| 4. bind and boot | `CompiledRun::provider_targets()` exposes external artifact targets (`{package_name, package_hash, kind, target, artifact_path, artifact_sha256}`) for policy authoring; `CompiledRun::rust_provider_targets()` exposes `RustProviderTarget { package_name, package_hash, row_count }` per `kind: "rust"` declaration. `CompiledRun::into_engine_input()` converts the artifact + exact-`Spec` provider records (+ artifact bytes/sha256) and rust declarations (no bytes, `rust_declarations`) into the neutral `EngineInput`. `Engine::builder(input)` validates runtime/guest modules and provider artifacts through `rut-wasmcheck` (the component provider validator for `wasi` components; the core-module validator for `web-wasm`), instantiates runtime → guest into one Memory + funcref Table, writes `__fuel`/`__fuel_used`, calls `rut_runtime_init(static_end, heap_limit)`, selects/binds external providers by exact `Spec` and policy (descriptor rows ↔ demands one-for-one, reporting every missing/extra row with locator/hash and never a count-only error; component WIT imports declared+granted), joins the native builder's explicit `rust_provider`/`rust_provider_for` registrations to `rust_declarations` with the same exact-`Spec` one-for-one row/shape/async check (wrong-Spec registrations name the declared Spec(s) vs injection refused only for undeclared names/Specs), and is ready to run. `rut-wasmi` has no rust registration API: browser boot ignores rust declarations, uses a declared `web-wasm` row in a mixed package, and fails loudly missing `web-wasm` when demands are covered only by rust. `rut run` has no registration door and fails boot on a rust-declared demand with the missing-registration error. |

## Diagnostics and `CompiledRun`

`CompiledRun` is the compile's read face:

| door | meaning |
|---|---|
| `diags() -> &[Diag]` | package-keyed diagnostics; `Diag { file, start, end, kind, msg }` |
| `render_diags() -> String` | caret-rendered diagnostics against the driver's own loaded source map (built from the package model's labels and docs) — nothing for the caller to supply |
| `ast_json() -> Option<&str>` | root package flattened tagged AST JSON (`None` when root has >1 module or compile refused) |
| `dump() -> &str` | structured wasm/text summary: functions/imports/exports/offers/demands/table/static sizes (never an instruction listing) |
| `provider_targets() -> &[ProviderTarget]` | `{package_name, package_hash, kind, target, artifact_path, artifact_sha256}` per declared external artifact target (`wasi` 0.3 component / `native` / `web-wasm`; a rust declaration has no row here) |
| `rust_provider_targets() -> &[RustProviderTarget]` | `{package_name, package_hash, row_count}` per declared `kind: "rust"` declaration for exact-`Spec` native registration |
| `emitted() -> Option<&Emitted>` | the compiler artifact (`offers`/`host_demands` included) when the compile succeeded |
| `into_engine_input() -> Result<EngineInput, RunError>` | convert to the neutral engine input |

Compile diagnostics are NOT `RunError`s: they ride inside `CompiledRun` —
check `compiled.diags().is_empty()` before `into_engine_input()`.
`RunError` covers shape/compose failures only (bad archive/name, missing
entrypoint, provider manifest/file mismatch, `builtin` reserved-name
refusal).

## What the host can call

Callable names are exactly the program's **`offer function`s** (`Emitted.
offers`, each with a unique linker-assigned wasm export symbol). Their
signatures were checked against the host-crossing rule at compile time —
primitives, `str`, `bytes`, `opaque`, `[T]`/`map<K, V>` over crossing
elements (with admitted map keys), `?T` over a crossing type, and
crossing tuples — so a bad surface can never surprise the embedder at
call time. `str`/`bytes`/`[T]`/`map<K, V>` reach the host as shared
`Rut*Handle` snapshots. An `offer function -> (?T, err)` crosses to the
host as a tuple `(value, err)` with `err` a `RutStrHandle`.

Use paths never execute anything: importing a package mounts its
surface; only the host's calls run code.

## The embedder surface

| call | purpose |
|---|---|
| `rut_driver::Packer::builder(&fs, &depot)..build()..pack(&root)` / `rut_native::dir_pkgs(dir)` | the walk: a directory's whole closure packed over the two seams, the program value parsed back |
| `rut_driver::Bundle::parse(&bytes)` | decode a packed source zip into a reusable program handle |
| `rut_driver::Session::builder().bundle(program).build().compile()` | the run chain: composes, compiles, validates; answers `CompiledRun` or `RunError` |
| `compiled.into_engine_input()` | maps `Emitted` + provider records into `EngineInput` (offers, demands with `Spec::hash()`, external provider records with sha256/bytes, rust declarations with no bytes) |
| `rut_host::ProviderPolicy` | `new()` catalog-v2 defaults (wasi `cli`/`clocks`/`random`/`http`; `filesystem` requires `preopen`/grant; `sockets` requires an explicit `grant_wasi_capability`; native denied; browser console+fetch), `allow_native`, `preopen`, `grant_wasi_capability`, `set_browser_grants`; no allowlist/sha applies to `kind: "rust"` (explicit registration is authorization) |
| `rut_wasmtime::Engine::builder(input).provider_policy(p).limits(l).rust_provider(provider).build()` | native boot (wasmtime JIT + WASI 0.3 component providers via `wasmtime-wasi` p3 + `wasmtime-wasi-http` p3); `.rust_provider_for(package_hash, provider)` selects one exact `Spec` when names collide; `rut_wasmi::Engine::builder(input)…capability_host(h).build()` is the browser-side builder with no rust registration API |
| `rut_host::rust::RustProvider` | in-process Rust row builder (`sync_row`/`sync_generic`/`async_row`/`async_generic`), `RustFuture`/`RustPoll`, `HostShape`; native-only registration |
| `HostEngine::call_offer_value` / `call_offer::<A, R>` | sync call of an offer through its adapter packet |
| `HostEngine::drive(wait)` | the driving protocol — `Idle`, `Blocked { next_deadline }`, or `Unwakeable` |
| `HostEngine::pending()`, `next_deadline()` | unfinished tasks/timers/host futures and earliest timer |
| `HostEngine::set_now`, `clock_mode` | virtual/real clock control |
| `HostEngine::set_fuel`, `fuel_used`, `heap_used` | budgets and telemetry ([Resource limits and fuel](resource-limits.md)) |
| `HostEngine::take_output_lines`, `cancel_all`, `reset` | line capture; graceful cancel under `cancel_fuel`; ordered teardown |

Errors are values (`Result`), bugs are traps, and the host is always in
charge of time, I/O, and lifetime.

## The frame loop

An embedder that owns an event loop (a GUI, a game frame, a web page)
drives a turn per tick rather than one long `Wait::Block`:

```rust
fn on_vsync(&mut self) {
    self.process_host_events();                 // input, network, ...
    self.rut.set_now(self.now_ms());            // virtual clock mode
    let _ = self.rut.drive(rut_host::Wait::NonBlock)?;
    if let Some(d) = self.rut.next_deadline() { // earliest armed sleep
        self.schedule_wake(d);                  // then re-enter later
    }
    for line in self.rut.take_output_lines() {
        self.log(line);
    }
    self.render_frame();
}
```

`pending()` is the idle test — zero means the program has nothing runnable.
A host that does NOT own an event loop does not hand-drive: the engine's
`drive(Wait::Block)` is the whole loop, idle or trap, waiting only on
real wake sources. `DriveOutcome::Unwakeable` means pending work has no
wake source; the top-level driver turns it into a terminal
`UnwakeablePending` trap + ordered reset instead of hanging.

## The soft-fail law (the err channel)

An `offer function -> (?T, err)` never produces `Err`. The pair decodes as
`Ok` — **with data in the pair**: a non-empty `err` string means the turn
failed softly; an empty `err` means success (nil value = "not found").
`Err(Trap)` remains exclusively the trapped turn: a bug, wiring drift,
exhausted fuel — the loud channel.

The law for host event loops (**the pump pattern**): per queued event,
call the turn's offer function, then —

- **`Ok`**: decode the pair. A non-empty err is *reported* and the loop
  **keeps draining**; a returned err must never poison the container or
  kill the drain — it is data the host acts on.
- **`Err`**: the pump aborts **loud** — a trapped turn is a bug, not
  data. On a terminal trap the engine has already performed its ordered
  hard reset, so a fresh call starts clean; a catchable fault leaves the
  session intact.

On the browser wire envelope, `"err"` sits beside `"trap"`: a soft-fail
run reads `{"trap": null, "err": "…"}`, a success `"err": null`, and a
panic/trap sets `trap` with `"err": null`. `trap` never fills `err`.
Fuel and heap reporting are unchanged by this.

## Parse-time robustness

The same embeddability pillar holds at the other end of the pipeline: the
[frontend](frontend.md) is stack-bounded with explicit nesting budgets —
malformed or hostile module source yields diagnostics, never a host stack
overflow, and a module with diagnostics never reaches emission.
