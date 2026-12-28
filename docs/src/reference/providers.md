# Providers — manifest, ABI, and build

Host rows are declared in rut source (`host function` / `host async
function`); their implementations are either **package-local provider
artifacts** declared in the package manifest — a **WASI 0.3 component**
(`kind: "wasi"`, the portable default), a trusted-host **native library**
(`kind: "native"`), or the browser **core wasm** exception (`kind:
"web-wasm"`) — or a declaration-only in-process row `{ "kind": "rust",
"abi": 1 }` whose `rut_host::rust::RustProvider` the embedding binary
registers on the native engine builder. Artifacts are built with
`rut-provider`, committed under the package's `host/<channel>/`
directories, and loaded by the host under policy. There is no static
host-body injection API and no per-row `entry` symbol field.

The provider boundary has exactly **two artifact shapes**: the core C
ABI (`native` dylibs and `web-wasm` core modules) and the component ABI
(`wasi` WASI 0.3 components implementing the fixed `rut:provider@1.0.0`
WIT contract). Both adapt into one host-internal `ProviderOutcome` seam
owned by `ProviderDriver`; guest-visible host-row semantics do not depend
on the lane.

## Manifest grammar (`host.providers`)

The manifest data carrier is `rut_compiler::Manifest`; grammar
validation/rendering lives in `rut-driver`'s manifest module. `host` is
optional and allows exactly one key: `providers`.

```jsonc
// pkgs/ink/rut/rut.jsonc
{
  "name": "ink",
  "version": "0.2.0",
  "host": {
    "providers": [
      { "kind": "wasi", "target": "wasm32-wasip3",
        "artifact": "host/wasi/wasm32-wasip3/ink.wasi.wasm", "abi": 1,
        "imports": ["wasi:cli", "wasi:clocks", "wasi:random"] },
      { "kind": "web-wasm", "target": "wasm32-unknown-unknown",
        "artifact": "host/web-wasm/ink.web.wasm", "abi": 1,
        "imports": ["browser:console"] }
    ]
  }
}
```

Rules:

- `kind` is exactly `"wasi" | "native" | "web-wasm" | "rust"`
  (`ProviderKind` in `rut-abi`).
- Targets are exact and never conflated:
  - `wasi`: only `"wasm32-wasip3"` — a WASI 0.3 Component Model
    component. Preview1 (`wasm32-wasip1`) and every other wasi target
    are refused as unknown/absent inputs (there is no preview1 lane and
    no compatibility path).
  - `web-wasm`: only `"wasm32-unknown-unknown"`.
  - `native`: a canonical rustc target-triple spelling (lowercase
    ascii/digits/underscore/hyphen, 2–4 segments, no `/`, `..`, or
    whitespace) equal to its artifact channel directory segment.
  - `rust`: declaration-only `{ "kind": "rust", "abi": 1 }` — exact
    closed shape with no `target`/`artifact`/`imports`/`entry`/`url`/
    `path` or other field, no file under `host/` (`host/rust` is not a
    channel and files there are refused), no `provider.lock.json` entry,
    duplicate rust rows refused, and rust may coexist only with
    `web-wasm` (never `wasi`/`native` in the same manifest).
- Every row is syntax/channel/path validated on every host, independent
  of selection. Duplicate `(kind, target)` rows are rejected.
- `artifact` is a package-relative regular file inside the owning package
  root under the exact canonical channel:
  - `host/wasi/wasm32-wasip3/...`
  - `host/web-wasm/...`
  - `host/native/<target-triple>/...`

  Absolute paths, `..`, symlink escapes, wrong channel/target, and files
  outside the owning package are rejected. `rust` rows declare no
  artifact.
- `imports` is optional (omitted = deny-by-default except the implicit
  `rut:provider_api` module on core lanes). Entries must be names from
  the catalog v2 capability list in `rut-abi::capabilities`. `wasi` rows
  declare catalog v2 WASI package groups only; `web-wasm` rows declare
  browser groups only; `native` rows must not declare imports (native
  code is trusted host code); `rust` rows have no imports field. A WASI
  component's actual WIT imports must each map to a declared package
  group; an unknown, undeclared, or ungranted import fails boot loudly
  naming the package `Spec` and import.
- No `entry`, priority, preference, `glue`, or per-target-list fields.
- Unknown keys inside `host`/a provider row are loud manifest errors.

### Capability catalog v2

The one table lives in `rut-abi::capabilities`. The preview1 capability
catalog and its `wasi_snapshot_preview1` symbol allowlists are deleted;
preview1 names (`wasi:stdio`, `wasi:proc`, `wasi:fs`) are unknown and
refused.

