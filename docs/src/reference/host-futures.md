# The host futures bridge

A rut `host async function` is backed by an async row of a package-local
provider artifact (`wasi` 0.3 component / `native` / `web-wasm`) or of an
in-process Rust provider (`{ "kind": "rust", "abi": 1 }`, registered
through `rut_host::rust::RustProvider` on the native engine builder).
Core-lane providers (`native` dylibs and `web-wasm` core modules) are
fixed-ABI rows that return a future id, are polled by the host layer, and
deliver their result through the runtime's host-future hooks; a `wasi`
0.3 component implements the same async row as WIT `call-async(token,
row-hash, args) -> outcome`, driven on the component adapter's host
worker rather than polled through a core export; a Rust row returns a
`Box<dyn RustFuture>` whose `poll`/`cancel` methods the same host-future
record drives, with no packet/wire ABI. There is no per-call ad-hoc host
injection and no engine callback API into the guest. The embedder never
touches a rut cell; providers/futures never re-enter the guest, and their
host worker threads never read or write guest cells — guest execution
stays single-threaded on the engine thread.

## Declaring a host async function

In any package's source ([host functions](host-fns.md)):

```rut
/// fetch `url`; the answer is the response body
export host async function fetch(url: str) -> bytes;
```

Rules:

- Concrete crossing value types only — type parameters cross as
  prepended `u32` type-id leaves (never as value-signature types);
  parameter and answer types come from the crossing set
  ([the host boundary](../core-concepts/host-boundary.md)), and an
  async answer is one crossing shape, never a tuple.
- Arity 0–8.
- `async` is sugar over `Future<T>`: asyncness is a **type fact**, not a
  row family. The compiler emits one demand row (`is_async: true`, `ret`
  the answer-only inner `T` shape); the guest imports the ordinary
  `h{:08x}(args_ptr, args_len) -> i32` host row, which returns a host
  future handle for async rows. The provider descriptor declares the
  same single row (`ret` inner T, `is_async: true`). Calling it compiles
  to the uniform host import plus the compiler's `FutureFromHost`
  lowering; the resulting rut `Future<T>` is driven by `await` or
  `launch_future` exactly like any other future.

## The external provider side — `async_row!`

On the `wasm32-wasip3` component lane `async_row!` takes an `async fn`
handler returning `RowOutcome<T>` (or a future resolving to it); the
component's `call-async` awaits it and returns the encoded `outcome`. On
the core lanes (`native` and `web-wasm`) the handler uses the
`AsyncPoll<T>` state machine below. Row declarations share the SDK's full
type grammar — primitives, `str` (→ `RutStrHandle`), `bytes` (→
`RutBytesHandle`), `[T]` (→ `RutArrayHandle<T>`), `map<K, V>` (→
`RutMapHandle<K, V>`), `opaque`, `()`, tuples 1–8, and `?T`/`Option<T>` in
params and returns (both normalize to Rust `Option<T>` and `Shape::opt`;
nested options/unsupported shapes are clear macro-site errors) — and
exact handler arity 0–8 on every lane. Handles are `Rc`-backed
single-thread (`!Send`/`!Sync`) snapshots over receiver-side backing and
never cross threads; a worker thread receives owned data only.

A provider row panic/trap is contained: native `catch_unwind` and the
wasm32 SDK's silent recording panic hook turn a row panic into a
FAILED `TrapKind::Panic` outcome with no default panic text or backtrace
on stderr; a component-lane `call`/`call-async` trap becomes a FAILED
outcome for that call (a `cancel`/`opaque-drop` or session trap stays a
contained command failure, never a worker/reset failure), the adapter
poisons and drops the component Store and creates a fresh session before
the next command or reset, and reset succeeds after a trapped row. `on_opaque_drop(fn(u32))`
(beside `on_reset`) fires exactly once when an opaque handle's last
reference drops (unknown/0 ids call nothing), and reset invokes the hooks
for every still-live id before clearing the handle set.

