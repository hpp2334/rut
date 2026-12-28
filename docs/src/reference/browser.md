# The browser wasm engine

The browser face is one wasm-bindgen crate: **`rut-wasm`** (the separate
`rut-lsp-wasm` editor face is unrelated). It embeds the pure compiler
(`rut-compiler`), the driver (`rut-driver`), the host layer
(`rut-host`), the wasmi engine (`rut-wasmi`), the ABI (`rut-abi`), the
committed `rut_runtime.wasm` artifact, and fixed provider-bearing package
zips. Its single wasm-bindgen export is `RutEngine`; every method is
synchronous and answers JSON envelopes as strings. There is no
browser-native `WebAssembly.instantiate` guest bridge, no JS host-row
function, no package JS glue, no static Rust host crates, and no legacy
envelope fields.

## The outer module

```text
browser page JS
├─ wasm-bindgen glue for rut-wasm (strings / Uint8Array / BigInt only)
└─ rut-wasm (one wasm-bindgen outer wasm)
   ├─ rut-compiler → Emitted (module bytes, static_end, table_size,
   │                           offers, host_demands)
   ├─ rut-driver: Bundle/source zips/mounts/provider records →
   │             Compiled::into_engine_input() (neutral EngineInput)
   ├─ rut-host: ProviderDriver/policy/descriptor binding, opaque/host-
   │            future/result/output tables, HostEngine/CapabilityHost
   ├─ rut-wasmi: wasmi engine
   │    └─ Store A: Memory + shared funcref Table + runtime.wasm + guest.wasm
   │    └─ Store P_i: one selected web-wasm provider per provider
   │         (own Memory, fixed ABI v1 exports, imports rut:provider_api
   │          + declared capabilities)
   └─ browser CapabilityHost (web-sys/js-sys) or the compiled-in
      HeadlessCapabilityHost for non-wasm rlib tests/tools
```

Outer size stays modest: docs/wasm/ and the book ship only
`rut.wasm` + `rut-wasm.js` (classic script for the book; `rut-lsp.wasm`
is separate). The runtime bytes and fixed package zips are embedded in
the outer module, so the deploy lane stages no additional runtime or
package files.

Feature/start validation: `rut-wasmcheck` validates runtime/guest/
provider modules; wasmi/wasmtime are configured with the pinned feature
allowlist and `allow_start_fn(false)`.

## Browser `CapabilityHost`

`CapabilityHost` (trait in `rut-host`) carries the browser's only host
imports:

- `browser:console` — synchronous `rut:console.log/error(ptr,len)` reads
  provider memory (bounds/UTF-8 checked), appends the decoded line to
  the session output capture buffer (`RunResult.lines`) and forwards it
  to the browser console. `HeadlessCapabilityHost` is a real non-wasm
  embedder default (line capture, fetch denied) compiled unconditionally
  — not `cfg(test)` — and test mocks implementing the public trait live
  in `crates/rut-wasm/tests/common/`.