- **WASI 0.3 component package groups** (`wasi` rows only):
  - `wasi:cli` — stdin/stdout/stderr, args/environment, exit and
    terminal controls
  - `wasi:clocks` — monotonic/wall clock and timezone
  - `wasi:random` — random and insecure-random generators
  - `wasi:filesystem` — filesystem types and preopens (requires an
    explicit `preopen` or `grant_wasi_capability`)
  - `wasi:sockets` — network sockets (requires an explicit
    `grant_wasi_capability`)
  - `wasi:http` — HTTP types, handlers and the outgoing handler
    (default-granted, the same default-access posture as browser
    `fetch`; TLS/DNS/HTTP stay host-side)

  A component imports WIT interfaces under these packages (for example
  `wasi:cli/stdout`, `wasi:filesystem/types`,
  `wasi:http/outgoing-handler`); every imported package must be declared
  in the manifest row and granted to that exact `(package, Spec)`.
- **Browser fixed imports** (`web-wasm` only, implemented by `rut-wasm`'s
  `CapabilityHost`):
  - `browser:console` — `rut:console.log(ptr:i32, len:i32)` and
    `rut:console.error(ptr:i32, len:i32)`; decode UTF-8 lines into the
    session output capture (`RunResult.lines`) and forward to the
    console sink.
  - `browser:fetch` — `rut:fetch.start(method_ptr, method_len, url_ptr,
    url_len, headers_ptr, headers_len, body_ptr, body_len) -> i32`,
    `status(id) -> i32`, `fetch_result_len(id) -> i64`,
    `fetch_take(id, out_ptr, out_cap) -> i32`, `cancel_fetch(id)`.
    `RutFetchStatus`: 0 pending, 1 ready, 2 failed, 3 cancelled, negative
    invalid/stale. `RutFetchTakeStatus`: `OK=0`, `NEED_MORE=1`,
    `FAILED=2`, `PENDING=3`, `INVALID=-1`. Capacity is prechecked before
    any consume/write; response bytes are host-side copies so NEED_MORE
    never re-executes a fetch; a pending or untaken terminal id cancelled
    becomes CANCELLED (retaining the id until take, presenting a FAILED
    `TrapKind::Cancelled` packet). `start` returns a positive
    generation-tagged id or a negative error (`-1` invalid, `-2` no
    capacity, `-3` denied). Request headers packet:
    `{count:u32, (name_len:u32,name,value_len:u32,value)*}`; response
    packet: `{status:u32, headers same, body_len:u32, body}` (all
    little-endian). A pending fetch is registered as a per-future wake
    source (`fetch_by_fut` / `BrowserFetch(id)` in `rut-wasmi`); promise
    resolution writes only the generation-fenced table and wakes the turn
    driver, never synchronously re-entering `RutEngine`/wasmi or the
    provider. The next engine turn polls the provider's stored
    `AsyncPoll::Poll` continuation (the SDK driver below), and a terminal
    `fetch_take` consumes and removes the id from the wake map. Provider
    future cancel/reset/drop drains the mapped ids and calls
    `CapabilityHost::fetch_cancel` for each, aborting pending browser
    fetches instead of leaking them; no busy poll loop is built for fetch
    and no new ABI entry exists.

`browser:dom`/`browser:webgpu` are not in the catalog. Any undeclared,
unknown, or ungranted import fails provider boot before execution.

## Identity: `Spec`, `RowHash`, `HostBindingId`

- **`Spec`** is the package content key: package name + fingerprint
  computed by the driver over the package's own manifest, `src/**`, and
  every declared provider file's path + bytes (never embedded dep
  manifests). Changing a provider artifact changes `Spec`, the lock
  digest, and the registry zip sha256. Pure-rut packages keep the
  manifest+`src/**` identity.
- **`RowHash`** = `rut_abi::provider::row_hash(RowSpec { package_name,
  module_path, leaf, type_params, params, ret, is_async })` — spec- and
  provider-independent. `module_path` is the module file path under
  `src/` (`index.rut`, `a/b.rut`, `a/b/index.rut`), the same value
  `ModuleTree::module_path` spells. `ret` is the answer-only inner `T`
  (never `Future<…>`); generic rows prepend `type_params` type-id leaves
  encoded as `Shape::elem(TY_U32)` to `params` and to the hash. One
  shared encoder (`rut_abi::provider::{encode_descriptor, row_hash}`) is
  used by both the compiler's demand generation and the SDK metadata —
  no second implementation.
- **`HostBindingId`** = `u32(hash(Spec, RowHash))`, assigned with a
  program-wide collision check in `Compilation::emit_wasm`; the guest
  import field is spelled `h{:08x}` (8 lowercase hex digits).
