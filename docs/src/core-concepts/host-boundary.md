# The host boundary

rut exists to be embedded. The host — a Rust program — composes and
compiles the program to one guest core-wasm module plus metadata,
converts that into the engine-neutral `EngineInput`, builds an engine
(wasmtime natively, wasmi in the browser) under a provider policy and
limits, and drives rut offer functions. The design rule for the whole
boundary: **the type system does the checking, not your bridge code.**
There is no argument re-parsing, no `as number`, no "trust-me"
coercion — a value crossing either direction is checked against a
reified shape, and a mismatch is a loud error naming both sides.

## The embedding model

```rust
// 1. compose + compile the program to one core-wasm module + metadata
let program = rut_driver::BundleBuilder::module("app", APP_SRC).build();
let compiled = rut_driver::Session::builder()
    .bundle(program)
    .build()
    .compile()?;
if !compiled.diags().is_empty() {
    eprint!("{}", compiled.render_diags());
    std::process::exit(1);
}

// 2. read provider targets and author the host policy (native providers
//    are default-denied; WASI defaults grant cli/clocks/random/http;
//    filesystem needs a preopen/grant and sockets an explicit grant)
let mut policy = rut_host::ProviderPolicy::new();
for t in compiled.provider_targets() {
    if t.kind == rut_driver::ProviderKind::Native {
        policy.allow_native(&t.package_name, t.package_hash, t.artifact_sha256)?;
    }
}

// 3. convert to EngineInput, build the engine, call offers, drive
let input = compiled.into_engine_input()?;
let mut engine = rut_wasmtime::Engine::builder(input)
    .provider_policy(policy)
    .limits(rut_host::Limits {
        fuel: 1_000_000,
        cancel_fuel: 1_000_000,
        heap_limit_bytes: Some(64 << 20),
    })
    .build()?;
let answer: i64 = engine.call_offer("compute", (41,))?;
engine.drive(rut_host::Wait::Block)?;
```

The program value is always source — composed in code, or parsed from a
packed source zip through the one wire door,
`rut_driver::Bundle::parse`
([the source zip](../reference/source-zip.md)).

## Host rows are declared in rut source, implemented by providers

A package's source spells its host rows like any other declaration —
`host` is a reserved word, legal only as the `host function` /
`host async function` linkage head:

```rut
// gfx/src/index.rut
export host function newCanvas(w: i32, h: i32) -> opaque;
export host function circle(h: opaque, x: f32, y: f32, r: f32) -> nil;
```

A host row is a package-internal demand regardless of visibility:
`export host function` joins the package's rut-facing import surface,
while a package-private host row still lays its demand and is callable
inside its own package. A provider implementation needs no `export` or
`public` on the rut side.

The package manifest declares **provider artifacts** — package-local
files under exact channel directories, selected by kind and target. The
portable default is a WASI 0.3 component (`kind: "wasi"`, target
`wasm32-wasip3`, channel `host/wasi/wasm32-wasip3/…`); `native` is the
trusted native-artifact exception and `web-wasm` the browser exception.
The declaration-only in-process row is the exact closed shape
`{ "kind": "rust", "abi": 1 }`: no target, artifact, imports, bytes, or
`provider.lock.json` entry; it may coexist only with `web-wasm` rows in
the same manifest and is supplied by the embedding Rust via
`rut_wasmtime::Engine::builder(input).rust_provider(provider)` or
`.rust_provider_for(package_hash, provider)` (see below). A native-lane
trusted host can still declare its dylib under the exact channel:

```jsonc
// gfx/rut.jsonc — trusted host + browser exception; a portable package
// would declare kind:"wasi" target:"wasm32-wasip3" with catalog v2 imports
{
  "name": "gfx",
  "version": "0.2.0",
  "host": {
    "providers": [
      { "kind": "native", "target": "x86_64-unknown-linux-gnu",
        "artifact": "host/native/x86_64-unknown-linux-gnu/libgfx_provider.so",
        "abi": 1 },
      { "kind": "web-wasm", "target": "wasm32-unknown-unknown",
        "artifact": "host/web-wasm/gfx.web.wasm", "abi": 1,
        "imports": ["browser:console"] }
    ]
  }
}
```

A provider's Rust crate depends on `rut-provider` (explicit imports, no
prelude) and declares its rows with the SDK:

