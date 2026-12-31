# The browser wasm engine

The browser face is one wasm-bindgen crate: **`rut-wasm`** (the separate
`rut-lsp-wasm` editor face is unrelated). It embeds the pure compiler
(`rut-compiler`), the driver (`rut-driver`), the host layer
(`rut-host`), the wasmi engine (`rut-wasmi`), the ABI (`rut-abi`), the
committed `rut_runtime.wasm` artifact, and fixed provider-bearing package
zips (`ink`, `http`, `flow`, `json`). Its single wasm-bindgen export is
`RutEngine`; every method is synchronous and answers JSON envelopes as
strings. There is no browser-native `WebAssembly.instantiate` guest
bridge, no JS host-row function, no package JS glue, no static Rust host
crates, and no extra envelope fields.

## The outer module

```text
browser page JS
├─ wasm-bindgen glue for rut-wasm (strings / Uint8Array / BigInt only)
└─ rut-wasm (one wasm-bindgen outer wasm)
   ├─ rut-compiler → Emitted (module bytes, static_end, table_size,
   │                           offers, host_demands)
   ├─ rut-driver: Bundle/source zips/mounts/provider records →
   │             CompiledRun::into_engine_input() (neutral EngineInput)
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

The runtime bytes and fixed package zips are embedded in the outer module,
so the deploy lane stages no additional runtime or package files. The
book/playground wasm artifact is `rut.wasm` + `rut-wasm.js` (classic
script for the book; `rut-lsp.wasm` is separate).

Feature/start validation: `rut-wasmcheck` validates runtime/guest/
provider modules; wasmi is configured with the pinned feature allowlist
and `allow_start_fn(false)`.

## Browser `CapabilityHost`

`CapabilityHost` (trait in `rut-host`) carries the browser's only host
imports:

- `browser:console` — synchronous `rut:console.log/error(ptr,len)` reads
  provider memory (bounds/UTF-8 checked), appends the decoded line to
  the session output capture buffer (`RunResult.lines`) and forwards it
  to the browser console. `HeadlessCapabilityHost` is a real non-wasm
  embedder default (line capture comes from the engine output sink, fetch
  denied with `FETCH_ERR_DENIED`) compiled unconditionally — not
  `cfg(test)` — and test mocks implementing the public trait live in
  `crates/rut-wasm/tests/common/`. The engine uses the browser host on
  wasm32 and `HeadlessCapabilityHost` on non-wasm targets;
  `RutEngine::with_capability_host(host)` (native-only) lets an embedder
  supply its own host.
- `browser:fetch` — the exact browser capability state machine (see
  [providers](providers.md#capability-catalog-v2)): ids are
  generation-tagged, per-provider-instance/session; `start` returns a
  positive id or a negative error; `status`, `fetch_result_len` (i64 bits
  / BigInt), `fetch_take`, and `cancel_fetch` follow the pinned status/take
  tables. Terminal OK/FAILED/CANCELLED precheck full capacity before
  consuming or writing; `NEED_MORE` returns the required size without
  consuming; response bytes are host-side copies so `NEED_MORE` never
  re-executes work. Promise resolution writes only the generation-fenced
  fetch table and wakes the browser turn driver — it never re-enters
  `RutEngine`/wasmi or provider code synchronously. `CapabilityHost::reset`
  bumps the capability generation, clears the fetch table, and aborts
  every pending `AbortController`; provider future cancel/reset/drop
  cancels every mapped pending fetch id through
  `CapabilityHost::fetch_cancel`; stale promise results are ignored.

Shared state for wasmi host closures is `Send + Sync + 'static`
(`Arc<Mutex<…>>` / Store data / closure handle slots) with split
per-subsystem locks (output, fetch table, provider instance, wake slot) so
nested provider/capability calls never re-lock an outer guard and no host
closure holds a borrow across a wasmi call. The JS wake callback lives in
the outer `RutEngine` handle slot/thread-local, not inside the
`Send+Sync` closures.

### Browser pending fetch lifecycle

`web-wasm` providers run inside wasmi with no threads and no background
callback entry: the host starts an async row once (`call_async`) and later
polls it (`poll_async`). The async continuation contract is the provider
SDK's `AsyncPoll::Poll(continuation)` (see [providers](providers.md#async-continuation-asyncpollpoll)):

1. The `http` package's wasm `http_send` parses headers, calls
   `browser:fetch::start` once, and returns
   `AsyncPoll::Poll(Box::new(move || poll_http_fetch(id)))`. An immediate
   start error stays a one-shot `Ready` response; an immediately `Ready`
   fetch is consumed once by the same terminal fetch helper on the first
   poll (no duplicate `fetch::start` occurs per poll).
