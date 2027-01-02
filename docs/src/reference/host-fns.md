# Host functions and providers

Each surface declaration has one implementer:

| keyword | implementation lives in | bound at boot against |
|---|---|---|
| `host function` / `host async function` | a package-local **provider artifact** (WASI 0.3 component / `web-wasm`) declared in the manifest, or an in-process **Rust provider** (`{ "kind": "rust", "abi": 1 }`) registered on the host engine builder | the loader's exact-`Spec` demand/descriptor/row check (below) |
| `offer function` | the package's own rut source — a body | nothing; the embedder looks the name up |
| `intrinsic primitive <boot> { .. }` | the **compiler/runtime** — the ambient boot vocabulary | nothing; the decl is the primitive's member contract |
| `intrinsic function` / `intrinsic struct` | the **compiler/runtime** — lowered to runtime exports / inline wasm, legal only in `builtin` | nothing; the gate is the import line |

rut→rut names resolve through import edges
([modules and visibility](modules-and-visibility.md)); host→rut offer
functions are `offer function` ([loading and the embed loop](loading.md)).

## Host rows live in ordinary packages

A host row is a **bodiless signature an ordinary package declares** —
and it lives beside ordinary source, in the module tree of any package:

```rut
// server/src/index.rut — the rows ride the module tree like any decl
export host function subscribe(bus: opaque, topic: string, handler: string) -> nil;
export host function emit(bus: opaque, topic: string, payload: string) -> nil;
```

Any file of any package may declare `host function` / `host async
function` rows. `host` is a true reserved keyword everywhere in rut
source: it cannot name a declaration, field, parameter, member, or
label; only the `host function` / `host async function` linkage heads
use it (the manifest key `host` is JSON data, not a source identifier).
A host row is a package-internal demand with the ordinary item
visibility dial (`export`/`export(pkg)`/unannotated file-private):
every declared row lays its demand, and a provider implementation
requires no `public`. An unannotated row is callable only in its
declaring file; `export(pkg)` shares it across the package; `export`
also adds it to the package's rut-facing cross-package export surface. A
row under a sub-module sits in that module's file; the
compiler's internal identity for the row is the structured **`HostKey {
spec: Spec, module: ModuleId, name: Box<str> }`** (not part of the public
compiler face; `HostDemandRow` is the public data), and the compiled demand
row carries the exact `Spec` + `module_path` (the file's path under
`src/`: `index.rut`, `net/index.rut`, `net/tls/index.rut`) + `leaf`. The
row's `RowHash` is spec-independent; its `HostBindingId` hashes
`(Spec, RowHash)`. The guest imports the uniform host row
`h{:08x}(args_ptr: i32, args_len: i32) -> i32`.

Consumers reach such a package the ordinary ways:

- declared in the manifest's `deps`
  ([project structure](project-structure.md), [dependency kinds](dependency-kinds.md));
  resolution walks the one package graph recursively: a path cycle
  refuses (`path dependency cycle: ...`), a plain-path dep key claimed by
  another directory refuses (`package name conflict: ...`), content-
  addressed identity dirs (`<name>@<fp16>`) and url/registry rows coexist
  by identity;
- offered programmatically through `Bundle::builder()` / `Pkg::builder`
  ([embedding](embedding.md)).

A package with host rows declares its implementations in the same
manifest, choosing either **provider artifacts** or the in-process
**Rust declaration**:

```jsonc
// server/rut.jsonc — external artifact rows: a portable WASI 0.3
// component (the default) beside the browser web-wasm exception.
{
  "name": "server",
  "version": "0.2.0",
  "host": {
    "providers": [
      { "kind": "wasi", "target": "wasm32-wasip3",
        "artifact": "host/wasi/wasm32-wasip3/server.wasi.wasm", "abi": 1,
        "imports": ["wasi:cli", "wasi:clocks", "wasi:random"] }
    ]
  }
}