```rust
use rut_provider::{provider, sync_row, opaque, Ret, RowOutcome};

provider!(package = "gfx", rows = [
    sync_row!(module = "index.rut", new_canvas: (i32, i32) -> opaque),
    sync_row!(module = "index.rut", circle: (opaque, f32, f32, f32) -> ()),
]);
```

The macro is target-specific: on the core lanes (native and `web-wasm`)
it expands the fixed ABI v1 exports (`rut_host_abi_v1`,
`rut_host_init_v1`, `rut_host_reset_v1`, `rut_host_alloc_v1`,
`rut_host_free_v1`, `rut_host_result_free_v1`, `rut_host_describe_v1`,
`rut_host_call_v1`, `rut_host_call_async_v1`, `rut_host_poll_async_v1`,
`rut_host_cancel_async_v1`, `rut_host_opaque_drop_v1`, plus exported
`memory` for wasm); on `wasm32-wasip3` it generates the `rut:provider/api`
component exports with `wit-bindgen` against the fixed
`rut:provider@1.0.0` WIT contract (`describe`/`call`/`call-async`/
`cancel`/`opaque-drop`, a `list<u8>` envelope and `outcome { status, refs,
payload }` — no raw provider memory or pointers); `async_row!` takes an
`async fn` handler on the p3 lane and keeps `AsyncPoll<T>` (including
`Poll` continuations) on the core lanes. Row types share one SDK grammar
(primitives, `str` → `RutStrHandle`, `bytes` → `RutBytesHandle`, `[T]` →
`RutArrayHandle<T>`, `map<K, V>` → `RutMapHandle<K, V>`, `opaque`, `()`,
tuples of 1–8, `?T`/`Option<T>` in params and returns) with exact handler
arity 0–8 on every lane. `on_opaque_drop` hooks fire exactly once when a live handle drops
(reset releases the still-live ids), and a row panic is a contained
FAILED/`TrapKind::Panic` outcome with no default panic
text/backtrace and never poisons reset (a trapped component Store is
recreated before the next call/reset). Provider descriptors are
spec-independent (package name + row hashes + shapes); **exact-`Spec`
binding** lives in the loader's demand records — the compiler emits
`HostDemandRow { package: Spec, … }` whose binding id hashes `(Spec,
RowHash)`, and the guest imports the uniform host row
`h{:08x}(args_ptr, args_len) -> i32`.

A `kind: "rust"` declaration is served by the native engine's typed
in-process `rut_host::rust::RustProvider` (`RustProvider::new(package)`
with `sync_row`/`sync_generic`/`async_row`/`async_generic` rows deriving
the same `RowSpec`/`row_hash` contract). Registration is explicit and
native-only: `Engine::builder(input).rust_provider(provider)` or
`.rust_provider_for(package_hash, provider)`;
`CompiledRun::rust_provider_targets()` enumerates `{ package_name,
package_hash, row_count }` for packages needing registration. Missing,
duplicate, ambiguous, or wrong-Spec registration fails boot loudly naming
the package/Spec; browser engines expose no Rust registration API,
validate rust declarations, and ignore them (using `web-wasm` for mixed
packages and failing boot when only rust covers a demand).