2. When the fetch is still pending, the fetch id is registered in the
   wasmi wake state's `fetch_by_fut` map against the current `fut_id`, so
   the host future carries the `BrowserFetch(id)` wake source and reports
   blockable pending, not `Unwakeable`. The initial `call_async` does not
   execute the continuation inline; the host's eager first poll invokes
   it.
3. The provider's continuation polls through
   `rut_provider::fetch::poll_fetch(id)`: `Pending` keeps the stored
   continuation; `Response { status, body, .. }` returns `Ready` with the
   response; `Failed(msg)` / `Cancelled` / `Invalid` map to a response
   with status 0 and the error text (`"fetch cancelled"` /
   `"invalid fetch id"` for the fixed cases). A terminal poll consumes
   and releases the fetch id once.
4. The fetch promise's resolution only updates the generation-fenced
   fetch table and invokes the wake callback, which schedules a later
   `resume()` — never synchronous re-entry into `RutEngine`, wasmi, or the
   provider. The `resume()` engine turn polls the host future through
   `poll_async`, which re-invokes the stored continuation outside the SDK
   state lock; a `Ready` result block settles the guest future and the
   result reaches the program's `await`. A still-pending fetch keeps the
   continuation and waits for the next wake; there is no busy poll loop —
   pending fetches are only polled on engine turns/wakes.
5. A terminal `fetch_take` (`OK` or `FAILED`) consumes the id and removes
   it from the `fetch_by_fut` mapping. Abort/`abandon`/drop cancels every
   mapped fetch id through `CapabilityHost::fetch_cancel` on provider
   cancel/reset (the engine's ordered teardown also runs capability
   `reset`, clearing the table and aborting remaining controllers);
   cancelling a provider future invokes `rut_host_cancel_async_v1` (which
   drops the SDK continuation) and cancels the mapped fetch ids.

The browser capability contract is catalog v2: the capability names
`browser:console` and `browser:fetch` gate the provider import modules
`rut:console` (`log`/`error`) and `rut:fetch` (`start`/`status`/
`fetch_result_len`/`fetch_take`/`cancel_fetch`) with the fixed signatures
and status/take tables in [providers](providers.md#capability-catalog-v2).
Web-wasm providers keep the core ABI v1 exports (`rut_host_*_v1`), the
`rut:provider_api.wake` import, and the result-block/packet formats; the
browser links no WASI imports.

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
    packages); `null` when the root package itself has more than one
    module or the compile refused.
  - `Diag { file: string, start: number, end: number, kind: string,
    msg: string }` — package-keyed diagnostics delegated from driver
    `CompiledRun::diags()`: `file` is the module/package label (`""` for a
    browser/graph-level refusal), `start`/`end` are byte offsets in that
    canonical source, `kind` is `"error"` (or `"emit"` for an emission
    failure record). Browser-side refusals (manifest parse failure,
    root `host.providers`, missing `main`, boot validation) add a span-0
    diagnostic with `file: ""`, `start: 0`, `end: 0`, `kind: "error"`.
  - `dump` is the structured wasm/text summary from driver
    `CompiledRun::dump()` (functions/imports/exports/offers/demands/table/
    static sizes). There is no instruction-listing dump and no AST
    producer inside `rut-wasm`.
  - `runnable` is true only when validation succeeds and a `"main"`
    offer exists. Provider manifest/capability/missing-artifact/boot
    validation errors surface in `error` plus a span-0 diagnostic with
    `runnable=false`; user-code compile diagnostics stay in `diags`
    (`error: null`, `runnable=false`). Both string `compile` and
    `compile_manifest` reject root manifest `host.providers` and root
    host-row demands the same way (no root provider bytes channel).
- `mount_package(zip)` success
  `{ ok: true, package: "<name>", spec: "<16 hex>", error: null }`;
  failure `{ ok: false, package: null, spec: null, error: "<message>" }`.
  Accepts source zip bytes (source + manifest + declared provider
  artifacts + embedded deps). Validation runs driver `Bundle::parse` and
  own-package exact-`Spec` checks, and refuses a package that declares
  host rows without a matching declared `web-wasm` provider row (the
  error names the package and Spec). A pending session answers
  `error: "busy"`; a completed session is torn down. Same exact
  `(name, Spec)` is idempotent first-wins; conflicting bytes for one Spec
  are rejected; the same name with a different `Spec` coexists (resolver
  ambiguity reported at compile). Successful mount invalidates cached
  compiled state (requires recompile).