// myhost/rut.jsonc — the embedding Rust binary supplies the rows in-process
{
  "name": "myhost",
  "version": "0.2.0",
  "host": {
    "providers": [
      { "kind": "rust", "abi": 1 }
    ]
  }
}
```

`host.providers` accepts exactly three kinds: `"wasi" | "web-wasm" |
"rust"`. A `rust` row has the exact closed shape
`{ "kind": "rust", "abi": 1 }` — `target`, `artifact`, `imports`, `entry`,
`url`, `path`, and any unknown field are refused, `abi` must be `1`, and
duplicates are refused. A `rust` row may coexist with `web-wasm` rows
(host-engine in-process host + browser web host), never with `wasi`
rows in the same package manifest. A pure-rut package has no `host`
block.

`rust` is a **declaration, not an artifact**: it adds no file under
`host/` (any file under `host/rust/` is an undeclared provider file and
refuses), no provider bytes to the packer or `Spec` provider-file set,
and no entry to `provider.lock.json`. Its manifest bytes still ride the
package manifest, so changing the rust row changes `Spec`/the source-zip
digest. It has nothing to build or check: external `wasi`/`web-wasm`
artifacts are committed files rebuilt with the plain cargo
recipe in [building provider artifacts with
cargo](providers.md#building-provider-artifacts-with-cargo), and the
`rut` CLI has no artifact-build/check command.

The full manifest grammar, channel paths, capability catalog v2, identity,
the two artifact shapes (core ABI v1 + the `rut:provider@1.0.0` component
WIT contract), plain-cargo artifact build recipe, and policy live on the
[providers](providers.md) page. In short: `rut-abi::provider` and
`crates/rut-abi/wit/rut-provider.wit` are the one wire/ABI home,
`rut-provider` is the authoring SDK for **external** artifact rows
(explicit imports, no prelude; target-specific macro expansion), and the
host layer (`ProviderDriver` in `rut-host`) owns selection, policy,
descriptor-row binding, normalized `ProviderOutcome` handling, async host
futures, tokens, and reset. `kind: "rust"` rows do not use `rut-provider`
or the external ABIs — the embedder supplies a
`rut_host::rust::RustProvider` value registered on the native engine
builder ([in-process Rust host providers](#in-process-rust-host-providers)).
There is **no** static host-body injection API, no host-package/registry
registration type, no `entry` symbol field, and no per-package host crate
door.

The rows compile in the owning package's own compile: `host::lay` records
each row's `HostRowRecord` (its `HostKey`, keyed signature and
declaration). A host row is a package-internal demand with the item
visibility dial (`export`/`export(pkg)`/unannotated file-private); no
`public` is required for its provider implementation. An unannotated
row is callable only in its declaring file, `export(pkg)` shares it
across the package, and `export` adds it to the package's
cross-package export surface. A
consumer's compile type-checks calls against the declared signatures; the
providers bind at boot against the compiled demands for the exact `Spec`. The package packs into a source zip with
its declared provider artifacts at the exact channel paths; a `rust`
declaration rides only as manifest bytes
([source packages and the source zip](source-zip.md)).

## The engine's own surface is `builtin`

`builtin` is one package of `intrinsic` declarations — `intrinsic
function`, `intrinsic struct`, and `intrinsic primitive` — that the
compiler/runtime implements. Builtin's host-backed intrinsic rows (free
`reflect_*` declarations and `StackTrace`/`Weak` members) are **not**
provider demands: the compiler lowers them to `rut:runtime` calls
(`rut_runtime_reflect_*`, `rut_runtime_stack_trace_capture/render`,
`rut_runtime_weak_*`), and the runtime module implements them. Codec,
launcher, and `panic` rows lower to runtime exports or inline wasm.
There is no host provider for `builtin`, and none of its rows enter
`Emitted.host_demands`.

## The surface grammar

```rut
host function name(params) -> T;            // crossing value signature; type
                                       // params cross as prepended uint32 type ids
host async function name(params) -> T;      // the async twin — one row answering Future<T>
                                       // the host polls its provider future (below)

