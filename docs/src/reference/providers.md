# Providers — manifest, ABI, and build

Host rows are declared in rut source (`host function` / `host async
function`); their implementations are **package-local provider
artifacts** declared in the package manifest, built with `rut-provider`
against fixed ABI v1, committed under the package's `host/<channel>/`
directories, and loaded by the host under policy. There is no static
host-body injection API and no per-row `entry` symbol field.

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
      { "kind": "wasi", "target": "wasm32-wasip1",
        "artifact": "host/wasi/wasm32-wasip1/ink.wasi.wasm", "abi": 1,
        "imports": ["wasi:stdio", "wasi:proc", "wasi:clocks", "wasi:random"] },
      { "kind": "web-wasm", "target": "wasm32-unknown-unknown",
        "artifact": "host/web-wasm/ink.web.wasm", "abi": 1,
        "imports": ["browser:console"] }
    ]
  }
}
```

Rules:

- `kind` is exactly `"wasi" | "native" | "web-wasm"` (`ProviderKind` in
  `rut-abi`).
- Targets are exact and never conflated:
  - `wasi`: only `"wasm32-wasip1"` (preview1 core module; wasip2/3
    Component Model targets are rejected).
  - `web-wasm`: only `"wasm32-unknown-unknown"`.
  - `native`: a canonical rustc target-triple spelling (lowercase
    ascii/digits/underscore/hyphen, 2–4 segments, no `/`, `..`, or
    whitespace) equal to its artifact channel directory segment.
- Every row is syntax/channel/path validated on every host, independent
  of selection. Duplicate `(kind, target)` rows are rejected.
- `artifact` is a package-relative regular file inside the owning package
  root under the exact canonical channel:
  - `host/wasi/wasm32-wasip1/...`
  - `host/web-wasm/...`
  - `host/native/<target-triple>/...`

  Absolute paths, `..`, symlink escapes, wrong channel/target, and files
  outside the owning package are rejected.
- `imports` is optional (omitted = deny-by-default except the implicit
  `rut:provider_api` module). Entries must be names from the catalog v1
  capability list in `rut-abi::capabilities`. `native` rows must not
  declare imports (native code is trusted host code).
- No `entry`, priority, preference, `glue`, or per-target-list fields.
- Unknown keys inside `host`/a provider row are loud manifest errors.

### Capability catalog v1

The one table lives in `rut-abi::capabilities`:

- **WASI preview1 groups** (exact `wasi_snapshot_preview1` allowlists):
  - `wasi:stdio` — `fd_read`, `fd_write`, `fd_close`, `fd_fdstat_get`,
    `fd_fdstat_set_flags`, `fd_seek`, `fd_tell`
  - `wasi:proc` — `proc_exit`, `args_get`, `args_sizes_get`,
    `environ_get`, `environ_sizes_get`
  - `wasi:clocks` — `clock_res_get`, `clock_time_get`, `poll_oneoff`
  - `wasi:random` — `random_get`
  - `wasi:fs` (closed allowlist) — `fd_prestat_get`,
    `fd_prestat_dir_name`, `fd_fdstat_set_rights`, `path_open`,
    `path_filestat_get`, `path_create_directory`, `path_unlink_file`,
    `path_rename`, `fd_readdir`, `fd_filestat_get`, `fd_datasync`,
    `fd_sync`, `fd_advise`, `fd_allocate`

  `wasi:sockets` is not in catalog v1 (preview1 has no portable socket
  API).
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
    little-endian). Promise resolution writes only the generation-fenced
    table and wakes the turn driver — never synchronous re-entry into
    `RutEngine`/wasmi.

`browser:dom`/`browser:webgpu` are not in v1. Any undeclared, unknown, or
ungranted import fails provider boot before execution.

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

## Provider ABI v1

`rut-abi::provider` is the closed contract; `rut-provider` is the
authoring SDK with explicit imports (no prelude) that re-exports the wire
types and generates the fixed exports:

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

A row handler returns `RowOutcome<T>` (`Ok(Ret) | Failed(Trap) |
Cancelled`); an async handler returns `AsyncPoll<T>` (`Ready(RowOutcome<T>)
| Pending | PendingUnwakeable`) and resolves later with `resolve_async`
using `current_fut_id()`. `opaque()` mints provider-local handles
(`Opaque(u32)`, 0 = null) dropped through `opaque_drop`. The macro emits:

`rut_host_abi_v1`, `rut_host_describe_v1`, `rut_host_init_v1`,
`rut_host_reset_v1`, `rut_host_alloc_v1`, `rut_host_free_v1`,
`rut_host_result_free_v1`, `rut_host_call_v1`, `rut_host_call_async_v1`,
`rut_host_poll_async_v1`, `rut_host_cancel_async_v1`,
`rut_host_opaque_drop_v1` — plus exported `memory` on wasm.

### Per-target signatures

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
  meaning); `>0` = terminal result-block ptr (future id released);
  `<0` = fatal/malformed (host synthesizes terminal FAILED trap, id
  treated released)
- `rut_host_cancel_async_v1(fut_id)` → `0` cancelled/released or
  unknown (idempotent barrier); negative error; trap = reset failure
- `rut_host_opaque_drop_v1(local)` → `0` dropped or unknown; negative
  error; trap = reset failure

Native vtable `RutHostApiV1 { version: u32, userdata: *mut c_void, wake:
extern "C" fn(*mut c_void, u32) -> i32 }` (`wake` returns 0 accepted /
negative invalid). Wasm imports `rut:provider_api.wake(fut_id: i32) ->
i32` plus declared capability modules.

### Result blocks and packet format

Result-producing exports return a pointer to a **provider-allocated
result block** in provider memory:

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

`ProviderDriver` validates/copies the block, decodes status-dependently,
translates provider-local opaque handles to global ones, and frees the
block via `rut_host_result_free_v1` **only** for a validated nonzero
in-bounds block (null/out-of-range synthesizes a missing-block failure
without calling free). Free failure/nonzero status or a malformed
pointer/status is a loud protocol trap (`ProviderProtocol`/
`ProviderResetRequired`) raised only after the guest call returns, then
the engine runs ordered teardown/recreate. A guest token/packet is
normalized to `PacketHeader` (`rut-abi::packet`):

```text
magic: u32, version: u32 = 1, status: u32 (OK=0/FAILED=1/CANCELLED=2),
payload_len: u32, opaque_ref_count: u32, reserved: u32 = 0,
opaque_refs: [u32; opaque_ref_count], payload: [u8; payload_len]
```

Opaque occurrences are pinned once per header entry; decode transfers
pins exactly once; failure/release paths drop them exactly once.

### Trap/trap-free rules

Provider export traps map as: sync `call` trap → synthesized FAILED
result block; `call_async` trap → immediate terminal FAILED future;
`poll_async` trap → terminal FAILED result; `init`/`describe`/`reset`/
`opaque_drop`/`result_free`/`free` trap or nonzero free status → loud
boot/reset failure. The SDK confines native panics with `catch_unwind`
(native providers build `panic=unwind`; no unwinding across FFI) and
returns statuses; a wasm trap has no unwinding panic.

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
  - `wasi` providers are allowed under `ProviderPolicy::new()`'s default
    grants (manifest-declared `wasi:stdio`/`proc`/`clocks`/`random`);
    `wasi:fs` requires an explicit `preopen` grant; v1 `wasi` rows are
    synchronous only (async wasi demands are rejected at boot — no wake
    source). `wasi` wins if both `wasi` and `native` exist and are
    allowed.
  - `native` providers are **default-deny**, allowed only by exact
    `(package, Spec hash, artifact sha256)` allowlist entry
    (`allow_native`; CLI repeatable `--allow-native-provider <package>`
    resolves exact Spec/sha from the bundle). Native artifacts are
    extracted via memfd/`/proc/self/fd` on Linux (no scratch file) or a
    private 0700 temp dir on macOS/Windows, digest-checked before load,
    `RTLD_LOCAL`, cleaned up on reset/unload.
  - `web-wasm` is never loaded natively.
- **Browser engine (`rut-wasmi`/`rut-wasm`)**: validates every manifest
  row, selects/loads **only** `web-wasm` (never `wasi`/`native`).
  Default grants include catalog v1 capabilities declared by manifests
  (`browser:console`, `browser:fetch`); `RutEngine::set_capabilities`
  replaces the global allowed set for mounted web-wasm packages while
  idle. Non-web rows are ignored (never fail browser boot); only a
  demanded row lacking a matching selected `web-wasm` provider or a
  capability denial fails boot.

Boot checks the descriptor row set against the compiled demands for the
exact `Spec` (one-for-one) before any row body runs. Providers are
isolated: each wasm provider has its own Store/Memory, and the driver
never holds a guest-Store borrow across a provider call. Un-wakeable
async rows (`PendingUnwakeable`, or a running record with zero wake
sources) are refused/boot-rejected: `drive` returns `Unwakeable`, and the
top-level driver turns it into a terminal `UnwakeablePending` trap +
ordered reset.

## Build lane and source layout

Provider artifacts are committed build outputs under the package:

```text
pkgs/ink/
├── rut/                         # the package directory
│   ├── rut.jsonc                # host.providers declares the artifacts
│   ├── src/…
│   └── host/
│       ├── wasi/wasm32-wasip1/ink.wasi.wasm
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
- Provider wasm modules use MODULE flags (own exported `memory`, max
  32768 pages, no import-memory) from `scripts/wasm-flags.env`; runtime
  core uses RUNTIME flags; guest uses GUEST flags — never share
  import-memory flags between runtime and providers. Native providers
  ignore memory flags.