- `set_capabilities(grantsJson)` → `{ ok: true, error: null }` or
  `{ ok: false, error: "<message>" }`. Parses a strict JSON array of
  catalog v2 browser capability names (`browser:console`,
  `browser:fetch`); unknown names and non-browser capability names
  refuse; duplicates collapse. A pending session answers
  `error: "busy"`. Success replaces grants (`[]` denies all), tears down
  the current/completed session, bumps the session/capability generation
  and resets the capability host (clearing the fetch table and aborting
  pending controllers), and invalidates compiled state (`runnable=false`
  until recompile under the new grants).
- `abandon()` → `{ ok: boolean, trap: string | null }`; graceful cancel
  using a fresh `cancel_fuel` allowance with save/restore (queued
  disposal runs even if session fuel was 0); bumps session generation,
  resets the capability host, and discards the session. A cancel-fuel
  exhaustion or disposal fault escalates a hard reset and is reported as
  `trap` (the trap kind name, `ok: false`); cancel fuel is not charged to
  session `fuelUsed`.
- `RunResult { lines: string[], trap: string | null, err: string | null,
  fuelUsed: string, heapBytes: string, pending: boolean, nextDeadline:
  string | null }`.
  - `lines` is cumulative since `run` start (not a delta).
  - `trap` is the trap **kind name** (`"NilDeref"`, `"OutOfFuel"`,
    `"OutOfMemory"`, `"ShadowStackOverflow"`, `"UnwakeablePending"`,
    `"NotRunnable"`, …) or `null`. The browser envelope does not carry
    the trap message, source site, or frames; the native driver/CLI
    renders those from `rut_host::Trap` (`CompiledRun::render_trap`).
  - `err` is a returned `(?T, err)` non-empty error string, distinct from
    `trap` (which stays for panics/traps/abnormal exits).
  - `fuelUsed`/`heapBytes` are u64 decimal strings. `fuelUsed` is
    cumulative run+resume, reported up to a trap; a fresh `run` resets it
    to `"0"`. `heapBytes` is current live runtime heap used
    (`rut_runtime_heap_used`), not peak.
  - `pending` is true while the session has unfinished tasks/timers/host
    futures; `nextDeadline` is the absolute `Date.now()` epoch-ms u64
    decimal string when a timer is pending, else `null`.
  - The key set above is exhaustive.
- `run(fuel, heapBytes)` is a **full fresh session reset** (cancel any
  previous session with the cancel allowance/save-restore, drop/reset it,
  bump the session generation, then build a fresh engine/runtime: new
  provider instances, Store, Memory, Table; reset lines/fuelUsed/
  `__fuel_used`, set budget/heap limit/clock, then call `"main"`).
  `fuel=0n` is uncapped, positive values are checkpoint units;
  `heapBytes=0n` is uncapped with the wasm32 max clamp; positive values
  pass through (`> i64::MAX` clamps to `i64::MAX`) into
  `rut_runtime_init`/engine memory max. `cancel_fuel` is `1_000_000`
  checkpoint units per session. If not runnable it returns the exact
  envelope `{lines:[], trap:"NotRunnable", err:null, fuelUsed:"0",
  heapBytes:"0", pending:false, nextDeadline:null}` and runs no guest
  code. For a `main` returning `(?T, err)`, a non-empty err string
  surfaces in `err` (distinct from `trap`, which stays for
  panics/traps/abnormal exits). An engine build failure inside `run`
  returns an envelope whose `trap` is that trap's kind name.
- `resume()` never adds fuel. It drives pending host/timer work using the
  remaining budget and current clock; fuel exhaustion during resume
  returns a terminal `OutOfFuel` trap + reset. With no pending/last
  session (never run / after reset / after abandon) it returns the idle
  envelope `{lines:[], trap:null, err:null, fuelUsed:"0", heapBytes:"0",
  pending:false, nextDeadline:null}`; after a completed or trapped
  session it returns the last envelope unchanged (no state change/fuel).

## Clock, wake, and scheduling

- **Clock**: browser `RutEngine` uses `ClockMode::Virtual` and
  `Wait::NonBlock` exclusively (single-threaded wasm never sleeps or
  blocks). The wall clock is raw `js_sys::Date::now()` on wasm32 (same
  epoch as JS `Date.now()`, no monotonic clamp across wall-clock steps;
  non-wasm tests use an elapsed monotonic `Instant`). `run` sets the
  clock before its initial drive flush and before `main`; every drive
  turn in `run`/`resume` reads the clock and feeds it via `set_now`
  before calling `drive`, so a timer's `nextDeadline` is an absolute
  epoch-ms value and a due timer is never left with a null deadline.