// builtin's source only — the engine surface
intrinsic function panic(message: string) -> nil;  // compiler-lowered; no body
intrinsic primitive string {             // a top-level item; no visibility, and
    function length(self) -> int32;           // the name binds in every package
    function join(parts: [string]) -> string;     // a type-method (no `self`)
}
```

Rules:

- **The crossing set** — a host signature crosses iff **every leaf is
  a crossing element**: one of the primitives, `string`, `bytes`, `opaque`,
  `[T]` where `T` crosses, or `map<K, V>` where `K` is an admitted map
  key (integer primitives, `boolean`, `string`, `bytes`) and `V` crosses. `?`
  may wrap any crossing element or a whole tuple, one level deep, in
  either position (`-> ?int32`, `p: ?string`, `-> ?(int32, string)`), and a tuple
  has 1..=8 elements — `(int32, int64)` and `p: (float64, float64)` are host-row
  spellings, and `[string]` / `map<string, int32>` cross too ([value
  boundary](value-boundary.md)). The whole shape is at most 16 nodes — a
  longer one refuses on the declaration — `?` is never over `nil` (no
  `?nil` lane), a non-admitted map key refuses with the map-key
  admission wording, and named records, interface-typed values, closures,
  and futures are compile errors on the declaration.
- **Shapes, not ids** — the row's annotation lowers to a `rut-abi::Shape`
  (an element, `?` of a shape, a tuple of shapes, an array shape, a map
  shape), and the provider's own row declaration derives the same shape.
  The loader compares demand shape and descriptor shape structurally; no
  host signature names an anonymous type by a runtime id.
- **Generic host rows** — a `host function` / `host async function` may
  declare type parameters. Every host row is a single-body leaf row
  regardless of generics: one `BodyKey::Node { node, type_args: [] }`
  with `type_params = generics.len()`, and `Linkage::Host` classification
  beats genericity in named-import and namespace binding, so generic host
  rows live in `foreign_fns`/`tree.fns` (never `ForeignGenericFn`). Each
  type parameter crosses as one prepended `uint32` type-id operand ahead of
  the value arguments (`RowSpec.type_params` counts them; `params` begins
  with one `Shape::elem(TY_UINT32)` leaf per type parameter in the wire shape
  and hash; the SDK's `sync_row!(..., type_params = n, name: (uint32, …) ->
  T)` spells the concrete handler signature). Cross-package generic sync
  and async host calls (named and namespace) compile, emit one demand
  with leading `uint32` shapes, and boot-bind. A type parameter in the
  value-signature leaf position is not a crossing type and refuses at its
  span. Host rows (generic or not) have no first-class function value:
  every value spelling refuses at compile with the call-only diagnostic
  (`\`name\` is a host function row — call it; it has no function value`),
  while generic host calls remain legal with their prepended wire type
  ids. An async host row's answer is one crossing shape, never a tuple. No
  user diagnostic carries an internal unspanned linker body tag; an
  unresolved linker body carries the reserving call's source span naming
  the target package/declaration.
- **`host` is reserved** — the keyword cannot name a declaration, field,
  parameter, member, or label; it appears only in the `host function` /
  `host async function` linkage head.
- **No consts on a host row** — a host row is a function row; constants
  live beside it as ordinary module consts. The manifest's old `consts`
  table is retired: the key refuses loudly.
- **`any` is not in the language.** An `any` spelling fails at
  resolution as an unknown type. Seal polymorphic values with
  `opaque(v)` / `opaque::downcast::<T>(v)` ([opaque](opaque.md)).
- **`intrinsic primitive` is builtin's boot vocabulary** — the one item
  only `builtin` spells: `intrinsic primitive string { .. }`,
  `intrinsic primitive int32 { .. }`. A bare `primitive` or an `intrinsic
  primitive` outside `builtin` is a compile error.
- **An `intrinsic function` in builtin is either compiler-lowered or a
  runtime-exported builtin row.** `panic`, the codec family
  (`encode_utf8`, `decode_utf8`, `decode_utf8_lossy`) and the seven
  launcher rows (`launch`, `abort`, `sleep`, `race2`, `race_all`,
  `completer`, `resolve`) lower to runtime exports/inline wasm; the free
  `reflect_*` declarations and the intrinsic members (`StackTrace::*`,
  `Weak::*`) lower to `rut_runtime_*` runtime calls. None mints a host
  row or a provider demand. Outside `builtin` an `intrinsic`
  declaration is a compile error, and an ordinary bodyless function is a
  compile error too: *a bodyless function is the engine's — declare it
  `intrinsic`, or spell a body*.