- Provider descriptors carry only ABI version, package name, and rows
  `{row_hash, type_params, params_shape, ret_shape, is_async}` — **no
  `Spec`**. The loader owns exact-`Spec` binding:

```text
HostDemandRow {
  package: Spec, package_name: String, module_path: String, leaf: String,
  row_hash: u64, binding_id: u32, type_params: u32,
  params: Vec<Shape>, ret: Shape, is_async: bool,
}
```

Every compiled demand must match one descriptor row for the owning
package `Spec` one-for-one (no missing/extra/duplicate hashes or shape/
async drift). `builtin`/intrinsic-linkage rows (`reflect_*`, `StackTrace`,
`Weak`, codec, launchers) are lowered to `rut:runtime` calls and never
appear as provider demands. Provider descriptor `package` name must
equal the owning package name; a provider cannot be injected for a
package that did not declare one.

## Provider artifact shapes and contracts

`rut-abi::provider` and `crates/rut-abi/wit/rut-provider.wit` are the
closed contracts; `rut-provider` is the authoring SDK with explicit
imports (no prelude) that re-exports the wire types and generates the
fixed exports for whichever lane the crate target builds:

```rust
use rut_provider::{provider, sync_row, async_row, opaque, Ret, RowOutcome};

provider!(package = "myhost", rows = [
    // module = module file path under src/ (root "index.rut")
    sync_row!(module = "index.rut", ping: (i32) -> i32),
    sync_row!(module = "index.rut", store_new: () -> opaque),
    async_row!(module = "net/index.rut", fetch: (str) -> str),
    // generic row: type_params n prepends n TY_U32 type-id leaves to
    // params/hash; handler takes concrete args only
    sync_row!(module = "net/index.rut", type_params = 1,
              pick: (u32, i32) -> i32),
]);
```

`provider!` branches on the crate target:

- `native` (host triple) and `wasm32-unknown-unknown` (`web-wasm`) keep
  the core C-ABI exports below; async handlers return `AsyncPoll<T>` and
  resolve with `resolve_async`/`current_fut_id` or a `Poll` continuation.
- `wasm32-wasip3` (`target_os = "wasi"`, `target_env = "p3"`): the
  component lane, generating the `rut:provider/api` exports with
  `wit-bindgen` against `rut-abi`'s WIT contract. `sync_row!` keeps its
  signature; `async_row!` expects an `async fn` handler returning
  `RowOutcome<T>` (or a future resolving to it) — the macro decodes args,
  awaits the handler, and returns the encoded `outcome`. There is no
  preview1 wasi branch.

A row handler returns `RowOutcome<T>` (`Ok(Ret) | Failed(Trap) |
Cancelled`); on the core lanes an async handler returns `AsyncPoll<T>`
(`Ready(RowOutcome<T>) | Pending | PendingUnwakeable |
Poll(continuation)`) and either resolves later with `resolve_async`
using `current_fut_id()` or hands the SDK a re-poll continuation with
`Poll`. `opaque()` mints provider-local handles (`Opaque(u32)`, 0 =
null) dropped through `opaque_drop` (component `opaque-drop`).

### Core ABI v1 (`native` + `web-wasm`)

`provider!` emits: `rut_host_abi_v1`, `rut_host_describe_v1`,
`rut_host_init_v1`, `rut_host_reset_v1`, `rut_host_alloc_v1`,
`rut_host_free_v1`, `rut_host_result_free_v1`, `rut_host_call_v1`,
`rut_host_call_async_v1`, `rut_host_poll_async_v1`,
`rut_host_cancel_async_v1`, `rut_host_opaque_drop_v1` — plus exported
`memory` on wasm.

#### Async continuation (`AsyncPoll::Poll`)

On the core lanes, the public SDK enum carries one continuation variant,
with no change to the ABI v1 wire (`rut_host_poll_async_v1` signature,
result-block protocol, and fetch imports are unchanged):

```rust
pub enum AsyncPoll<T> {
    Ready(RowOutcome<T>),
    Pending,
    PendingUnwakeable,
    Poll(Box<dyn FnMut() -> AsyncPoll<T> + Send + 'static>),
}
```

Contract:

- `AsyncState` gains `Polling(Box<dyn FnMut() -> RowCallResult + Send>)`:
  the SDK adapts the user closure so `Ready` becomes the encoded
  `RowCallResult`, `Pending` keeps the same continuation, `Poll(next)`
  replaces it, and `PendingUnwakeable` drops it and moves the state to
  `PendingUnwakeable`.