```rust
use rut_provider::{
    async_row, provider, AsyncPoll, RowOutcome, RutBytesHandle, RutStrHandle,
};

async fn fetch_impl(url: RutStrHandle) -> AsyncPoll<RutBytesHandle> {
    // handles are single-thread: copy to owned data before handing off a thread
    let path = url.to_string();
    let id = rut_provider::current_fut_id();
    std::thread::spawn(move || {
        let data = std::fs::read(&path).unwrap_or_default();
        // construct and encode the handle on this thread; only payload bytes
        // enter the shared future state
        rut_provider::resolve_async(id, RowOutcome::Ok(RutBytesHandle::from(data)));
    });
    AsyncPoll::Pending
}

provider!(package = "mypkg", rows = [
    async_row!(module = "index.rut", fetch: (str) -> bytes),
]);

// the row body name must be `fetch`; the macro dispatches to it
```

`async_row!` expands `call_async`: it decodes the packed args, calls the
handler, and:
- `AsyncPoll::Ready(outcome)` stores the ready result under the newly
  reserved `fut_id`;
- `AsyncPoll::Pending` marks the `fut_id` pending; the row later calls
  `resolve_async(fut_id, outcome)` (or `resolve_current`) from any thread;
- `AsyncPoll::PendingUnwakeable` marks it pending with no wake source
  (the host reports `Unwakeable`, which top-level drivers turn into a
  terminal `UnwakeablePending` trap + reset);
- `AsyncPoll::Poll(continuation)` stores the continuation
  (`Box<dyn FnMut() -> AsyncPoll<T> + 'static>`, single-thread — it may
  hold handles) as `AsyncState::Polling` for the current `fut_id` and
  returns `Ok(())` without running the continuation inline.

The continuation state machine is the SDK's one driver for both wasm
`rut_host_poll_async_v1` and native polling (`poll_result_block`):

- The initial `call_async` does **not** execute the continuation inline;
  the host's eager first `poll_async` invokes its first step.
- Each `poll_async_v1` invocation takes the state under the SDK state
  lock and, for `Polling`, releases the lock **before** calling the stored
  continuation (the lock is never held across provider closure execution).
- `Ready(outcome)` encodes the result block once and releases the future
  id. Repeated `Pending` reinserts the same continuation and returns `0`.
  A nested `Poll(next)` replaces/adapts the stored continuation and
  returns `0`. `PendingUnwakeable` drops the continuation, replaces the
  state with `PendingUnwakeable`, and returns `0` (the host reports
  `Unwakeable` if it has no other wake source).
- `resolve_async` accepts `Pending`, `PendingUnwakeable`, and `Polling`,
  drops any stored continuation, stores `Done`, and wakes as usual; it
  returns false on an unknown or already-`Done` id. Cancellation
  (`cancel_async_id`/`rut_host_cancel_async_v1`) and provider reset/drop
  remove and drop the stored continuation (idempotent).
- `Poll` is legal on native providers too (same state machine and native
  wake registration for `Pending`/`Polling` unchanged). No ABI/wire
  change is involved: `rut_host_poll_async_v1(fut_id)`, the result-block
  format, and capability imports are unchanged.

A wasm provider has no threads, so a pending capability (such as
`browser:fetch`) cannot call `resolve_async` from a worker and must return
`AsyncPoll::Poll(continuation)` that re-polls the capability id on each
engine turn. The wasm-side fetch terminal helper is
`rut_provider::fetch::{FetchPoll, poll_fetch}`: `poll_fetch(id)` checks
`status` (pending/invalid short-circuit), reads `result_len`, performs a
capacity-checked `take` looping only on `NEED_MORE` with a 16 MiB cap,
consumes the terminal id once, and decodes a `Ready` response through
`rut_abi::capabilities::decode_response`. `Failed`/`Cancelled` decode the
`TrapPacket` message with the shared capability packet helpers, falling
back to fixed `"fetch failed"` / `"fetch cancelled"` messages when no
message is present (a cancelled trap kind maps to `Cancelled`); stale or
unknown ids map to `Invalid`. Providers must use `poll_fetch` for fetch
transitions rather than hand-rolling status/take/decode.