- **The canonical intrinsic catalog** is `rut-abi::runtime::IntrinsicTable`
  (owner/module/leaf/runtime export/`FnSig` plus category
  `Builtin|Launcher|Reflect`; the inline `panic` row carries no runtime
  export). The compiler's `keyed/intrinsic.rs::IntrinsicTable` is only the
  lowering-shape/class view keyed by ABI row ids (no duplicate row data);
  `rut-abi::shape` owns `Shape` node decode and limits. `StackTrace`,
  `Weak`, codecs and `panic` stay compiler/runtime intrinsics for now; a
  future host-expressible intrinsic interface may migrate them once the
  concrete host-row ABI can spell generic typed opaque handles and tuple
  answers (documented future direction, no half-host path).
- **`opaque` wraps native state; wrapper structs are the one
  native-record shape.** Native state crosses as an `opaque` handle,
  and rut wraps the handle in a struct of its own — the wrapper-struct
  pattern ([native containers API surface](native-containers.md)).
  Teardown still runs deterministically: when a box's rc hits 0, the
  host opaque table's refcount drops and the provider handle release is
  queued at the next call/drive boundary.

builtin's exported names — the intrinsics and the structs — are
**import-gated**: they resolve only through `import { .. } from "builtin"`,
the way a package's names do. Using one without the import line is a
resolution miss that names the fix, never a bare "unknown name":

```text
`Future` is not in scope — `import { Future } from "builtin"`
```

The engine's lowering never consults the gate — it keys on builtin's
well-known symbols — so a module with no imports still iterates, awaits,
and launches; only spelling a name in source gates. The ambient names
(the primitive items) are the other set: vocabulary by kind, no import
ever, and an unused name in an import from "builtin" stays a lint, not
an error ([builtin and the packages](packages.md)).

## Signatures are derived, not hand-written

A provider row's Rust handler type **is** the rut row's wire shape. The
provider author declares rows with the SDK (`rut-provider`):

```rust
use rut_provider::{provider, sync_row, async_row, opaque, RowOutcome};

provider!(package = "server", rows = [
    sync_row!(module = "index.rut", subscribe: (opaque, string, string) -> ()),
    sync_row!(module = "index.rut", emit: (opaque, string, string) -> ()),
]);
```

`module` is required because `RowHash` includes the module path under
`src/` (a literal precomputed `row_hash = 0x…` escape exists for
special cases; the fixture suite covers nested modules). The macro
expands target-specifically: the fixed core ABI v1 exports (`web-wasm`),
or the `rut:provider/api` component exports for `wasm32-wasip3` (via
`wit-bindgen` against the WIT contract); there is no
locator-string API, no per-package `register!` macro, and no dense-id raw
lane. For the external artifact kinds, the implementation is a provider
artifact loaded under policy — the external SDK does not take host
closures. The `kind: "rust"` declaration instead pairs with typed Rust
closures supplied by the embedding binary (next section).

- The handler parameter/return types are concrete Rust boundary types
  (`i8..i64`, `u8..u64`, `f32`, `f64`, `bool`, `RutStringHandle`,
  `RutBytesHandle`, `RutArrayHandle<T>`, `RutMapHandle<K, V>`, `Opaque`,
  `Option<T>`, tuples of 1..=8) — a row declaration spells them with one
  shared type grammar: primitives, `string` (→ `RutStringHandle`), `bytes`
  (→ `RutBytesHandle`), `[T]` (→ `RutArrayHandle<T>`), `map<K, V>`
  (→ `RutMapHandle<K, V>`), `opaque`, `()`, tuples of 1–8, and
  `?T`/`Option<T>` in either parameter or return position (both normalize
  to Rust `Option<T>` and `Shape::opt`). Map keys are limited to the
  admitted set (integer primitives, `boolean`, `string`, `bytes`). Nested
  options and unsupported types are clear `compile_error!`s at the macro
  site. `sync_row!` and `async_row!` accept exact handler arity 0–8 on
  `web-wasm` and `wasm32-wasip3`.
- A sync row returns `RowOutcome<T>`: `Ok(v)`, `Failed(Trap)`, or
  `Cancelled`. On the core lane (`web-wasm`) an async row
  returns `AsyncPoll<T>`: `Ready(outcome)`, `Pending`, `PendingUnwakeable`,
  or `Poll(continuation)`; a pending row resolves later with
  `resolve_async`/`resolve_current` or re-polls a stored continuation. On
  the `wasm32-wasip3` component lane `async_row!` expects an `async fn`
  handler returning `RowOutcome<T>` (or a future resolving to it), which
  the SDK awaits inside the component's `call-async`. A `Failed(Trap)`
  becomes a FAILED outcome/result block whose `TrapPacket` the guest
  receives on the fault channel.