- `async_row!`'s `call_async` stores `Poll(cont)` as `AsyncState::Polling`
  for `fut_id` and returns `Ok(())`. The initial `call_async` does **not**
  execute the continuation inline; the host's eager first `poll_async`
  invokes its first step. `Ready` is stored as `Done` with the result
  block immediately available; `Pending` and `PendingUnwakeable` behave as
  before.
- `poll_result_block(fut_id)` is the single driver behind both wasm
  `rut_host_poll_async_v1` and native polling. It takes the state out
  under the `async_map` lock and, for `Polling(mut f)`, **releases the lock
  before invoking `f()`** (never holding the state lock across provider
  closure execution). Each `poll_async_v1` call re-invokes the stored
  continuation until it returns `Ready` (encodes the result block once and
  the future id is released — the result block is produced once),
  `Pending` (the same continuation is reinserted and null is returned),
  `PendingUnwakeable` (state becomes `PendingUnwakeable`, null returned),
  or a replacement `Poll(next)` (the nested continuation is adapted and
  stored, null returned). `Done` produces the existing result block;
  `Pending`/`PendingUnwakeable` reinsert and return null.
- `resolve_async(fut_id, outcome)` accepts `Pending`, `PendingUnwakeable`,
  and `Polling`, drops any stored continuation, stores `Done`, and wakes
  the host exactly as before; an unknown or already-`Done` id returns
  false. `cancel_async_id(fut_id)` removes and drops the state, including
  any continuation, and stays idempotent.
- `Poll` is legal on native providers too and uses the same state machine.
  Native `start_async_row` still registers the native wake for
  `Pending`/`Polling` as today. Cancellation, drop, and provider reset drop
  the stored continuation.
- No ABI/wire change: the result block status/payload framing, the
  `rut_host_call_async_v1`/`rut_host_poll_async_v1`/`rut_host_cancel_async_v1`
  signatures, and the capability imports remain as listed below.

#### Fetch terminal helper (`rut-provider::fetch`)

`rut_provider::fetch` exposes one reusable wasm-side terminal poll helper
so providers never hand-roll the fetch `status`/`take`/decode transition:

```rust
pub enum FetchPoll {
    Pending,
    Response {
        status: u32,
        headers: Vec<(String, String)>,
        body: Vec<u8>,
    },
    Failed(String),
    Cancelled,
    Invalid,
}
pub fn poll_fetch(id: i32) -> FetchPoll;
```

