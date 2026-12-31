# Embedding and native modules

The host is a Rust program. It composes or unpacks the program's source
packages, compiles them to **one guest core-wasm module plus metadata**,
converts that into the engine-neutral **`EngineInput`**, builds an engine
(wasmtime natively) under a provider policy and limits, and drives rut
offer functions. One value flows end to end: **`Bundle` → `Session` →
`CompiledRun` → `EngineInput` → `Engine`**. Compiling and type-checking rut
code never requires any Rust: host rows are declared in rut source
([host functions](host-fns.md)), implemented either by package-local
provider artifacts ([providers](providers.md)) or in-process by a
`rut_host::rust::RustProvider` registered on the native engine builder.
The host loader proves every compiled host demand has a matching,
shape-equal provider row (or exact-`Spec` Rust registration) before the
first instruction runs.

There is no load-time execution: composing and compiling check and build
the whole program; the host runs offer functions explicitly.

## Getting the crates

The engine ships as **git dependencies** — the crates are not on
crates.io. Name the repository once per crate, every crate on the
**same** `rev` (cargo then resolves them to one checkout):

```toml
[dependencies]
rut-driver   = { git = "https://github.com/hpp2334/rut.git", rev = "<commit-hash>" }
rut-native   = { git = "https://github.com/hpp2334/rut.git", rev = "<commit-hash>" }
rut-host     = { git = "https://github.com/hpp2334/rut.git", rev = "<commit-hash>" }
rut-wasmtime = { git = "https://github.com/hpp2334/rut.git", rev = "<commit-hash>" }
rut-ast      = { git = "https://github.com/hpp2334/rut.git", rev = "<commit-hash>" }
# only when authoring external artifact provider crates:
# rut-provider = { git = "https://github.com/hpp2334/rut.git", rev = "<commit-hash>" }
```