- `on_opaque_drop(fn(u32))` registers opaque-drop hooks beside
  `on_reset(fn())`: each hook fires exactly once when an opaque handle's
  last reference drops (unknown or 0 ids call nothing), and reset invokes
  the hooks for every still-live id before clearing the handle set.
- A provider row panic is a contained row failure: wasm32 builds install
  the SDK's silent recording panic hook once per provider instance, and
  the row answers FAILED with `TrapKind::Panic` — no default panic text or
  backtrace reaches stderr, and reset never fails because a row panicked.
  On the component lane a trapped/poisoned Store is
  recreated before the next command or reset, so reset succeeds and a
  fresh session serves the next call.
- Every provider instance runs **outside** the guest Store; a row body
  receives no engine/guest handle and can never re-enter the guest.

## In-process Rust host providers

`kind: "rust"` binds a package's host rows to Rust code linked into the
native embedding binary — the embedding Rust **is** the host. The API
home is `rut_host::rust` (wasm32-compilable, pure std/alloc); only the
native `rut-wasmtime` engine exposes the registration doors. There is no
provider artifact, no external ABI packet exchange, no `rut-provider`
dependency, and no VM or static-injection rail.

```rust
use rut_host::rust::{RustFuture, RustPoll, RustProvider, RustWake};
use rut_host::{HostOpaque, HostValue, RutStringHandle};

struct LoadFuture { /* ... */ }
impl RustFuture for LoadFuture {
    fn poll(&mut self, wake: &RustWake) -> RustPoll {
        // store/clone `wake` to signal later readiness, then return Pending;
        // or return Ready(Ok(HostValue::…)) / Ready(Err(Trap)) / Cancelled.
        let _ = wake;
        RustPoll::Ready(Ok(HostValue::String(RutStringHandle::from("loaded"))))
    }
    fn cancel(&mut self) { /* stop work, release resources; idempotent */ }
}

let provider = RustProvider::new("myhost")
    .sync_row::<(i32,), i32, _>("index.rut", "ping", |(x,)| Ok(x + 1))
    .async_row::<(RutStringHandle,), RutStringHandle, _>("index.rut", "load", |(url,)| {
        let _path = url.to_string(); // explicit owned copy before any worker thread
        Box::new(LoadFuture { /* ... */ })
    })
    .sync_row::<(i32,), HostOpaque, _>("index.rut", "box_new", |(v,)| {
        Ok(HostOpaque::new(v))
    })
    .sync_row::<(HostOpaque,), i32, _>("index.rut", "box_get", |(b,)| {
        let v = b.downcast::<i32>()?;
        Ok(*v)
    })
    .build()
    .expect("valid rust provider rows");
```

Builder surface:

- `RustProvider::new(package_name: impl Into<String>) -> RustProviderBuilder`;
  `RustProvider::{package_name() -> &str, rows() -> &[RustRow],
  descriptor() -> &[u8]}`.
- `sync_row<A, R, F>(module_path, leaf, f)` and
  `sync_generic<A, R, F>(module_path, leaf, type_params, f)` with
  `A: HostArgs + HostShape + 'static`, `R: HostRet + HostShape + 'static`,
  `F: Fn(A) -> Result<R, Trap> + 'static`.
- `async_row<A, R, F>(module_path, leaf, f)` and `async_generic` (same
  bounds except `F: Fn(A) -> Box<dyn RustFuture> + 'static`);
  `R` derives the inner answer shape. Handlers, futures, and their handles
  stay on the engine thread: handles are `Rc`-backed `!Send`/`!Sync` and
  never cross threads; `RustWake` remains thread-safe
  (`Arc<dyn Fn() + Send + Sync>`) for workers that first copy to owned
  data.
- `RustProviderBuilder::build(self) -> Result<RustProvider, PolicyError>`
  validates rows, rejects duplicate `(module_path, leaf)`, computes
  `/rut_abi::provider::row_hash` through the shared `RowSpec`, and encodes
  the shared descriptor (`row_hash`/`encode_descriptor`) — no hand-written
  row hash.