`poll_fetch` consults `status`, treats pending as `FetchPoll::Pending`,
invalid/stale as `FetchPoll::Invalid`, and for a terminal id reads
`result_len`, allocates with a capacity-checked `take` that loops only on
`NEED_MORE` up to a 16 MiB cap, performs the terminal `take` once
(consuming/releasing the id), and decodes a `Ready` response packet through
`rut_abi::capabilities::decode_response`. `Failed`/`Cancelled` decode the
`TrapPacket` message with the shared capability packet helpers, using the
fixed `"fetch failed"` / `"fetch cancelled"` fallbacks when no message is
present; a cancelled trap kind maps to `Cancelled`. Oversized or malformed
packets map to `Failed` (cancelling the id), and every provider must use
this helper for fetch transitions (for example the `http` `web-wasm`
provider's `http_send` continuation).

### Component ABI (`rut:provider@1.0.0`, `wasi`)

Every WASI provider is a WASI 0.3 Component Model component implementing
one fixed, generic interface — dynamic row dispatch by hash/shapes, never
per-row WIT generation — owned by `rut-abi` at
`crates/rut-abi/wit/rut-provider.wit` and shared by the provider SDK,
component validator, and host adapter:

```wit
package rut:provider@1.0.0;

interface api {
  record outcome {
    status: u8,          // ProviderResultStatus: OK / FAILED / CANCELLED
    refs: list<u32>,     // provider-local opaque handles
    payload: list<u8>,   // shared value codec bytes / trap packet
  }

  describe: func() -> result<list<u8>, string>;
  call: func(row-hash: u64, args: list<u8>) -> outcome;
  call-async: async func(token: u32, row-hash: u64, args: list<u8>) -> outcome;
  cancel: func(token: u32) -> result<_, string>;
  opaque-drop: func(local: u32) -> result<_, string>;
}
```

Contract:

- `describe` returns the exact existing descriptor framing
  (`rut_abi::provider::encode_descriptor`: version 1, package name, rows
  `{row_hash, type_params, params_shape, ret_shape, is_async}`), so the
  one-for-one exact-`Spec` row check in `ProviderDriver` is unchanged.
- `call` handles `is_async = false` rows; `args`/`outcome.payload` use
  the existing shared value codec; `outcome.refs` are provider-local
  opaque handles translated through the existing `OpaqueTable` rules.
- `call-async` handles `is_async = true` rows. The `ProviderDriver`
  generation-tagged host-future id is passed as `token`; the component
  runs a standard WASI 0.3 async component call and returns the terminal
  `outcome` when ready. `wasi:http`/`wasi:sockets` I/O is driven by the
  host WASI runtime; the component export interface has no `pending`
  polling loop.
- `cancel(token)` is the provider-side cancel barrier for an in-flight
  async call: the host adapter invokes it on guest cancel and drops/
  cancels the component task; the provider SDK drops the future and
  releases resources, and the host settles the host future as Cancelled.
- `opaque-drop(local)` matches the existing `opaque_drop` lifecycle.
- There is no provider `reset` export: reset cancels all in-flight calls
  and recreates the component Store/Instance from the compiled component.
  Row/opaque state is per-instance and `ProviderDriver` clears its opaque
  table on reset; a component must be stateless across reset (all
  persistent state lives in opaque handles).
- The Component Model canonical ABI copies `list<u8>`/strings/records
  across the boundary. A component never exports raw linear memory to the
  host and the host never reads or writes provider memory through
  pointers.
- The validator (`rut-wasmcheck::validate_component_provider` with
  `WasiP3ProviderExpectations`) accepts component-model + async features
  with GC/SIMD/threads/memory64 refused, requires the exact exported
  `rut:provider/api` interface (the `outcome` record and all five
  functions with exact signatures), and accepts only imported WASI
  interface instances whose package is declared and granted. A core
  module under `kind: "wasi"` is rejected at boot.

### Per-target signatures (core lanes)

Wasm32 signatures use `i32` pointers/sentinels; native signatures use
out-params and target-width pointers (`#[repr(C)]`, exact table in
`rut-abi::provider`):

- `rut_host_abi_v1` → `1`
- `rut_host_init_v1` (wasm: none; native:
  `(api: *const RutHostApiV1) -> i32`) → `0` ok, negative failure; trap =
  boot failure
- `rut_host_reset_v1` → `0` ok / negative failure; trap = reset failure
- `rut_host_alloc_v1(len)` → nonzero provider-memory pointer (0 only on
  OOM/failure)
- `rut_host_free_v1(ptr, len)` → `0` ok / negative
- `rut_host_result_free_v1(ptr)` → `0` ok / negative; called exactly once
  on every validated result block
- `rut_host_describe_v1` → result block ptr (wasm) / out-param (native)
  whose OK payload is the descriptor framing:
  `{version:u32, package_name_len:u32, package_name_utf8, row_count:u32,
  rows:[{row_hash:u64, type_params:u32, params_len:u32, params_shape_bytes,
  ret_len:u32, ret_shape_bytes, is_async:u8}]}`
- `rut_host_call_v1(row_hash, args_ptr, args_len)` → nonzero result
  block ptr (OK/FAILED/CANCELLED); `0`/negative/trap = host synthesizes a
  FAILED trap result (never PENDING)
- `rut_host_call_async_v1(row_hash, args_ptr, args_len, fut_id)` →
  `0` future registered/running; negative = immediate startup failure
  (host creates a terminal FAILED host future); host pre-registers the
  generation-tagged `fut_id` before the call so an early wake is
  accepted
- `rut_host_poll_async_v1(fut_id)` → `0` = PENDING/RUNNING (the only zero
  meaning; for a stored `Polling` continuation the SDK re-invokes it on
  every call and returns `0` while it remains pending); `>0` = terminal
  result-block ptr (future id released); `<0` = fatal/malformed (host
  synthesizes terminal FAILED trap, id treated released)
- `rut_host_cancel_async_v1(fut_id)` → `0` cancelled/released or
  unknown (idempotent barrier); negative error; trap = reset failure
- `rut_host_opaque_drop_v1(local)` → `0` dropped or unknown; negative
  error; trap = reset failure

Native vtable `RutHostApiV1 { version: u32, userdata: *mut c_void, wake:
extern "C" fn(*mut c_void, u32) -> i32 }` (`wake` returns 0 accepted /
negative invalid). Wasm imports `rut:provider_api.wake(fut_id: i32) ->
i32` plus declared capability modules.

### Result blocks and packet format (core lanes)

Core-lane result-producing exports return a pointer to a
**provider-allocated result block** in provider memory (`wasi` components
return the WIT `outcome` record — the same status/payload codec, no
pointer):

- Wasm: nonzero positive `i32` offset below 2 GiB, ≥ 16, within the
  exported memory, 8-aligned. Provider memory must declare a maximum
  ≤ 32768 pages (2 GiB; missing max rejected; build recipe passes
  `-C link-arg=--max-memory=2147483648`).
- Native: non-null 8-aligned `*mut u8`, header readable,
  `payload_len <= MAX_PROVIDER_RESULT_BYTES = 256 MiB`.

Header (16 bytes little-endian): `{status: u32, reserved: u32 = 0,
payload_len: u64}`; payload follows at +16. `ProviderResultStatus`:
`OK=0`, `FAILED=1`, `CANCELLED=2`. The payload is self-contained:

- `OK` → raw row-shape bytes (no shape tags; field order from the row
  declaration; scalars little-endian, `str`/`bytes` as `len:u32 + bytes`,
  option as `present:u8 + payload`, tuple/record/array as `len:u32 +
  elements`, opaque as a provider-local handle);
- `FAILED` → a `TrapPacket`;
- `CANCELLED` → empty (a sync `CANCELLED` maps to a FAILED trap kind
  `Cancelled`; never a cancelled success).

The core-ABI adapter (native or web-wasm) validates/copies the block,
decodes status-dependently, and frees the block via
`rut_host_result_free_v1` **only** for a validated nonzero in-bounds
block (null/out-of-range synthesizes a missing-block failure without
calling free). The adapter returns a normalized `ProviderOutcome {
status, refs, payload }` across the host seam — no raw pointer or
`result_free` call crosses into `ProviderDriver`, and the component
adapter returns the canonical-ABI `outcome` directly.
`ProviderDriver` translates provider-local opaque handles in `refs` to
global ones and normalizes the outcome into a `PacketHeader` packet. A
free failure/nonzero status or a malformed pointer/status is a loud
protocol trap (`ProviderProtocol`/`ProviderResetRequired`) raised only
after the guest call returns, then the engine runs ordered
teardown/recreate. A guest token/packet is normalized to
`PacketHeader` (`rut-abi::packet`):

```text
magic: u32, version: u32 = 1, status: u32 (OK=0/FAILED=1/CANCELLED=2),
payload_len: u32, opaque_ref_count: u32, reserved: u32 = 0,
opaque_refs: [u32; opaque_ref_count], payload: [u8; payload_len]
```

Opaque occurrences are pinned once per header entry; decode transfers
pins exactly once; failure/release paths drop them exactly once.

### Trap/trap-free rules

Core-lane export traps map as: sync `call` trap → synthesized FAILED
result block; `call_async` trap → immediate terminal FAILED future;
`poll_async` trap → terminal FAILED result; `init`/`describe`/`reset`/
`opaque_drop`/`result_free`/`free` trap or nonzero free status → loud
boot/reset failure. The SDK confines native panics with `catch_unwind`
(native providers build `panic=unwind`; no unwinding across FFI) and
returns statuses; a wasm trap has no unwinding panic. On the component
lane, a `call`/`call-async` trap or panic maps to a FAILED `outcome`
(the existing trap/result normalization); component compile,
instantiation, import/export signature, or ungranted/unknown-import
failures are loud boot failures naming the package `Spec`; worker/cancel/
reset failures map to the existing reset-required rules, and reset
recreates the component instance.

## Loading, selection, and policy

`ProviderPolicy` in `rut-host` is the one policy home:

```rust
let mut policy = ProviderPolicy::new();
policy.grant_wasi_capability(package, spec_hash, capability)?;
policy.preopen(package, spec_hash, host_path, guest_path)?;
policy.allow_native(package, spec_hash, artifact_sha256)?;
policy.set_browser_grants(&[rut_abi::Capability::BrowserConsole])?;
```

- **Native engine (`rut-wasmtime`)**:
  - `wasi` providers are WASI 0.3 components and are allowed under
    `ProviderPolicy::new()`'s default grants (`wasi:cli`,
    `wasi:clocks`, `wasi:random`, `wasi:http`). `wasi:filesystem`
    requires an explicit `preopen` (or `grant_wasi_capability`);
    `wasi:sockets` requires an explicit `grant_wasi_capability`. A
    component's actual WIT imports must each be declared by the manifest
    row and granted to that exact `(package, Spec)` — unknown,
    undeclared, or ungranted imports fail boot naming the package `Spec`
    and import. Both sync and async (`call`/`call-async`) rows are
    supported; the component adapter drives async calls on its host
    worker under `WakeSource::WasiComponent`. `wasi` wins if both `wasi`
    and `native` exist and are allowed.
  - `native` providers are **default-deny**, allowed only by exact
    `(package, Spec hash, artifact sha256)` allowlist entry
    (`allow_native`; CLI repeatable `--allow-native-provider <package>`
    resolves exact Spec/sha from the bundle). Native artifacts are
    extracted via memfd/`/proc/self/fd` on Linux (no scratch file) or a
    private 0700 temp dir on macOS/Windows, digest-checked before load,
    `RTLD_LOCAL`, cleaned up on reset/unload. Native/`rust` are explicit
    trusted-host exceptions; the portable default is the WASI 0.3
    component.
  - `rust` rows are declaration-only, in-process, and native-only:
    `rut_wasmtime::Engine::builder(input).rust_provider(provider)` or
    `.rust_provider_for(package_hash, provider)` joins the exact-`Spec`
    boot check (`Compiled::rust_provider_targets()` /
    `EngineInput.rust_declarations`, no bytes). Missing, duplicate,
    ambiguous, injected, wrong-name, or missing-extra/mismatched rows
    fail boot loudly naming the `Spec`, with no fallback to
    `wasi`/`native`; no `ProviderPolicy` allowlist/sha gate applies to
    trusted in-process rust code. `rut run` has no registration door and
    fails boot on a rust-declared demand with the missing-registration
    error naming package/`Spec`/row count.
  - `web-wasm` is never loaded natively.