The command is:

```sh
rut provider build [--check] [--workspace] [--root <dir>] [<package-dir>...]
```

It reads manifest rows, cargo-builds the source crate for each declared
target (`wasm32-wasip1` for `wasi`, `wasm32-unknown-unknown` for
`web-wasm`, host triple cdylib for `native`), copies the artifacts to
their declared channel paths, and validates modules through
`rut-wasmcheck`. `--workspace` discovers package dirs carrying
`host.providers` under `--root` (pruning `target/`, `.git`,
`node_modules`, `.rut`, scratch/temp dirs, hidden dirs; never following
symlinks; no production `pkgs/` literal in the scanner).

`--check` rebuilds and byte-compares wasm artifacts against the
committed bytes, and validates native artifacts against the root
`provider.lock.json`:

```json
{ "version": 1,
  "artifacts": [
    { "package": "http", "spec_hash": 0, "kind": "native",
      "target": "x86_64-unknown-linux-gnu",
      "artifact_path": "host/native/x86_64-unknown-linux-gnu/libhttp_provider.so",
      "sha256": "<64 hex>", "recipe": "<pinned recipe>" }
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
contribute to `Spec` and identity; pure-rut packages are unchanged.
Extra/undeclared files under declared channel dirs, missing declared
files, traversal/symlink escapes are rejected at pack; inert root files
(README/LICENSE) and pure-rut zips stay byte-identical.

A provider package's published artifact is still **source**: its source
zip carries the opaque provider binaries (wasm/native) as declared
artifacts — never compiled guest wasm output and never package JS glue.
The source-only law is amended only for those declared provider files.

Between `rut-wasm`/`rut-wasmtime`, providers add no shared runtime
logic: `ProviderDriver` and `ProviderPolicy` live in `rut-host`; engines
implement only instance adapters (instantiate/call/read/write memory/
reset/drop, wasi linker, native dlopen/memfd).