`resolve_async` (and `resolve_current`) are host-side completion signals:
they encode the outcome immediately, record the host-future result or wake
the engine's driving thread, and never read or write guest cells or
re-enter the guest. A worker thread may call them with values it built on
that thread (as above); handles themselves are never sent across threads,
only the encoded result bytes enter the shared future state. The guest
stays single-threaded on the engine thread; the engine polls and settles
host-future records on its own turn.

For core-lane external providers, `rut_provider::wake(fut_id)` is the
only provider→host signal: for a native provider it calls the host
vtable's `wake(userdata, fut_id)`; for a wasm provider it imports
`rut:provider_api.wake(fut_id)`. `wake`
returns `0` accepted / negative invalid. A `wasi` 0.3 component has no
`wake` import: its `call-async` runs on the component adapter's host
worker and completion records `WakeSource::WasiComponent`, then wakes the
engine to poll the host future; cancellation invokes WIT
`cancel(token)`, and reset cancels/drops in-flight calls and recreates
the component instance (a Store poisoned by a trapped row is recreated
before the next command or reset). Browser `web-wasm` providers
have no threads: completion is driven by capability Promise wakes in the
host bridge (e.g. `browser:fetch`'s generation-fenced table). A wasm
async row that starts a pending fetch returns `AsyncPoll::Poll` over the
fetch id, the wasmi bridge maps the id to the current `fut_id`
(`fetch_by_fut`), and the host future carries the `BrowserFetch(id)` wake
source. Promise resolution only updates the table and schedules a later
engine turn; `poll_async` re-invokes the stored continuation until it
returns `Ready` (a terminal `fetch_take` consumes the id and removes the
mapping) or stays `Pending` waiting for the next wake. There is no busy
poll loop and no synchronous re-entry into `RutEngine`/wasmi or the
provider.

## The in-process Rust side — `RustFuture`

A `kind: "rust"` async row is built with
`.async_row::<A, R, _>(module_path, leaf, f)` (or `async_generic` with
`type_params`) where `F: Fn(A) -> Box<dyn RustFuture>`; `R` derives the
inner answer shape. The driver invokes the handler, creates a host-future
record and a `RustFuture` slot, and performs the eager first poll at mint:

```rust
use rut_host::rust::{RustFuture, RustPoll, RustWake};
use rut_host::{HostValue, Trap};

pub trait RustFuture: 'static {
    fn poll(&mut self, wake: &RustWake) -> RustPoll;
    fn cancel(&mut self);
}
pub type RustWake = Arc<dyn Fn() + Send + Sync>;
pub enum RustPoll {
    Pending { wakeable: bool },
    Ready(Result<HostValue, Trap>),
    Cancelled,
}
```

- **Single-thread futures, thread-safe wake.** `RustFuture` is `'static`
  (not `Send`): it runs on the engine thread and may hold handles.
  Handles are `Rc`-backed `!Send`/`!Sync` and never cross threads, so a
  future that uses a worker thread copies its handles to owned data
  first and moves only that owned data; the worker signals readiness
  through `RustWake`, which stays thread-safe (`Arc<dyn Fn() + Send +
  Sync>`).
- **Eager poll / wake source.** `poll` receives a `RustWake` callback
  (clone/store it to signal later readiness; calling it only queues the
  future id, never synchronously re-enters the guest). `Pending {
  wakeable: true }` records `WakeSource::Rust` on the host-future record;
  `Pending { wakeable: false }` with no other source is Unwakeable and the
  top-level driver turns it into a terminal `UnwakeablePending` trap +
  ordered reset. A worker thread may call the stored `RustWake` from any
  host thread; the engine polls on its own turn.
- **Terminal results.** `Ready(Ok(value))` normalizes as `OK`,
  `Ready(Err(trap))` as `FAILED` (same trap kind/message/primary
  site/frames/truncation), `Cancelled` as `CANCELLED`; all three settle
  through the same host-future settle path (`host_future_*` hooks,
  runtime temp buffer, `rut_runtime_host_future_settle`) as external
  providers. A panic in the async handler's future construction or in
  `poll` is confined to `Err(Trap { kind: Panic, .. })`
  (`Ready(Err(...))` for a poll panic) — no unwind enters the guest.
- **Cancel/drop.** Cancellation/drop calls `RustFuture::cancel` (the
  idempotent stop/release barrier) and drops the future; a panic in
  `cancel` is a loud reset failure. Reset is the sole release authority:
  it cancels/drops every remaining future and clears queued wakes. Prior
  opaque argument pins remain live until the host-future record is
  released.
- **Bounds.** The async answer is one crossing shape, never a tuple;
  `ret` is the inner `T`, never `Future<T>`. The Rust provider SDK's row
  builder rejects duplicate locators, bad `module_path`/`leaf`, wrong leading
  `TY_U32` generic shapes, tuple answers, and `Future` returns at
  `build()` ([host functions](host-fns.md#in-process-rust-host-providers)).

## The host future record and wire protocol

The host layer (`ProviderDriver` in `rut-host`) owns the host-future
table. On `call_async`:

1. it allocates a generation-tagged `fut_id` and **pre-registers** the
   record before invoking the provider's `rut_host_call_async_v1` (core
   lanes) or component `call-async` with `token = fut_id` (a wake or
   completion arriving early is accepted, never treated as foreign);
2. the provider returns `0` / accepts the async call (running) or fails
   at startup (host synthesizes a terminal FAILED host future, retiring
   the id; a trap does the same);
3. the host performs an **eager first poll at mint** through
   `rut_host_poll_async_v1(fut_id)` on core lanes (this is also the first
   invocation of an `AsyncPoll::Poll` continuation stored by `call_async`)
   / through the component adapter's completion state (a ready outcome
   settles, otherwise the record stays pending on `WakeSource::WasiComponent`):
   - `Ready(Ok/Failed/Cancelled)` — immediate terminal host future: on
     core lanes the adapter validates/copies/frees its result block and
     returns a normalized `ProviderOutcome { status, refs, payload }`;
     the component lane returns the canonical-ABI `outcome` directly.
     `ProviderDriver` normalizes either into a packet (`PacketHeader`
     status + `opaque_refs`, translating local opaque handles);
   - pending — still running; the record stays in the host table with an
     explicit wake source (native wake registration, browser pending
     fetch id, timer, or `WakeSource::WasiComponent` for a component
     `call-async`). For a `Polling` provider future the stored
     continuation stays in the provider SDK for the next `poll_async`
     turn (repeated `Pending` keeps it; nested `Poll` replaces it);
   - negative/trap → terminal FAILED trap for that future.

An in-process Rust row follows the same record lifecycle without the
external wire: the guest args packet is decoded directly to
`HostValue`/`HostOpaque`/handles, the handler yields a `Box<dyn RustFuture>`, the
record gets a generation-tagged `fut_id` and eager first poll, `Pending {
wakeable: true }` records `WakeSource::Rust` with the queued `RustWake`
signal, and `Ready`/`Cancelled` settle through exactly the same
host-future status/read/release hooks and runtime settle path. No
`call_async`/`poll_async`/result-block export is invoked and nothing is
written to guest memory until the runtime's own settle/read path.

Guest `FutureFromHost { desc }` checks the record through the runtime's
`rut:engine` hooks:

| hook | contract |
|---|---|
| `host_future_status(handle) -> i32` | `0 RUNNING / 1 DONE / 2 FAILED / 3 CANCELLED`; `-1` malformed `<= 0` or unknown |
| `host_future_len(handle) -> i64` | `>= 0` bytes, `-1` malformed/unknown (returned as `u64` bits in i64) |
| `host_future_read(handle, dst, len) -> i32` | `0` ok — copies bytes and **transfers** packet/pin ownership; `-1` malformed/unknown; `-2` buffer too small (leaves ownership on the record) |
| `host_future_release(handle) -> ()` | idempotent; frees the record and drops pins only if still owned; unknown is a no-op |
| `host_future_cancel(handle) -> i32` | `0` known/cancelled/terminal or unknown positive (idempotent), `-1` only malformed `<= 0` |

If `host_future_status` is already terminal, the runtime allocates a guest
temp buffer via `rut_runtime_host_buffer`, reads the packet (a failed
read releases NOTHING; ownership stays on the record), decodes
status-dependent (OK row-shape, FAILED `TrapPacket`, CANCELLED), and on
success transfers opaque pins to the future cell; only after a successful
read that fails to decode does it release header `opaque_refs` once. It
then calls `host_future_release` once. If running, it creates a `Host`
cell/map entry.

While a host future is pending, each engine drive turn polls the record
through `ProviderDriver` (`poll_async`); for a `Polling` provider future
that re-invokes the stored continuation outside the SDK state lock (a
pending fetch is only polled on these turns/wakes, with no busy loop). A
terminal result is normalized to a packet, staged into the runtime temp
buffer via `rut_runtime_host_buffer(len)`, and delivered with:

```text
rut_runtime_host_future_settle(host_fut_handle: i32,
                               packet_ptr: i32,
                               packet_len: i32) -> i32
```

The status comes from `PacketHeader.status` (no separate status
argument). Returns `0` handled/ignored (including late/unknown/foreign)
or `-2` malformed/decode protocol error (engine terminal
`InvalidPacket`). The runtime reads the self-describing header,
releases `opaque_refs` via `opaque_drop` on failure/unknown/error, and
on OK **validates the full packet shape before allocating cells**, then
decodes; a malformed payload drops the partially built cells and
releases only unconsumed pins. Any heap allocation failure is a direct
terminal `OutOfMemory` trap (the explicit heap has no partial-allocation
return path). Settle is the sole freer of the temp buffer on every
called path. `host_buffer` returning `0` (OOM) is a terminal
`OutOfMemory`: the engine skips settle and the ordered reset bumps the
`OpaqueTable` generation as sole release authority (no double release).

Cancellation/drop of a rut future calls `host_future_cancel`, which
reaches the provider's `rut_host_cancel_async_v1` barrier on core lanes
(`0` = cancelled/released or unknown; negative error; trap = reset
failure) or the component WIT `cancel(token)` / task cancel-and-drop on
the component lane (settling the host future as Cancelled).
Provider cancel removes and drops any stored SDK continuation, and the
wasmi adapter cancels every browser fetch id mapped to that `fut_id`
through `CapabilityHost::fetch_cancel` (aborting the browser fetch) and
clears the mapping. Provider `reset` similarly drains every remaining
mapped fetch id, calls `CapabilityHost::fetch_cancel` for each, clears the
wake state, and runs `rut_host_reset_v1` (the SDK drops continuations).
Stale/late wakes are generation-fenced. Abort/`abandon` and engine drop
run the same ordered cancel/reset teardown, so no orphan pending fetch id
or late wake into a freed future remains.

## The sync twin — result tokens

A synchronous host row's `rut_host_call_v1` returns a result block; the
bridge validates/copies/normalizes it into a packet and stores it behind
a token (`token > 0`). The runtime's `AdoptHostResult` uses the parallel
hooks:

| hook | contract |
|---|---|
| `host_result_status(token) -> i32` | `>= 0` status, `-1` malformed/unknown/retired |
| `host_result_len(token) -> i64` | `>= 0` bytes, `-1` malformed/unknown |
| `host_result_read(token, dst, len) -> i32` | `0` ok transfers pins; `-1` invalid; `-2` too small leaves on token |
| `host_result_release(token) -> ()` | idempotent; unknown/malformed no-op |

The token owns the normalized packet + pins; a successful read transfers
them to the copied buffer, a failed read leaves them on the token; the
runtime always releases the token on every path. A sync provider result
of `CANCELLED` maps to a FAILED trap result kind `Cancelled` (never a
cancelled success).

## Wake sources and the unwakeable rule

Every running host-future record tracks explicit wake sources: native
wake registration (`RutHostApiV1.wake` → engine wake queue), browser
pending fetch ids (`BrowserFetch(id)` from the provider's `fetch_by_fut`
mapping; the JS Promise resolves the generation-fenced table and invokes
the wake callback, scheduling a later `resume()` that re-invokes the
stored `AsyncPoll::Poll` continuation), a timer, `WakeSource::Rust` (a
Rust future's `RustWake` callback queues its fut id for the next engine
poll), or `WakeSource::WasiComponent` (the component worker's
`call-async` completion records the outcome and wakes the engine).
Provider/future host workers may resolve from host threads; they never
touch guest cells and the wake callback never re-enters the guest. A
running record with **zero** wake sources is `DriveOutcome::Unwakeable`
(or boot-refused for a `PendingUnwakeable` row): the top-level driver
converts it to a `TrapKind::UnwakeablePending` terminal trap + ordered
reset, never a block or spin. `Wait::Block` (native) blocks only on
wakeable sources; the browser drives `Wait::NonBlock` exclusively with
`nextDeadline` and `resume()`.

## The embedder's loop

External artifact providers are bound entirely by manifest/policy — the
embedder writes no handler closures; `kind: "rust"` rows require one
explicit native-only `rust_provider`/`rust_provider_for` registration per
exact package `Spec` (enumerable through `CompiledRun::rust_provider_targets`):

```rust
let compiled = rut_driver::Session::builder()
    .bundle(program)
    .build()
    .compile()?;
// provider_targets() -> allowlist any native artifacts
// rust_provider_targets() -> exact package_hash/row_count per kind:"rust" package
let input = compiled.into_engine_input()?;
let mut engine = rut_wasmtime::Engine::builder(input)
    .provider_policy(policy)
    .limits(limits)
    .rust_provider(myhost_provider) // native-only; or .rust_provider_for(hash, provider)
    .build()?;
engine.call_offer::<_, ()>("main", ())?;
engine.drive(rut_host::Wait::Block)?;      // idle or trap
```

The browser has no Rust provider registration: it ignores rust
declarations and serves a mixed `rust` + `web-wasm` package through its
`web-wasm` provider; a package whose demands are covered only by rust
fails browser boot loudly missing a `web-wasm` provider.

`drive` runs turns: clock advance → ready task polls → host-future polls
→ settle → drain → repeat, until `Idle`, `Blocked { next_deadline }`
(virtual-clock host), or `Unwakeable`. The browser's `RutEngine` runs the
same driver with `ClockMode::Virtual`/`Wait::NonBlock` and `Date.now`
([the browser wasm engine](browser.md)).

## In-tree users

The standard `http` package's `http_send` (`net/index.rut`), `http_body`
and `http_stream_next` (`stream/index.rut`) are `export host async
function` rows; its `wasi` 0.3 component provider implements them over
`wasi:http` (the host's outgoing handler, driven on the component
adapter's host worker and settling through `WakeSource::WasiComponent`),
and its `web-wasm` provider implements them over the `browser:fetch`
capability. The wasm `http_send` starts the fetch once and returns an
`AsyncPoll::Poll` continuation over the fetch id; pending fetches
register `BrowserFetch(id)` wake sources and are polled through
`rut_provider::fetch::poll_fetch` on engine turns until a terminal take
consumes the id, while cancellation/reset cancels mapped fetch ids.
Mount `pkgs/http/rut` (or its source zip); the native host's default
`wasi:http` grant needs no allowlist — the full walkthrough is
[the GitHub viewer example](../examples/06-github-viewer-cli.md).

Plain `host function` rows (synchronous, run to completion inside the
crossing) are the other half of the boundary — see [embedding and native
modules](embedding.md) and [providers](providers.md).

`examples/rust-embed-host` exercises the in-process Rust path: its
`rust_host` package declares `{ "kind": "rust", "abi": 1 }` and the
example's `RustProvider` supplies a sync `ping`, an async `load`
(`RustFuture`), and opaque `box_new`/`box_get` rows with no artifact
file; the native engine registers it with
`.rust_provider_for(package_hash, provider)`.