- **Browser engine (`rut-wasmi`/`rut-wasm`)**: validates every manifest
  row, selects/loads **only** `web-wasm` (never `wasi` components or
  `native`). Default grants include catalog v2 browser capabilities
  declared by manifests (`browser:console`, `browser:fetch`);
  `RutEngine::set_capabilities` replaces the global allowed set for
  mounted web-wasm packages while idle. `rut-wasmi`/`rut-wasm` expose no
  Rust registration API and never load rust; `rust` declarations are
  validated and ignored (a mixed `rust` + `web-wasm` package selects
  `web-wasm`, while a rust-only demanded package fails browser boot
  loudly missing a `web-wasm` provider). Other non-web rows are ignored
  (never fail browser boot); only a demanded row lacking a matching
  selected `web-wasm` provider or a capability denial fails boot.

Policy validation rejects grants/preopens for unknown packages/Specs. A
grant for a component that does not import the capability is harmless,
but a declared import without a grant is a boot refusal. Boot checks the
descriptor row set against the compiled demands for the exact `Spec`
(one-for-one) before any row body runs. Providers are isolated: each
`web-wasm` provider has its own Store/Memory, each `wasi` component its
own Store and component instance (no raw provider memory export), and
the driver never holds a guest-Store borrow across a provider call. The
component adapter's host worker is a host-owned thread (tokio/component
async executor) driving sync `call` (blocks only the caller until the
normalized outcome returns) and async `call-async` (returns immediately;
completion records the outcome, marks `WakeSource::WasiComponent`, and
wakes the engine); `cancel` invokes WIT `cancel(token)` and cancels/drops
the component task; `opaque_drop`/`describe`/`reset` dispatch to the
worker (reset cancels/drops tasks and recreates the Store/instance); the
guest thread never blocks on WASI I/O. Un-wakeable async rows
(`PendingUnwakeable`, or a running record with zero wake sources) are
refused/boot-rejected: `drive` returns `Unwakeable`, and the top-level
driver turns it into a terminal `UnwakeablePending` trap + ordered reset.