A row's `module_path` is its file path under `src/` (`index.rut`,
`net/index.rut`); `leaf` is its row name. `HostShape` is the public trait
whose impls mirror `HostArgs`/`HostRet` (primitives, `string`/`RutStringHandle`,
`bytes`/`RutBytesHandle`, `[T]`/`RutArrayHandle<T>`,
`map<K, V>`/`RutMapHandle<K, V>`, `opaque`/`HostOpaque`, `Option<T>`,
tuples of 1..=8, and `()` as no params / `nil` ret) and is the one
Rust-side shape derivation. Owned `String`/`&str`/`Vec<u8>` are not
boundary types; `.to_string()`/`.to_vec()` are the explicit copies. A
generic row's `A` includes the leading `uint32` type-id
arguments (`type_params` counts them; their parameter shapes must be
`Shape::elem(TY_UINT32)`). An async ret is the inner shape only, never
`Future` and never a tuple.

Handler outcomes and faults:

- A sync handler returns `Ok(R)` (normalized `OK` result) or `Err(Trap)`
  (normalized `FAILED` result carrying that trap kind/message/span/trace).
- `RustPoll::Ready(Ok(v))` / `Ready(Err(trap))` / `Cancelled` settle the
  host future as `OK` / `FAILED` / `CANCELLED`. `Cancelled` is a
  cancelled host future, not a failed trap; an external sync provider's
  `CANCELLED` still maps to a `Failed` trap `Cancelled` as before.
- A panic inside a sync handler, an async handler's future construction,
  or `RustFuture::poll` is caught at the `ProviderDriver` boundary and
  mapped to `TrapKind::Panic` (a poll panic becomes a failed ready
  result); a panic in `RustFuture::cancel`/reset/drop is a loud reset
  failure. No unwind enters the engine, guest, or wasm frame.