- `browser:fetch` — the exact catalog v1 state machine (see [providers](providers.md#capability-catalog-v1)): ids are generation-tagged,
  per-provider-instance/session; `start` returns a positive id or a
  negative error; `status`, `fetch_result_len` (i64 bits / BigInt),
  `fetch_take`, and `cancel_fetch` follow the pinned status/take tables.
  Terminal OK/FAILED/CANCELLED precheck full capacity before consuming or
  writing; `NEED_MORE` returns the required size without consuming;
  response bytes are host-side copies so `NEED_MORE` never re-executes
  work. Promise resolution writes only the generation-fenced table and
  wakes the browser turn driver — it never re-enters `RutEngine`/wasmi
  synchronously. Provider reset/drop cancels pending ids; stale promise
  results are ignored.

Shared state for wasmi host closures is `Send + Sync + 'static`
(`Arc<Mutex<…>>` / Store data / closure handle slots) with split
per-subsystem locks (output, fetch table, provider instance, wake slot) so
nested provider/capability calls never re-lock an outer guard and no host
closure holds a borrow across a wasmi call. The JS wake callback lives in
the outer `RutEngine` handle slot/thread-local, not inside the
`Send+Sync` closures.

## The pinned `RutEngine` API

```ts
class RutEngine {
  constructor();
  compile(src: string): string;                    // CompileResult JSON
  compile_manifest(src: string, manifest: string): string;
  mount_package(zip: Uint8Array): string;          // {ok,package,spec,error}
  set_capabilities(grantsJson: string): string;    // JSON array; idle-only
  set_wake(callback: (() => void) | null): void;
  run(fuel: bigint, heapBytes: bigint): string;    // RunResult JSON; 0n = uncapped
  resume(): string;                                // drive pending work; no fuel arg
  abandon(): string;                               // {ok, trap}; graceful cancel
}
```

### Envelopes (exact key sets)

- `CompileResult { diags: Diag[], ast: AstNode | null, dump: string,
  runnable: boolean, error: string | null }`
  - `ast` is ALWAYS present: the root package's flattened tagged AST JSON
    for a single-module root compile (even with mounted dependency
    packages); `null` only when the root package itself has more than one
    module or the compile refused/raw multi-root.
  - `Diag { file: string, start: number, end: number, kind: string,
    msg: string }` — package-keyed diagnostics delegated from driver
    `Compiled::diags()` / `render_diags()`.
  - `dump` is the structured wasm/text summary from driver
    `Compiled::dump()` (functions/imports/exports/offers/demands/table/
    static sizes). There is no instruction-listing dump and no AST producer inside
    `rut-wasm`.
  - `runnable` is true only when validation succeeds and a `"main"` offer
    exists. Provider manifest/capability/missing-artifact/boot validation
    errors surface in `error` plus a span-0 diagnostic with
    `runnable=false`. String `compile`/`compile_manifest` reject root
    manifest `host.providers` and root host-row demands (no root provider
    bytes channel) the same way.
- `mount_package(zip)` success
  `{ ok: true, package: "<name>", spec: "<16 hex>", error: null }`;
  failure `{ ok: false, package: null, spec: null, error: "<message>" }`.
  Accepts source zip bytes (source + manifest + declared provider
  artifacts + embedded deps). Validation runs driver parse/validation and
  own-package exact-`Spec` checks. Idle-only: an active/pending session
  answers `error: "busy"`. Same exact `(name, Spec)` is idempotent
  first-wins; conflicting bytes are rejected; the same name with a
  different `Spec` coexists (resolver ambiguity reported at compile).
  Successful mount invalidates cached compiled state (requires recompile).
- `set_capabilities(grantsJson)` → `{ ok: true, error: null }` or
  `{ ok: false, error: "<message>" }`. Parses a JSON array of catalog v1
  capability names; replaces the browser grants (`[]` denies all;
  unknown/non-catalog names refuse). Idle-only (no active/pending
  session). Success runs ordered teardown of a completed guest session
  (quiesce/bump `OpaqueTable` generation + flush release queue + clear
  guest opaque/Store/runtime), bumps provider generation, reloads loaded
  provider instances, and invalidates compiled state (`runnable=false`,
  recompile required).
- `abandon()` → `{ ok: boolean, trap: string | null }`; graceful cancel
  using a fresh `cancel_fuel` allowance with save/restore (queued
  disposal runs even if session fuel was 0); bumps session generation,
  discards the session. A cancel-fuel exhaustion/disposal fault escalates
  hard reset and is reported as `trap`; cancel fuel is not charged to
  session `fuelUsed`.
- `RunResult { lines: string[], trap: string | null, err: string | null,
  fuelUsed: string, heapBytes: string, pending: boolean, nextDeadline:
  string | null }`.
  - `lines` is cumulative since `run` start (not a delta).
  - `fuelUsed`/`heapBytes` are u64 decimal strings. `fuelUsed` is
    cumulative run+resume, reported up to a trap; a fresh `run` resets it
    to `"0"`. `heapBytes` is current live runtime heap used
    (`rut_runtime_heap_used`), not peak.
  - `pending` is true while the session has unfinished tasks/timers/host
    futures; `nextDeadline` is the absolute `Date.now()` epoch-ms u64
    decimal string when a timer is pending, else `null`.
  - No legacy output/fuel-number/suspension fields exist: the key set
    above is exhaustive.
- `run(fuel, heapBytes)` is a **full fresh session reset** (cancel
  previous with cancel allowance/save-restore, drop/recreate runtime/
  providers/Store/Memory/Table, reset lines/fuelUsed/`__fuel_used`, set
  budget/heap limit/clock, then call `"main"`). `fuel=0n` is uncapped,
  positive values are checkpoint units; `heapBytes=0n` is uncapped with
  the wasm32 max clamp; positive values pass through (`> i64::MAX` clamps
  to `i64::MAX`) into `rut_runtime_init`/engine memory max. If not
  runnable it returns the exact envelope `{lines:[], trap:"NotRunnable",
  err:null, fuelUsed:"0", heapBytes:"0", pending:false,
  nextDeadline:null}` and runs no guest code. For a `main` returning
  `(?T, err)`, a non-empty err string surfaces in `err` (distinct from
  `trap`, which stays for panics/traps/abnormal exits).
- `resume()` never adds fuel. It drives pending host/timer work using the
  remaining budget and current clock; fuel exhaustion during resume
  returns a terminal `OutOfFuel` trap + reset. With no pending/last
  session (never run / after reset / after abandon) it returns the idle
  envelope `{lines:[], trap:null, err:null, fuelUsed:"0", heapBytes:"0",
  pending:false, nextDeadline:null}`; after a completed session it
  returns the last envelope unchanged (no state change/fuel).

## Clock, wake, and scheduling

- **Clock**: browser `RutEngine` uses `ClockMode::Virtual` and
  `Wait::NonBlock` exclusively (single-threaded wasm never sleeps or
  blocks). The wall clock is raw `js_sys::Date::now()` on wasm32 (same
  epoch as JS `Date.now()`, no monotonic clamp across wall-clock steps;
  non-wasm tests use a monotonic system clock). The host feeds it via
  `set_now` at the start and again **before the final drive/advance** of
  every `run`/`resume` (end read before the final drive pass so no ready
  timer is stranded with a null `nextDeadline`).
- **Wake**: `set_wake(callback: (() => void) | null)` stores a JS
  callback invoked only for the current generation when a fetch promise
  resolves (stale callbacks suppressed internally; the callback takes no
  generation argument). The callback schedules a later `resume()` —
  never a synchronous re-entry — even while a timer is pending. Without
  a wake callback, page runners fall back to bounded macrotask `resume()`
  polling while pending and stop with a trap on `UnwakeablePending`.
- **JS runner contract** (demo runner, book runner): drive sync `run`,
  set `set_wake`, resolve `nextDeadline` with `setTimeout(max(0,
  Number(BigInt(nextDeadline) - BigInt(Date.now()))))`, call `resume()`,
  and call `abandon()` on case switch / compile replacement. `compile`/
  `compile_manifest` replacing a pending session first gracefully cancels
  it and bumps session generation before swapping `Emitted`; stale
  promise/timer callbacks carry the old generation and are ignored.

## Packages: fixed embeds vs LSP pins

The package story is a deliberate split:

- **Runnable offers** come from fixed provider-bearing package zips
  embedded in `rut-wasm/build.rs` via `rut_native::embed_zip` over
  `pkgs/{ink,http,flow,json}/rut` (all committed provider artifacts ride
  inside). They mount by default; additional packages/providers use
  `mount_package(zipBytes)`.
- **The demo's editor (LSP) dependency pins** (in `demo/src/lsp/`) point
  the LSP analysis store at immutable remote source zips (no provider
  artifacts required for analysis: `installDep(lsp, ...)`). They are
  never fed to `RutEngine`. Runnable packages must be provider-bearing
  zips; a source-only zip whose manifest declares host rows without its
  declared provider artifacts is rejected loudly by `mount_package`.

`RutEngine` validates all manifest provider rows but selects/loads only
`web-wasm`; `wasi`/`native` rows are ignored in the browser (a demanded
row lacking a matching selected `web-wasm` provider fails boot). Default
grants cover catalog v1 capabilities declared by manifests
(`browser:console`, `browser:fetch`); `set_capabilities` replaces them.

## Error paths and reset

A wasmi trap (including terminal `OutOfFuel`/`OutOfMemory`/shadow-stack
overflow) unwinds to `run`/`resume`, returns a trap envelope and runs the
ordered hard reset transaction: quiesce/cancel provider futures/wakes →
atomically bump `OpaqueTable` generation + flush queued releases + drop
remaining guest/`HostOpaque`/token/result/packet refs/provider resources
once → provider `rut_host_reset_v1` final sweep → drop/recreate providers,
Store, Memory, Table. Reset failure still drops/recreates and reports.
Guest `[disposal]` does not run on terminal reset. Catchable language
faults are runtime fault-slot propagation (release/reject waiters), not
wasmi traps. Normal completion/cancel/`abandon()` runs queued disposal via
`rut_runtime_drain` at boundaries; a disposal fault escalates terminal
reset preserving the full trap handle.