`rut-driver` is the pure load/compile chain; `rut-native` is the
filesystem/wire half (packer seam, depot, `pack_dir`/`embed_zip`,
`dir_pkgs`); `rut-host` owns the boundary records, provider driver,
policy, `HostEngine` trait, and the `rut_host::rust` in-process provider
API (`RustProvider`/`RustFuture`/`HostShape`/`HostOpaque` payloads and the
`RutStrHandle`/`RutBytesHandle`/`RutArrayHandle`/`RutMapHandle` shared
handles);
`rut-wasmtime` is the native engine; `rut-ast`/`rut-provider` are needed
only for frontend/external-provider-authoring work. A host that mounts
source zips by hand (a wasm page, an in-memory test) depends on
`rut-driver` + `rut-host` and skips `rut-native`. The workspace builds on
**stable Rust `1.100.0`** (`rust-toolchain.toml`); no nightly is
required. Packages with external host rows carry committed provider
artifacts in their source trees; a `{ "kind": "rust", "abi": 1 }` package
declares its rows as host-supplied in-process code with no artifact file
and no per-package host crate door ([builtin and the
packages](packages.md), [in-process Rust host
providers](host-fns.md#in-process-rust-host-providers)).

## The embed loop

```rust
// 1. The program (rut-driver): a directory's whole closure packed over
//    the two seams, then parsed back; or a hand-built Bundle. Url/registry
//    deps mount from the depot: a miss names `rut install`.
let fs = rut_native::Disk::new();
// hosts resolve an OS path once at the boundary; the driver takes rooted Keys
let root = rut_native::resolve_cwd(std::path::Path::new("app"))?;
// the depot holds its fs EXCLUSIVELY (&mut), so a reader + depot pass
// two instances (stateless media: a second Disk is the same medium)
let mut depot_fs = rut_native::Disk::new();
let home = rut_native::rut_home_key()?;
let depot = rut_driver::FileDepot::at(&mut depot_fs, &home);
let program = rut_driver::Bundle::parse(
    rut_driver::Packer::builder(&fs, &depot)
        .build()
        .pack(&root)?
        .bytes(),
)?;

// 2. Compile once. Diagnostics ride CompiledRun::diags(); provider targets
//    are visible for policy authoring. External artifacts ride
//    provider_targets(); kind:"rust" declarations ride rust_provider_targets().
let compiled = rut_driver::Session::builder()
    .bundle(program)
    .build()
    .compile()?;
if !compiled.diags().is_empty() {
    eprint!("{}", compiled.render_diags());
    std::process::exit(1);
}
let targets = compiled.provider_targets().to_vec();
let rust_targets = compiled.rust_provider_targets().to_vec();

// 3. Author the host policy (native providers are default-denied;
//    ProviderPolicy::new grants wasi cli/clocks/random/http by default;
//    filesystem needs a preopen/grant and sockets an explicit grant).
let mut policy = rut_host::ProviderPolicy::new();
for t in &targets {
    if t.kind == rut_driver::ProviderKind::Native {
        policy.allow_native(&t.package_name, t.package_hash, t.artifact_sha256)?;
    }
}

// 4. Convert to the engine-neutral input, boot the engine, call, drive.
let input = compiled.into_engine_input()?;
let limits = rut_host::Limits {
    fuel: 1_000_000,          // 0 = uncapped
    cancel_fuel: 1_000_000,
    heap_limit_bytes: Some(64 * 1024 * 1024),
};
let mut engine = rut_wasmtime::Engine::builder(input)
    .provider_policy(policy)
    .limits(limits)
    .build()?;
let answer: i64 = engine.call_offer("compute", (41,))?;
engine.drive(rut_host::Wait::Block)?;
```

A browser host builds the engine the same way with
`rut_wasmi::Engine::builder(input).provider_policy(policy).limits(limits).
capability_host(host).build()`, or simply uses the `rut-wasm` outer
module ([the browser wasm engine](browser.md)).

## In-process Rust host providers

A package whose manifest declares `{ "kind": "rust", "abi": 1 }` has no
external artifact, no artifact bytes, and no VM or static host injection:
the embedding Rust binary supplies the rows through `rut_host::rust`.
The rows are normal host rows in rut source (`host function` / `host
async function`); the manifest declares that the embedding Rust binds
them.

```rust
use rut_host::rust::RustProvider;
use rut_host::{HostOpaque, Limits};

let provider = || -> RustProvider {
    RustProvider::new("myhost")
        .sync_row::<(i32,), i32, _>("index.rut", "ping", |(x,)| Ok(x + 1))
        .sync_row::<(i32,), HostOpaque, _>("index.rut", "box_new", |(v,)| {
            Ok(HostOpaque::new(v))
        })
        .sync_row::<(HostOpaque,), i32, _>("index.rut", "box_get", |(b,)| {
            let v = b.downcast::<i32>()?;
            Ok(*v)
        })
        .build()
        .expect("valid rust provider rows")
};

// Normal run chain: pack/parse, compile, enumerate rust targets, into_engine_input.
let compiled = rut_driver::Session::builder()
    .bundle(program)
    .build()
    .compile()?;
if !compiled.diags().is_empty() {
    eprint!("{}", compiled.render_diags());
    std::process::exit(1);
}
for t in compiled.rust_provider_targets() {
    // RustProviderTarget { package_name, package_hash, row_count }
    eprintln!("rust host required: {} {:016x} ({} rows)", t.package_name, t.package_hash, t.row_count);
}
let input = compiled.into_engine_input()?; // carries rust_declarations, no artifact bytes
let engine = rut_wasmtime::Engine::builder(input)
    .rust_provider(provider())            // by package name
    // .rust_provider_for(target.package_hash, provider()) // exact Spec, required on same-name ambiguity
    .limits(Limits {
        fuel: 10,
        cancel_fuel: 1_000_000,
        heap_limit_bytes: Some(64 << 20),
    })
    .build()?;
let answer: i32 = engine.call_offer("ping_offer", (41,))?;
```

- `CompiledRun::rust_provider_targets()` returns `&[RustProviderTarget]`
  with `package_name`, the exact package `Spec` `package_hash`, and
  compiled `row_count`. These declarations have no `ProviderTarget`
  artifact row and no `ProviderRecord`; `EngineInput.rust_declarations`
  carries `RustProviderDecl { package_name, package_hash, abi }`.
- `rut_wasmtime::Engine::builder(input)` exposes exactly
  `.rust_provider(provider)` and `.rust_provider_for(package_hash,
  provider)`. Registration is native-only, explicit trusted-code
  authorization (no `ProviderPolicy` allowlist/sha applies to `kind:
  "rust"`). If several loaded specs share a package name, bare
  `.rust_provider` is ambiguous and refuses naming the candidate hashes;
  use `.rust_provider_for`.
- The boot join is loud and before guest execution: a missing
  registration names package `Spec`/row count; a registration with no
  rust declaration, a duplicate, or a package-name/wrapper mismatch
  refuses; a wrong-Spec registration for a package that declares
  `kind: "rust"` names the declared Spec(s) and says the registration
  Spec does not match (injection refused is reserved for undeclared
  names/Specs), and a provider name at another package's Spec names both
  packages. Provider rows must match compiled demands one-for-one by
  `(module_path, leaf, row_hash, type_params, params, ret, is_async)`,
  with every missing/extra row reported by locator/hash (never a
  count-only error) and mismatches naming the locator and both row
  hashes. No fallback to `wasi`/`native` exists.
- Mixed `rust` + `web-wasm` package: the same `EngineInput` carries both
  the rust declaration and the web-wasm artifact record. Native wasmtime
  binds the Rust provider; the browser does not load Rust, ignores the
  rust declaration, and selects the `web-wasm` provider. A package whose
  demands are covered only by a rust row fails browser boot loudly
  missing a `web-wasm` provider. `rut-wasmi`/`rut-wasm` expose no
  registration API; `rut run` has no registration door and fails boot on
  a rust-declared demand with the missing-registration error.
- Async rows use `rut_host::rust::RustFuture` (`poll(&mut self,
  &RustWake) -> RustPoll` and `cancel(&mut self)`),
  `RustPoll::{Pending { wakeable }, Ready(Result<HostValue, Trap>),
  Cancelled}`, eager first poll at mint, `WakeSource::Rust`,
  cancel/settle through the shared host-future record, and panic
  confinement to `TrapKind::Panic` ([host functions](host-fns.md),
  [the host futures bridge](host-futures.md)). Rust rows cross directly
  over `HostValue` with the shared handles (`str` → `RutStrHandle`,
  `bytes` → `RutBytesHandle`, `[T]` → `RutArrayHandle<T>`,
  `map<K, V>` → `RutMapHandle<K, V>`) and `HostOpaque`; handles are
  `Rc`-backed single-thread (`!Send`/`!Sync`) receiver-side snapshots,
  `.to_string()`/`.to_vec()` are the explicit owned copies, and `RustWake`
  remains thread-safe. Opaque values cross directly as
  `HostValue::Opaque(HostOpaque)` through the shared
  `OpaqueTable` ([opaque](opaque.md), [the value
  boundary](value-boundary.md)).
- External providers implement one of the two artifact shapes: `wasi`
  providers are WASI 0.3 components implementing `rut:provider@1.0.0`
  (`describe`/`call`/`call-async`/`cancel`/`opaque-drop`), driven by the
  native engine's component adapter on a host-owned worker thread
  (`WakeSource::WasiComponent` on completion); `native` dylibs and
  `web-wasm` core modules keep the core ABI v1 artifact lane. Both adapt
  into the normalized `ProviderOutcome { status, refs, payload }` seam,
  so guest-visible behavior and policy authoring are identical. The
  portable default is the WASI 0.3 component (`wasi` target
  `wasm32-wasip3`, channel `host/wasi/wasm32-wasip3/…`); `native` and
  `rust` are trusted-host exceptions and `web-wasm` is the browser
  exception. The component and native/rust worker threads are host-side
  and allowed by the single-threaded-language law; guest execution stays
  single-threaded on the engine thread.

## The program value vs the chain

**The walk** (`rut-native`) reads a module directory and answers the
program value:

| lane | what it does |
|---|---|
| `rut_native::dir_pkgs(dir)` | the closure: one package graph (`[deps]` recursion; path cycles refuse with `path dependency cycle: ...`, plain-path name conflicts refuse with `package name conflict: ...`, content-addressed identity dirs and url/registry rows coexist by identity, name-mismatch is an error), lock pins vouched at the depot door (absent is empty; unreadable/malformed refuses; lock `pkg` equals the manifest dep key), url rows served by the depot — a miss is the loud install-first refusal. Answers a `rut_driver::Bundle`. |
| `rut_driver::Packer::builder(&fs, &depot).build().pack(&root)` | the packer (a rooted `Key` root): walks the closure and answers `Packed` (source-zip bytes). `Bundle::parse(packed.bytes())` is the same program. |

**The program value** — `rut_driver::Bundle` — has two origins: the
PACKED ZIP and HANDS:

| door | what it is |
|---|---|
| `Bundle::parse(&bytes)` | a packed **source zip** staged as parsed package models — the one load door: unpacks, validates, identity-checks every embedded dep and provider file, parses each module once into its package `Interner` (`PackageData`), compiles nothing; the handle CLONES |
| `Bundle::builder()` / `BundleBuilder::module(name, src)` / `.root(name or key)` / `.manifest(m)` / `.pkg(pkg)` / `.build()` | composed pkgs — assembly only, never compiles |
| `.pkg(Pkg::builder(name, src).children(rows).manifest(m).build())` | one package — source body (host rows included), mounted mod tree, declaration |

`Pkg` is a frozen capsule: reads only — `spec()` (mount key: name +
fingerprint), `name()`, `src()`/`children()` (read through each parsed
`Doc::text`), `manifest()`,
`with_manifest(m)` (restamps the declaration; the key recomputes),
`providers()` (provider file records). `Bundle` exposes `pkgs()`,
`root_spec()`, `manifest()`. The builder doors parse names at the door
and panic on malformed names. A package that declares external host rows
carries its provider artifacts in the bundle/zip; a `{ "kind": "rust",
"abi": 1 }` declaration carries no artifact file or bytes, only its
manifest row (and the embedding binary's `RustProvider` value). There is
no host crate door to call either way.

`builtin` is never offered by the embedder — every compile mounts the
embedded tree, and the typed async surface (`Future<T>`,
`launch_future`, `sleep`, `select2`, `completer`, …) rides its root
exports. A pkg named `builtin` is admitted only when its bytes are the
engine's own and refused otherwise.

### Hand mounts carry a manifest

A hand-offered world is lawed by the same declaration table as a walked
one — nameability is declaration-scoped, so a consumer may `import`
exactly the heads ITS manifest names:

- **Real manifests** — parse the embedded jsonc and stamp it:
  `Pkg::builder(name, src).manifest(parse_manifest(include_str!(
  "../pkg/rut.jsonc"))).build()`.
- **Ad-hoc surfaces** — `Manifest::lib(name, &[heads])` stamps the
  structural form directly, no json text anywhere.

A hand offer has no walk edge, so D5's mount edge renders the structural
clause — *"offered by the host"* — and the fix names the builder doors,
never a file ([dependency kinds](dependency-kinds.md)).

## Url deps — the depot (`Depot` + `HttpRemote`)

The store is the DEPOT: `rut_driver::FileDepot::at(&mut fs, &rut_home_key()?)`
— the global dep store the CLI lanes ride, shared across projects, warm
without per-project state. A primed row vouches its pin: `put(name, url,
artifact, tree)` derives the sha256 inside and rides the meta back;
`entry(name, sha, url)` reads metadata + body — the vouching read, the
pin gate at the mount door. A row whose sha does not match the lock's is
a miss (the loud `rut install` recipe), never a fallback. The WIRE is
`rut_native::HttpRemote` — install's own machinery, invisible to the
driver: `get_bytes` GETs with redirects, loud status errors, a size cap,
and hard timeouts (10 s connect, 60 s request), caching nothing.
`HttpRemote::online()` is the wire-armed constructor.

**Guaranteed-offline loads** prime a closed-world depot (`MemDepot` is
the in-memory depot) and pack over it:

```rust
let mut depot = rut_native::MemDepot::new();
for (spec, url, bytes, tree) in vendored_rows {
    use rut_driver::Depot as _;
    depot.put(spec, &url, &bytes, &tree)?;
}
let root = rut_native::resolve_cwd(project_dir)?;
let packed = rut_driver::Packer::builder(&fs, &depot).build().pack(&root)?;
let program = rut_driver::Bundle::parse(packed.bytes())?;
```

## Packed source zips

A source zip is the same contract zipped — loading it never fetches
(packed artifacts are closed; their closure rode inside at pack time):

```rust
let program = rut_driver::Bundle::parse(&bytes)?;
```

The zip stages as source pkgs — every package (root and embedded deps)
is source, identical identities dedup by content identity and the root's
package name claims the default entrypoint. Wasm hosts `include_bytes!` a zip their build script
embedded through `rut_native::embed_zip`, and parse through
`Bundle::parse`. The layout, placement grammar, provider artifact rules,
and identity law are [source packages and the source
zip](source-zip.md).

## The two seams (`rut-native`)

| API | Meaning |
|---|---|
| `Disk` (implements `rut_driver::Fs`) | the real filesystem — read/list/write over std over rooted `Key`s, unfollowed entry types on `list` |
| `MemDepot` | the closed-world depot — a primed map keyed `(name, sha, url)`; data only |
| `HttpRemote` | the wire: `get_bytes` under hard timeouts, caching nothing; `online()` |
| `dir_pkgs(dir)` | one package directory — and recursively its deps — as a `Bundle` |
| `pack_dir(dir)` | one package directory's source-zip bytes, provider artifacts included — the one packer; a url row refuses (this lane never fetches) |
| `embed_zip(dir, name)` | a build-script door — `pack_dir(dir)` written to `$OUT_DIR/<name>.zip` with `rerun-if-changed` armed; read with `include_bytes!(concat!(env!("OUT_DIR"), "/<name>.zip"))` |
| `rut_home()` | `$RUT_HOME` → `$HOME/.rut` → `.rut`, read per call (string env contract) |
| `rut_home_key()` | the same home resolved once to a rooted `Key` for `FileDepot::at` |
| `resolve_cwd(path)` | an OS path resolved once to a rooted `Key` (`Path` → `Key` boundary) |

## The run chain API (`rut-driver`)

| API | Meaning |
|---|---|
| `Session::builder()` | the compose lane: `.bundle(program)` consumes the frozen program into the run (mounts in order, duplicate row keys dedup; the last rooted bundle claims the entrypoint), `.build()`, `.compile()` |
| `CompiledRun` | the compiled yield: `diags() -> &[Diag]`, `render_diags() -> String`, `ast_json() -> Option<&str>` (root single-module AST JSON), `dump() -> &str` (structured wasm/text summary), `provider_targets() -> &[ProviderTarget]`, `rust_provider_targets() -> &[RustProviderTarget]`, `emitted() -> Option<&Emitted>`, `into_engine_input() -> Result<EngineInput, RunError>` |
| `Diag { file, start, end, kind, msg }` | the public package-keyed diagnostic record |
| `ProviderTarget { package_name, package_hash, kind, target, artifact_path, artifact_sha256 }` | external provider policy authoring data for one declared artifact target (`wasi`/`native`/`web-wasm`); no rust row |
| `RustProviderTarget { package_name, package_hash, row_count }` | exact-`Spec` in-process Rust provider registration target from a `kind: "rust"` declaration (no artifact path/sha) |
| `Bundle::parse(&bytes)` | unpack + validate a packed source zip once (placement grammar, dep/provider identity); clones across runs |
| `Bundle::builder()` / `BundleBuilder::module/root/manifest/pkg/build` | the compose lane over hands |
| `Pkg::builder(name, src)` / `.children(rows)` / `.manifest(m)` / `.build()` | the open record: source body (host rows included), mounted mod tree, declaration, provider files |
| `RunError` | why a run refused to compose — shape/compose failures only; compile diagnostics ride `CompiledRun::diags()` |
| `package` root re-exports (`parse_manifest*`, `render_manifest`, `parse_lock*`, `render_lock`, `Manifest`, parsed `Version`/`VersionRequest`, `DepDescriptor`, `Spec`, `BadSpec`, `identity`, `parse_spec`, `pkg_fp`, `MANIFEST_NAME`, …) | the package contract — manifest grammar/data, parsed versions, lock grammar, content identity/key strings, package file names, provider-file validation — pure, in-memory |
| `bundle::{read_srczip, write_srczip, rewrite_for_zip, rewrite_dev_deps_for_zip, entry_key, srczip}` | the source-zip transport and entry-key helpers; the crate-internal `bundle::load` turns archive entries into parsed package models for `Bundle::parse` — pure, in-memory; `bundle` also re-exports the moved module loader helpers (`ParsedModule`, `ModuleText`, `stage_children`, `own_edges`, `resolve_graph`, `SpecLookup`/`SpecEdge`/`MidMiss`) |
| `pack::{Packed, Packer, PackerBuilder, PackError}` | the directory's one door: `pack::{tree, walk, dir, check}` owns tree reads, dependency discovery, directory staging and pre-pack checks |

Inside `rut-driver`, the stage owners are `package` (`manifest/`, `lock.rs`,
`identity.rs`, `files.rs`, `module.rs` — parsed `Doc`s, package
`Interner`, module discovery/staging — and `provider_files.rs`), `bundle` (`entry.rs`,
`zip.rs`, `srczip.rs`, `load.rs`), `pack` (`tree.rs`, `walk.rs`, `dir.rs`,
`check.rs`), `program` (`Bundle`/`Pkg`/`Builder` and its one wire entry
`Bundle::parse`), and `run` (`Session`, `SessionBuilder`, `CompiledRun`,
`Diag`, `RunError`, the compile door). `Bundle::parse` calls
`bundle::load::load_srczip`; the run module has no mount module.

The driver is provably pure: no fs, no net, no walk, no `std::path`
anywhere in `rut-driver` — everything with a filesystem or a wire lives
in `rut-native` and `rut-host`.

## The engine boundary (`rut-host`)

`EngineInput` is the neutral artifact both engines consume:

```rust
EngineInput {
    module: Vec<u8>,        // guest core wasm
    static_end: u32,
    table_size: u32,
    offers: Vec<EngineOffer { name, export_symbol, params, ret }>,
    demands: Vec<EngineDemand { package_name, package_hash, module_path,
        leaf, row_hash, binding_id, type_params, params, ret, is_async }>,
    providers: Vec<ProviderRecord { package_name, package_hash, kind, target,
        artifact_path, abi, imports, artifact_sha256, artifact_bytes }>,
    rust_declarations: Vec<RustProviderDecl { package_name, package_hash, abi }>,
}
```

`CompiledRun::into_engine_input()` computes the package hash, attaches
external provider bytes with their sha256, carries `kind: "rust"`
declarations as `rust_declarations` (no artifact bytes; a mixed rust +
web-wasm package has both lanes), and never exposes compiler/driver types
to the engines. An engine builder takes `input` + `provider_policy` +
`limits` (+ `capability_host` for `rut-wasmi`) and returns the booted
engine after validation, instantiation (runtime → guest), provider
binding, and `rut_runtime_init`. On the native engine, in-process rust
declarations join the explicit
`.rust_provider(provider)`/`.rust_provider_for(package_hash, provider)`
registrations; the browser accepts no rust registration and ignores the
rust declarations, selecting `web-wasm` when the manifest declares it:

```rust
let mut engine = rut_wasmtime::Engine::builder(input)
    .provider_policy(policy)
    .limits(limits)
    .rust_provider(myhost_provider)
    .build()?;
```

### `HostEngine` methods

| method | meaning |
|---|---|
| `call_offer_value(offer, &[HostValue]) -> Result<HostValue, Trap>` | sync call of one offer (`main`, …) via its adapter packet |
| `call_offer::<A: HostArgs, R: HostRet>(offer, args)` | the typed convenience |
| `drive(Wait) -> Result<DriveOutcome, Trap>` | drive pending tasks/timers/host futures to `Idle`, `Blocked { next_deadline }`, or `Unwakeable` |
| `clock_mode(ClockMode)`, `set_now(ms)`, `now_ms()` | `Real` (native `Wait::Block` sleeps/waits) or `Virtual` (host-fed clock) |
| `pending() -> u32`, `next_deadline() -> Option<u64>` | pending work and earliest timer |
| `set_fuel(u64) -> Result<(), FuelError>` | idle-only renewal of the persisted starting budget |
| `fuel_used() -> u64`, `heap_used() -> u64` | cumulative fuel / current live heap bytes |
| `take_output_lines() -> Vec<String>` | drain captured provider/browser output |
| `cancel_all() -> Result<(), Trap>` | graceful cancel under the `cancel_fuel` allowance (queued disposal runs) |
| `reset() -> Result<(), Trap>` | ordered teardown; failure still drops/recreates and reports |

`call_offer` requires idle (`pending() == 0`, else `Err(Trap { kind: Busy,
.. })`) and drives no future. A top-level invocation/session consumes one
fuel budget; `drive` advances turns until idle/blocked/unwakeable. A
native `Wait::Block` host parks on wake sources; a virtual-clock host
sets time with `set_now` and drives with `Wait::NonBlock`. `Unwakeable`
means pending work has no wake source; the top-level driver turns it into
a terminal `UnwakeablePending` trap + ordered reset.

### The embedder's driving contract

Build, call the offer function, drive to idle, handle the trap — the
engine owns the loop; the host names its parking policy:

```rust
let res = engine.call_offer::<_, ()>("main", ());
let outcome = engine.drive(rut_host::Wait::Block)?;
// DriveOutcome::Idle — every task retired
// DriveOutcome::Blocked { next_deadline } — virtual clock host advances/schedules
// DriveOutcome::Unwakeable — turn into a terminal UnwakeablePending reset
res?;
```

- A terminal trap (`OutOfFuel`, `OutOfMemory`, shadow overflow, host
  wasm trap, provider protocol failure) returns `Err(Trap)` with kind,
  message, span, and trace; the engine has performed the ordered hard
  reset, so a fresh call starts clean. `fuel_used`/`heap_used` telemetry
  remains available.
- A catchable language fault inside `main` that is not caught inside rut
  surfaces as an `Err(Trap)` from the call's top-level decode of a FAILED
  packet; the guest session is intact (no hard reset).
- A host worker that never completes leaves a pending host future; under
  `Wait::Block` with no wakeable sources `drive` answers `Unwakeable`
  (or blocks only on real wake sources), never an unbounded spin.

## Limits

```rust
pub struct Limits {
    pub fuel: u64,                       // checkpoint units; 0 = uncapped
    pub cancel_fuel: u64,                // fresh allowance for graceful cancel; 0 = uncapped
    pub heap_limit_bytes: Option<u64>,   // None = uncapped; Some(0) rejected loud
}
```

Fuel is a coarse host budget enforced by compiler/runtime checkpoints
against the exported `__fuel`/`__fuel_used` globals; heap limit is
recorded by `rut_runtime_init` and mirrored by the engine memory maximum
([resource limits](resource-limits.md)). Native `Limits::default()` is
uncapped fuel/heap with a 1_000_000 cancel allowance. Browser
`run(fuel, heapBytes)` maps `0n` to uncapped.

## Native function rules

- Provider rows run **outside** the guest Store. For external artifact
  kinds, a `sync_row!` body is an ordinary Rust function of the row's
  concrete parameters (no `&mut` engine/guest context, no callback into
  the guest) returning `RowOutcome<T>`. On the core lanes (native and
  `web-wasm`) an `async_row!` body returns an `AsyncPoll<T>` and resolves
  later through `resolve_async`/`current_fut_id` (or a worker thread that
  signals the provider's wake hook), or returns a `Poll(continuation)`
  re-polled by the engine. On the `wasm32-wasip3` component lane
  `async_row!` takes an `async fn` handler; the component's async
  `call-async(token, row-hash, args)` runs on the `rut-wasmtime` host
  worker (standard WASI 0.3 component async), and completion records
  `WakeSource::WasiComponent`. The host pre-registers the future id
  (`fut_id`/`token`) before calling `call_async`/`call-async` and ignores
  stale wakes.
- In-process `kind: "rust"` rows use `rut_host::rust::RustProvider`:
  sync handlers are `Fn(A) -> Result<R, Trap>`, async handlers are
  `Fn(A) -> Box<dyn RustFuture>` returning `RustPoll::{Pending { wakeable
  }, Ready(Result<HostValue, Trap>), Cancelled}`. The driver decodes
  guest args directly to `HostValue`, invokes the Rust row without any
  packet/wire ABI, normalizes the result into the same internal
  packet/token/host-future path, eager-polls async rows at mint, and
  records `WakeSource::Rust` for a wakeable pending future
  ([host functions](host-fns.md#in-process-rust-host-providers)).
- A provider body never re-enters the guest; completion is delivered on
  a later host turn through the host-future table and
  `rut_runtime_host_future_settle`. There is no re-entrant `call` API.
  Host provider/future workers may run on OS threads and signal wakes,
  but never touch guest cells or linear memory: the guest remains
  single-threaded on the engine thread.
- Failures are values: return `Err(Trap { kind, message, .. })` /
  `RowOutcome::Failed(Trap { .. })` and the host synthesizes a FAILED
  result whose `TrapPacket` the guest adopts as a catchable fault.
  Protocol mistakes (malformed block, bad status, trap in reset/free,
  pointer 0, out-of-bounds) are loud boot/reset failures or a terminal
  host trap (`ProviderProtocol`/`ProviderResetRequired`), never silent
  retries.
- Native provider crates catch unwinding panics at the ABI boundary and
  map them to FAILED results or negative statuses. Wasm32 provider
  instances install the SDK's silent recording panic hook so a row panic
  never prints default panic text or a backtrace. On the component lane a
  row trap is a contained FAILED/Panic outcome and the adapter recreates
  the poisoned component Store before the next command or reset, so reset
  succeeds after a trapped row. The Rust host boundary likewise catches
  panics in a Rust row handler, async future construction, or
  `RustFuture::poll` and maps them to `TrapKind::Panic`; a panic in
  cancel/reset/drop is a loud reset failure.

| `TrapKind` | raised by |
|---|---|
| `OutOfFuel` (0) | fuel checkpoint exhaustion (terminal) |
| `OutOfMemory` (1) | heap limit or stack guard (terminal) |
| `Interrupted` (2) | reserved — no producer |
| `Overflow` (3) / `DivByZero` (4) | arithmetic faults |
| `IndexOutOfBounds` (5) | sequence access |
| `Panic` (6) | `panic` |
| `BadUnbox` (7) | failed `unopaque::<T>` |
| `Invalid` (8) | everything else, including boundary mismatches |
| `NilDeref` (9) | nil where a value is required |
| `UnwakeablePending` (10) | pending work with no wake source |
| `Busy` (11) | `call_offer` while pending |
| `Cancelled` (12) | cancelled future/provider result |
| `InvalidPacket` (13) | malformed packet from a provider |
| `ProviderProtocol` (14) | provider protocol violation |
| `ProviderResetRequired` (15) | provider reset needed |
| `ShadowStackOverflow` (16) | trace frame budget exceeded |
| `EmptyRace` (17) | `race_all` with an empty cohort |

## The engine's own surface

`builtin` is one package of `intrinsic` declarations. Its host-backed
intrinsic rows (`reflect_*` free rows and the `StackTrace`/`Weak`
members) are no longer provider demands: the compiler lowers them to
`rut:runtime` calls (`rut_runtime_reflect_*`, `rut_runtime_stack_trace_*`,
`rut_runtime_weak_*`) and the runtime module implements them. Other
builtin rows (`panic`, codec, launchers) lower to runtime exports or
inline wasm. None mint a host row or require a provider.

## In-tree examples

- [00 — Todolist](../examples/00-todolist.md): the minimal native
  embedder — pack, compile, `EngineInput`, wasmtime engine, offers over
  `opaque` handles.
- [01 — Sort](../examples/01-sort.md): the same pattern over five
  algorithms, with the `(T, err)` tuple crossing.
- [02 — Digest](../examples/02-digest.md): byte-level codecs/hashes with
  the host as oracle, mounting the pure-rut `json` package.
- [06 — GitHub viewer CLI](../examples/06-github-viewer-cli.md): an async
  rut brain over the `http` package (portable WASI 0.3 component +
  `web-wasm`) and the example-local trusted-native `rgh_host` provider
  artifact, with `ProviderPolicy` allowlisting for `rgh_host`.
- `examples/rust-embed-host` (in-tree): a Rust binary wrapping a local
  `rust_host` package whose manifest declares `{ "kind": "rust", "abi":
  1 }`; the example supplies its sync `ping`, async `load`, and opaque
  `box_new`/`box_get` rows in-process through `rut_host::rust` with
  `.rust_provider_for(hash, provider)`, no artifact file, and no VM.

The replay of errors and diagnostics is [diagnostics, traces, and
symbolication](diagnostics.md); the soft-fail `(?T, err)` two-channel
rule is:

- A returned `err` string in a `(?T, err)` offer answer is **data**: it
  crosses in the tuple as a `RutStrHandle`;
  `call_offer::<_, (Option<T>, RutStrHandle)>` reads it. `err.is_empty()`
  and `err.as_str()` work directly on the handle; an owned `String` is
  obtained only by the explicit `err.to_string()`.
- A trap is **drift**: an `Err(Trap)` from the engine, never merged into
  an err field. In the browser envelope, `err` and `trap` are separate
  keys (`trap` never fills `err`).

## Parse-time robustness

The same embeddability pillar holds at the other end of the pipeline: the
[frontend](frontend.md) is stack-bounded with explicit nesting budgets —
malformed or hostile module source yields diagnostics, never a host stack
overflow, and a module with diagnostics never reaches emission.