The load-time contract is loud and exact: a declared demand with no
matching selected provider (missing artifact, wrong target/ABI,
descriptor package name/row-hash/shape/async mismatch, missing exports or
component interface/signature, undeclared/denied capability import,
duplicate provider, non-component artifact under `kind: "wasi"`, or a
missing rust registration) fails boot naming the package `Spec`, kind,
target, and every affected row (locator, hash, `type_params`, `is_async`,
`params`, `ret`; never a count-only row error). Shapes format through
`rut_abi::shape::Shape`'s `Display` in rut spelling (for example `params
[i32, i32], ret i32`), never a raw Rust `Shape { nodes: … }` debug dump.
An undeclared extra row in a provider descriptor is refused too. There is
no static host-body injection API and no entry symbol field: the artifact
contract owns external provider loading, and rust rows ride the explicit
typed registration above.

## Selection, policy, and isolation

| host | selected kinds | policy |
|---|---|---|
| native (`rut-wasmtime`) | `wasi` preferred; `native` only by exact allowlist (target triple, `allow_native`); never `web-wasm`; `rust` declarations served only by explicit `rust_provider`/`rust_provider_for` registration | `ProviderPolicy::new()` grants `wasi:cli`/`wasi:clocks`/`wasi:random`/`wasi:http` on declared imports, denies `wasi:filesystem` until a preopen/grant, denies `wasi:sockets` until an explicit `grant_wasi_capability`, denies all `native` until `allow_native(package, spec_hash, artifact_sha256)` |
| browser (`rut-wasmi`/`rut-wasm`) | only `web-wasm` (target `wasm32-unknown-unknown`); `wasi` components, `native` rows, and `rust` declarations are validated but never loaded | default grants catalog v2 browser capabilities declared by manifests (`browser:console`, `browser:fetch`); `set_browser_grants`/`set_capabilities` replaces the allowed set while idle |

Every `wasi` component and `web-wasm` provider instantiates in its
**own** Store, separate from the runtime+guest Store, and the
`ProviderDriver` never holds a guest-Store borrow across a provider call.
A `wasi` component has no raw memory export and runs its component calls
on the native engine's host worker thread (sync `call` blocks only that
caller; async `call-async` settles via `WakeSource::WasiComponent`);
`web-wasm` is a core module with bounded exported memory; native
providers are loaded libraries invoked through fixed C signatures with a
host vtable (wake callback pointer) and exact result-block validation.
An in-process `rust` provider has no Store or artifact: its typed rows
run directly in the embedding process under the same single-threaded
guest discipline (host work may use threads, but never touches guest
cells). Host worker threads never share guest cells or linear memory.

## The crossing set

What may cross is a **compile-time property of the surface**, not a
runtime negotiation:

- **Parameters and returns**: every leaf a crossing element — the
  primitives, `str`, `bytes`, `opaque`, `[T]` where `T` crosses, and
  `map<K, V>` where `K` is an admitted map key (integer primitives,
  `bool`, `str`, `bytes`) and `V` crosses — with `?` one level deep over
  an element or a whole tuple, and tuples of 1..=8 elements. `HostValue`,
  `HostArgs`, and `HostRet` in `rut-host` are the typed Rust currency:
  copy leaves as their Rust primitives, `opaque` as `HostOpaque`, and
  `str`/`bytes`/`[T]`/`map<K, V>` as the shared handles `RutStrHandle` /
  `RutBytesHandle` / `RutArrayHandle<T>` / `RutMapHandle<K, V>`
  (`HostValue` also carries `Array`, `Map`, `Tuple`, and `Option` for
  generic tooling).
- **Tuples** cross field by field, which makes the error convention —
  `(value, err)` — a first-struct offer answer. The two channels stay
  distinct by law: a *returned* `err` is data the host reads and acts
  on; a *trap* (fault) arrives on the trap channel, never filling an err
  field.

Everything else — user structs, interface-typed values, closures, and
futures — stays inside the guest. A declaration that violates the set is
a compile error at the declaration, not a failed call at 2 a.m. A
polymorphic crossing seals its value in an erasure box
(`opaque(v)` at the call, `opaque::downcast::<T>` after), checked, never
silent — see [reified types](reified-types.md).

## The currency is checked records and shared handles

On the Rust side the boundary speaks `HostValue` over the shared
receiver-side handles in both directions (offers and host rows alike).
Owned `String`/`Vec<u8>` and `HashMap` are never boundary types: the four
handles are `Rc`-backed, single-thread (`!Send`/`!Sync`), read-only
snapshots whose `as_str`/`as_slice`/`slice`/`iter` borrow or share the
backing, while `.to_string()`/`.to_vec()` are the explicit owned copies.
The wire form is the self-describing normalized packet from
`rut-abi::packet`
(`PacketHeader { magic, version, status, payload_len, opaque_ref_count,
reserved, opaque_refs, payload }`): little-endian, alignment 4,
`status` = `OK=0`/`FAILED=1`/`CANCELLED=2`. Values encode scalars,
`str`/`bytes` as `len:u32 + bytes`, option as `present:u8 + payload`,
tuple/array as `len:u32 + elements`, map as `len:u32 + (key, value)*`,
and opaque as a global handle listed in `opaque_refs` (one pinned ref per
entry).

The external provider boundary has two hops — guest rut memory → host
Rust (`rut-host`) → provider artifact — and one hop for in-process
`kind: "rust"` rows and host-initiated `call_offer`. The law holds per
hop: each side keeps its own storage; the wire carries only encoded
bytes; the receiving side builds its own handles over its own local
backing buffer. No pointer, guest cell, or host allocation is shared
across a hop ([the value boundary](../reference/value-boundary.md)).

- **`HostOpaque`** is the one host-held opaque token: a global handle in
  the host's `OpaqueTable` with a generation fence and a private payload.
  Cloning retains; the last drop queues a release flushed at the engine
  boundary; a token used after reset returns `Err(Trap)`. Guest cells
  hold the same table's refcount through the runtime's `opaque_retain`/
  `opaque_drop` wrappers.
- **Provider opaque handles** are a separate layer: a provider-local
  `u32` (0 = null) translated by `ProviderDriver` into the global table
  with dedupe/refcount and pinned through packet/async lifetimes.
- **Result blocks (core lanes)**: a core-lane result-producing export
  returns a pointer to a **self-contained** block in provider memory: a
  16-byte little-endian header `{status:u32, reserved:u32 = 0,
  payload_len:u64}` followed by the raw payload (`OK` row-shape bytes,
  `FAILED` a bounded `TrapPacket`, `CANCELLED` empty). The core adapter
  validates the pointer (nonzero, 8-aligned, in-bounds, payload ≤ 256
  MiB), copies the block, and frees it with `rut_host_result_free_v1`
  exactly once for a validated block, then returns a normalized
  `ProviderOutcome { status, refs, payload }` across the host seam. A
  `wasi` component returns the WIT `outcome { status, refs, payload }`
  record directly through the canonical ABI (the same status/payload
  codec, no pointers or provider memory). `ProviderDriver` translates
  local opaque handles into a `PacketHeader` packet. Payloads are
  self-contained — there is no NEED_MORE/out-cap replay.
- **`TrapPacket`** (v2): fixed 48-byte header `{kind, flags,
  site_present, site_module, site_span_start, site_span_end, site_line,
  site_col, message_len, module_count, module_bytes_len, frame_count}` +
  module table `[{off, len}]` + module UTF-8 paths (≤ 512 B each) +
  message (≤ 16 KiB UTF-8-boundary truncated) + frames
  `[{module_idx, line, col}]` (≤ 64, keep first, drop trailing); max
  encoded 51 000 bytes (TRUNCATED flag on message/module/frame
  truncation), always below 64 KiB. Faults, result blocks, and fetch
  errors all share this one schema; no source text or function-name pool
  rides in it.

## Wrapping host state: wrapper structs

`opaque` carries the native handle and a rut struct wraps it — the
wrapper struct is the ONE native-record shape, ordinary source the
compiler can see and optimize around:

```rut
struct Canvas {
    h: opaque;
    function circle(self, x: f32, y: f32, r: f32) -> nil {
        canvas_circle(self.h, x, y, r);
    }
    function hits(self) -> i32 { return canvas_hits(self.h); }
}
```

Every method is exactly one host call — the same crossing any direct
row would have paid — but the wrapper can also carry body methods,
validation, and convenience the provider never needed to know about.
Host resources die deterministically: the guest box's refcount drop
queues the opaque release, and the provider drops its local resource at
the host boundary / provider reset.

## No re-entrancy

A host row never calls back into the guest. The `ProviderDriver` reads
the packed args packet via the engine's `GuestMemory` adapter during the
host call, validates shapes, serializes `str`/`bytes`/`[T]`/`map<K, V>`/
opaque into the provider's args envelope, invokes the provider export (a core call or the
component `call`/`call-async` on its host worker), and returns a token
(sync) or host-future handle (async). A provider that returns `Future<T>` delivers completion through the host-future table
and a later engine poll turn; it never re-enters the guest call stack.
A trap/fault raised by a provider is a result block the guest adopts as
an ordinary language fault (or a terminal host trap for protocol
violations), preserving the guest's backtrace.

## What was deliberately left out

No C ABI mirror of rut records. There is no `register_struct`, no
`size_of`, no pointer mirroring of record layouts: records are slot
arrays internal to the guest, and a host sees them only through the
checked crossing and the JSON-style codec surface. The few bytes you
give up to the checked boundary buy the property that makes embedding
pleasant — every mismatch is a named, typed, load-time diagnostic
instead of a runtime mystery.

The full details live in the reference: [embedding and native
modules](../reference/embedding.md), [the value boundary and
handles](../reference/value-boundary.md), [host functions](../reference/host-fns.md),
and [providers — manifest, ABI, and build](../reference/providers.md).