**Single-threaded guest, host worker threads allowed.** Provider
adapters — native provider workers, the WASI component adapter's host
worker, browser callbacks, and embedder Rust — may run on OS threads;
these are host implementation threads, not rut language threads. The
guest remains single-threaded on its one engine thread with one linear
memory, one funcref table, one runtime stack, and cooperative futures;
host worker threads never read or write guest cells or linear memory and
cross only through host-future records, wake callbacks, result tokens,
and the engine's driving thread. A core-lane wasm provider's
`AsyncPoll::Poll` continuation is provider code re-entered by the engine
thread inside `poll_async`, never by a worker thread. Guest and provider
wasm artifacts stay within the portable feature set (no wasm threads,
atomics, shared memory, SIMD, or GC); wasi components stay within the
component validator's feature set (component-model + async; GC/SIMD/
threads/memory64 refused).

## Build lane and source layout

Provider artifacts are committed build outputs under the package:

```text
pkgs/ink/
├── rut/                         # the package directory
│   ├── rut.jsonc                # host.providers declares the artifacts
│   ├── src/…
│   └── host/
│       ├── wasi/wasm32-wasip3/ink.wasi.wasm
│       └── web-wasm/ink.web.wasm
└── host/                        # the provider source crate (names it rut-ink)…
```

Conventions:

- Artifacts live **only** inside the package directory under
  `host/<channel>/…` (`pkgs/<name>/rut/host/...` for repo packages).