- Opaque values cross directly as `HostValue::Opaque(HostOpaque)` through
  the shared `OpaqueTable` ([opaque](opaque.md)): `HostOpaque::new<T:
  Send + Sync + 'static>(T)`, `HostOpaque::nil()`, `is_nil()`,
  `downcast<T>(&self) -> Result<Arc<T>, Trap>`. `opaque(nil)` crosses as
  nil token handle `0`; a non-nil rut erasure box or provider-local handle
  without a Rust-hosted payload faults `Invalid`; wrong-type downcast,
  stale token, and nil downcast fault `Invalid`. Clone/drop refcount,
  reset's generation bump and release-once, and async argument opaque pins
  (live for the future's lifetime) are the shared table rules.

Host-engine registration and the exact-`Spec` boot join:

```rust
let compiled = Session::builder().bundle(program).build().compile()?;
let targets = compiled.rust_provider_targets().to_vec(); // RustProviderTarget
let input = compiled.into_engine_input()?;                // EngineInput
let engine = rut_wasmtime::Engine::builder(input)
    .rust_provider(myhost_host::provider())               // or rust_provider_for(hash, ..)
    .build()?;
```

- `CompiledRun::rust_provider_targets() -> &[RustProviderTarget]` where
  `RustProviderTarget { package_name: String, package_hash: u64,
  row_count: u32 }` (exact `Spec` hash, no artifact path/sha). A `rust`
  declaration has no `ProviderTarget` row; `CompiledRun::provider_targets()`
  stays the external artifact lane. `EngineInput` carries
  `rust_declarations: Vec<RustProviderDecl { package_name, package_hash,
  abi }>` — no artifact bytes — and `ProviderRecord` refuses `kind: rust`.
- `rut_wasmtime::Engine::builder(input)` has exactly two registration
  methods: `rust_provider(provider)` (by package name) and
  `rust_provider_for(package_hash, provider)` (by exact package `Spec`
  hash). Registration is explicit trusted-code authorization: no policy
  allowlist/sha gate applies to `kind: "rust"` (external artifact policy
  is unchanged). `rut-wasmi`/`rut-wasm` expose no registration API.
- The boot join runs before any guest code: every manifest rust
  declaration must receive exactly one registration for its exact `Spec`
  hash. Missing registration fails naming the package `Spec`/row count;
  duplicate registration fails; if multiple loaded specs share a package
  name, bare `rust_provider(..)` is ambiguous and names the candidate
  hashes — use `rust_provider_for`. Explicit-Spec errors distinguish a
  wrong Spec from injection: a package that declares `kind: "rust"` at
  another Spec is told the declared Spec(s) and that the registration Spec
  does not match (register with the declared Spec); a provider name
  registered at another package's Spec names both packages; `"injection
  refused"` is reserved for names/Specs with no declaration.
- Provider rows match the package's compiled `HostDemandRow`s one-for-one
  by `(module_path, leaf, row_hash)` and exact `type_params`/params/ret/
  `is_async` shapes. Missing or extra rows always report the full row set
  — package `Spec`, kind/target, locator (`module_path/leaf` on the demand
  side), `row_hash`, `type_params`, and `is_async` — never a count-only
  message; shape/async mismatches name the locator and both row hashes.
  No partial bind exists. A rust declaration with zero demands is valid
  and requires a zero-row provider.
- There is no fallback to `wasi` when registration is missing.
  `rut run` has no Rust provider registration door, so running a package
  whose demands are rust-declared fails boot with the missing-registration
  error naming the package, `Spec`, and row count — run it from a Rust
  embedder registering `rust_provider`/`rust_provider_for`. Packing,
  publishing, and installing work because `rust` is declaration-only.
- The browser never loads Rust providers and exposes no registration API:
  rust declarations are validated and ignored by browser selection. A
  rust + `web-wasm` package uses the Rust provider on native wasmtime and
  the `web-wasm` provider in the browser. A package whose demands are
  covered only by a rust row fails browser boot loudly with a missing
  `web-wasm` provider.

## The load-time contract

Offering a package that declares host rows **declares**; the provider
artifacts and the host policy **bind**. The loader checks each exact
`Spec`:

1. `Emitted` carries `host_demands: Vec<HostDemandRow>` — every user
   package host row (not builtin intrinsics) with `Spec`, package name,
   `module_path`, `leaf`, `row_hash`, `binding_id`, `type_params`,
   `params`, `ret` (the answer-only inner `T`), `is_async`.
   `Compilation::emit_wasm` refuses a program-wide `HostBindingId`
   collision loudly.
2. Driver `Bundle`/`CompiledRun` maps carry provider records keyed by exact
   `Spec`: manifest `ProviderDecl` + committed artifact bytes + computed
   sha256 for external kinds, and manifest `kind: "rust"` declarations
   with no artifact bytes/sha for the in-process lane.
   `CompiledRun::provider_targets()` exposes `{package_name, package_hash,
   kind, target, artifact_path, artifact_sha256}` for external policy
   authoring; `CompiledRun::rust_provider_targets()` exposes
   `{package_name, package_hash, row_count}` for rust registration.
   `EngineInput.providers` carries external artifact records;
   `EngineInput.rust_declarations` carries `RustProviderDecl {
   package_name, package_hash, abi }`.
3. An engine builder validates each selected external provider before
   instantiation: artifact sha256 matches the record, manifest
   rows/kind/target/ABI and
   channel paths are valid, and the artifact passes `rut-wasmcheck`
   — a `wasi` component through the component provider validator
   (component-model + async features; GC/SIMD/threads/memory64 refused;
   exact exported `rut:provider/api` with its `outcome` record and five
   functions; imports only declared/granted WASI package groups), a
   `web-wasm` core module through the core provider validator (feature
   allowlist, start-section refusal, memory max ≤ 32768 pages, exports
   incl. `memory`, imports only `rut:provider_api` + declared/granted
   browser capabilities). `describe` matches the compiled demands for
   that exact `Spec` one-for-one (no missing/extra/duplicate row hash; no
   shape or `is_async` drift; package name equal; inner-T `ret`). On the
   native engine, `rust_declarations` join the explicit `.rust_provider`/
   `.rust_provider_for` registrations with the same exact-`Spec`,
   one-for-one row/shape/async check (direct `HostValue` rows, no wire
   descriptor). On the browser, rust declarations are validated and
   ignored, and no registration API exists.
4. Any mismatch fails boot loudly naming package `Spec`, target, kind,
   and every affected row (locator/hash/type_params/is_async; never a
   count-only row error) — **before** any provider row body runs. A host demand with no
   matching selected provider (including a denied capability, a missing
   rust registration, or a browser package with only a rust declaration)
   is a boot failure. Unselected rows (e.g. `wasi` on the browser, `rust`
   on the browser) are ignored; the browser selects `web-wasm` for a
   mixed rust + `web-wasm` package.

The law follows the offer: **offer what you bind** — a rut row with no
matching provider fails loudly; providers cannot declare rows the
compiled demands do not ask for (an extra descriptor row fails).

## Identity and no string keys

There are two identities, each owned by one layer:

- **Compiler/demand identity** — compiler-internal `HostKey { spec: Spec,
  module: ModuleId, name: Box<str> }` in `rut-compiler` (the public data
  is `HostDemandRow`); `Spec` is the package
  name + fingerprint over manifest + `src/**` + declared provider
  path+bytes. `HostKey::for_decl` keeps the declaring module row and
  forces `ModuleId(0)` only for the marked engine prelude
  (`Pkg.engine_builtin`), never a package merely named `builtin`.
  `HostBindings` maps every distinct key to one dense `HostBindingId`;
  the structured demand/descriptor contract is the wire truth.
- **Provider/SDK identity** — `RowSpec { package_name, module_path,
  leaf, type_params, params, ret, is_async }` → `row_hash(u64)`; the
  provider descriptor carries `package_name` + row hashes/shapes/async —
  never a `Spec`. `HostBindingId = u32(hash(Spec, row_hash))` spelled in
  the guest import as `h{:08x}`.

No rendered `builtin::…` or `pkg::module::leaf` string is ever a host
key or registration. There is no `FuncCode.host` field, no
`ModuleEdges::name_segments`, no `registration_string`/`rel_name`/
`full_name`, no `::` splitting/formatting of keys, and no `EngineNative`
body key or family suffix row. The source gate
`crates/rut-compiler/tests/host_key_gate.rs` refuses those shapes.

## Async host functions

```rut
// http/rut/src/net/index.rut
export host async function http_send(c: opaque, method: string, url: string,
                            headers: string, body: bytes) -> opaque;
```

The provider declares one async row — its answer is the inner `T`
(`http_send`'s ret shape is `opaque`, with `is_async: true`), not a
`Future<T>` shape in the descriptor. On the guest's host-row import the
host creates a host-future record and eager-polls at mint:

- an external provider's `call_async` (core lanes) or component
  `call-async` (wasi; the `token` is the same generation-tagged future
  id) is pre-registered; a ready outcome/result block settles an
  immediate host future (the guest's `FutureFromHost` reads it via the
  runtime hooks);
- pending stays a running host-future record until the engine polls it
  or a wake source signals. `web-wasm` providers wake through the
  `rut:provider_api.wake` import and browser capability bridge / JS Promise
  wakes, re-polling an `AsyncPoll::Poll` continuation on engine wakes; a
  WASI 0.3 component runs `call-async` on the adapter's
  host worker and completion records `WakeSource::WasiComponent`; a Rust
  provider returns `RustPoll::Pending { wakeable }` and its `RustWake`
  callback signals `WakeSource::Rust` (host-bridge, never synchronous
  reentry);
- cancellation calls the external provider's `cancel_async` barrier (or
  component WIT `cancel(token)`) or `RustFuture::cancel` then drops the
  future, releasing the record; stale/late wakes are generation-fenced
  and ignored. Component reset cancels/drops in-flight calls and
  recreates the component instance/store.

There is no async flag on a row's runtime identity beyond the demand's
`is_async`, no `HostFamily`, no `__start`/`__yield`/`__take`/`__cancel`
suffix rows, and no family expansion. One row, one provider declaration,
one future id. The guest stays single-threaded on the engine thread:
provider/future host workers may use OS threads and signal wakes, but
never touch guest cells or linear memory. See [the host futures
bridge](host-futures.md) and [async and await](async.md).

The standard `http` package's rows live in its module tree and are
implemented by its declared WASI 0.3 component (`wasi:http` outgoing
handler) + `web-wasm` providers, so an embedder only chooses policy,
never implementation code ([providers](providers.md), [builtin and the
packages](packages.md)).