- **Wake**: `set_wake(callback: (() => void) | null)` stores a JS
  callback in the outer engine's thread-local slot for the current engine
  and generation (the callback takes no arguments; `null` clears it; the
  call is a no-op on non-wasm builds). Promise resolution updates the
  fetch table and invokes the callback only for the current generation —
  stale callbacks are suppressed internally. The callback schedules a
  later `resume()` — never a synchronous re-entry — even while a timer is
  pending. That `resume()` drives the engine turn to `poll_async`,
  re-invoking the provider's stored `AsyncPoll::Poll` continuation so a
  pending fetch settles into its result without a busy poll loop. Without
  a wake callback, a pending fetch stays pending (the engine does not
  poll); the JS runner's pump then relies on its bounded macrotask waits
  and calls `resume()`.
- **JS runner contract** (demo runner, book runner): drive sync `run`,
  set `set_wake`, pump while `pending`: wait for the wake callback or
  `nextDeadline` (using `Date.now()`-relative slices; a bounded macrotask
  fallback when `nextDeadline` is null), call `resume()`, and call
  `abandon()` on case switch / compile replacement. `compile` and
  `compile_manifest` replace a pending session by gracefully cancelling
  it, bumping session generation, and resetting the capability host
  before compiling anew; stale promise/timer callbacks carry the old
  generation and are ignored.

## Packages: fixed embeds vs LSP pins

The package story is a deliberate split:

- **Runnable offers** come from fixed provider-bearing package zips
  embedded in `rut-wasm/build.rs` via `rut_native::embed_zip` over
  `pkgs/{ink,http,flow,json}/rut` (all committed provider artifacts ride
  inside). They mount by default; additional packages/providers use
  `mount_package(zipBytes)`. The string `compile` door builds its root
  manifest host-side over the offered lib names; `compile_manifest` takes
  the caller's manifest text (root `host.providers` and root host-row
  demands are refused — providers ride mounted zips).
- **The demo's editor (LSP) dependency pins** (in `demo/src/lsp/`) point
  the LSP analysis store at immutable remote source zips (no provider
  artifacts required for analysis: `installDep` hands the LSP store its
  dep). They are never fed to `RutEngine`. Runnable packages must be
  provider-bearing zips; a source-only zip whose manifest declares host
  rows without its declared provider artifacts (or without a matching
  declared `web-wasm` row) is rejected loudly by `mount_package`.

Provider selection in the browser: every manifest provider row is
validated (metadata, duplicates, capability policy, exact `Spec`), but
`rut-wasmi` selects and instantiates only `web-wasm` rows targeting
`wasm32-unknown-unknown`. `wasi` component rows and `native` rows are
validated and ignored (never loaded in the browser). Rust
`{ "kind": "rust", "abi": 1 }` declarations are validated and ignored
(the browser exposes no Rust provider registration API and never loads
them); a mixed rust + `web-wasm` package runs through its `web-wasm`
provider, while a package whose demands are covered only by `rust`
(or only by `wasi`/`native`) fails mount/boot loudly naming the missing
`web-wasm` provider (the boot error is `no web-wasm provider for demanded
package …`). Declared capability imports must each be granted; default
grants cover `browser:console` and `browser:fetch`, and
`set_capabilities` replaces them.

## Error paths and reset

A wasmi trap (including terminal `OutOfFuel`/`OutOfMemory`/shadow-stack
overflow) unwinds to `run`/`resume`, returns a trap envelope (kind name
in `trap`) and runs the ordered hard reset transaction: quiesce/cancel
provider futures/wakes (which cancels mapped fetch ids through
`CapabilityHost::fetch_cancel` and drops stored SDK continuations) →
atomically bump `OpaqueTable` generation + flush queued releases + drop
remaining guest/`HostOpaque`/token/result/packet refs/provider resources
once → provider reset final sweep (draining any remaining mapped fetch
ids and clearing provider wake state) → drop/recreate external provider
instances, Store, Memory, Table. Reset failure still drops/recreates and
reports. Guest `[disposal]` does not run on terminal reset. Catchable
language faults are runtime fault-slot propagation (release/reject
waiters), not wasmi traps. Normal completion/cancel/`abandon()` runs
queued disposal via `rut_runtime_drain` at boundaries; a disposal fault
escalates terminal reset preserving the full trap handle.