- Provider source crates are either the repo-layout sibling
  `pkgs/<name>/host/` (used by `pkgs/ink`, `pkgs/http`) or, for any other
  package directory, its `<package-dir>/provider/` crate (examples/test
  fixtures; never `<package-dir>/host/`). `examples/06-github-viewer-cli/
  rgh_host` uses `rgh_host/provider/`.
- Workspace members (root `Cargo.toml`): `crates/*`, `pkgs/*/host`,
  `examples/*/*/provider` / fixture provider dirs added by the final
  integration step; fixture provider crates live under
  `crates/rut-testkit/tests/data/provider-fixtures/<pkg>/provider/` with
  a shared helper crate `crates/rut-fixture-behavior`.
- `web-wasm` core modules use MODULE flags (own exported `memory`, max
  32768 pages, no import-memory) from `scripts/wasm-flags.env`; runtime
  core uses RUNTIME flags; guest uses GUEST flags — never share
  import-memory flags between runtime and providers. WASI components use
  a distinct component build recipe (`cargo build --release --locked
  --target wasm32-wasip3` with deterministic remap/strip flags; no core
  `--no-entry`/`--export-memory`/`target-cpu=mvp` core flags). Native
  providers ignore memory flags.

The command is:

```sh
rut provider build [--check] [--workspace] [--root <dir>] [<package-dir>...]
```

It reads manifest rows, cargo-builds the source crate for each declared
target (`wasm32-wasip3` component for `wasi`, `wasm32-unknown-unknown`
core module for `web-wasm`, host triple cdylib for `native`), copies the
artifacts to their declared channel paths, and validates them through
`rut-wasmcheck`: `wasi` components through the component validator with
the manifest's declared imports, `web-wasm` through the core-module
validator (browser imports only), native artifacts unchanged. `rust` rows
are skipped (a rust-only manifest is a clean no-op; mixed `rust` +
`web-wasm` builds/checks only `web-wasm`; a rust lock entry refuses
loudly). `--workspace` discovers package dirs carrying `host.providers`
under `--root` (pruning `target/`, `.git`, `node_modules`, `.rut`,
scratch/temp dirs, hidden dirs; never following symlinks; no production
`pkgs/` literal in the scanner).

`--check` rebuilds and byte-compares wasm/component artifacts against the
committed bytes, and validates native artifacts against the root
`provider.lock.json`:

```json
{ "version": 1,
  "artifacts": [
    { "package": "http", "spec_hash": 0, "kind": "wasi",
      "target": "wasm32-wasip3",
      "artifact_path": "host/wasi/wasm32-wasip3/http.wasi.wasm",
      "sha256": "<64 hex>", "recipe": "<pinned component recipe>" }
  ] }
```

The pinned builder container digest lives in `scripts/provider-builder.env`.
Local `--check` validates digest/recipe/ABI/flags without claiming byte
reproducibility outside the container; the release workflow builds `rut`
first, then runs `provider build --check` and a named pinned-container
native verification step before publishing. The baseline committed
native target is `x86_64-unknown-linux-gnu`; other host triples require a
documented local `rut provider build <pkg>` for that triple.

## Pack, identity, and the source zip

`rut pack` still emits one deterministic source zip (see [source packages
and the source zip](source-zip.md)). A provider-bearing package's zip
contains `rut.jsonc`, `src/**`, **the declared provider files under their
channel dirs**, and embedded `deps/<name>@<fp16>/` trees. Provider bytes
contribute to `Spec` and identity; pure-rut packages are unchanged. A
`kind: "rust"` declaration adds no file or bytes to the zip — it rides
manifest bytes only (still contributing to `Spec`/zip digest) and
round-trips through pack/publish/install. Extra/undeclared files under
declared channel dirs, missing declared files, traversal/symlink escapes
are rejected at pack; inert root files (README/LICENSE) and pure-rut zips
stay byte-identical.

A provider package's published artifact is still **source**: its source
zip carries the opaque provider binaries (wasm/native) as declared
artifacts — never compiled guest wasm output and never package JS glue.
The source-only law is amended only for those declared provider files.

Between `rut-wasm`/`rut-wasmtime`, providers add no shared runtime
logic: `ProviderDriver` and `ProviderPolicy` live in `rut-host`; engines
implement only instance adapters. `rut-wasmtime` hosts the WASI 0.3
component adapter (wasmtime component store, `wasmtime-wasi` p3 +
`wasmtime-wasi-http` p3 host worker, native dlopen/memfd loader);
`rut-wasmi` hosts only the `web-wasm` core-module adapter.
