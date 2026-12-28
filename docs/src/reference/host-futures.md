# The host futures bridge

A rut `host async function` is backed by a provider artifact's async row.
There is no per-call Rust closure and no engine callback API: the provider
is a fixed-ABI module/library whose async rows return a future id, are
polled by the host layer, and deliver their result through the runtime's
host-future hooks. The embedder never touches a rut cell; providers never
re-enter the guest.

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

## The provider side — `async_row!`

```rust
use rut_provider::{provider, async_row, AsyncPoll, RowOutcome};

async fn fetch_impl(url: String) -> AsyncPoll<Vec<u8>> {
    // start work on a worker; resolve later from its thread:
    let id = rut_provider::current_fut_id();
    std::thread::spawn(move || {
        let data = std::fs::read(&url).unwrap_or_default();
        rut_provider::resolve_async(id, RowOutcome::Ok(data));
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
  terminal `UnwakeablePending` trap + reset).

`rut_provider::wake(fut_id)` is the only provider→host signal: for a
native provider it calls the host vtable's `wake(userdata, fut_id)`; for
a wasm provider it imports `rut:provider_api.wake(fut_id)`. `wake`
returns `0` accepted / negative invalid. Browser `web-wasm` providers
have no threads: completion is driven by capability Promise wakes in the
host bridge (e.g. `browser:fetch`'s generation-fenced table), and the
guest polls them through the same host-future record machinery. WASI v1
providers cannot wake, so async WASI demands are rejected at boot.

## The host future record and wire protocol

The host layer (`ProviderDriver` in `rut-host`) owns the host-future
table. On `call_async`:

1. it allocates a generation-tagged `fut_id` and **pre-registers** the
   record before invoking the provider's `rut_host_call_async_v1` (a
   wake arriving early is accepted, never treated as foreign);
2. the provider returns `0` (registered/running) or negative (startup
   failure → host synthesizes a terminal FAILED host future, retiring the
   id; a trap does the same);
3. the host performs an **eager first poll at mint** through
   `rut_host_poll_async_v1(fut_id)`:
   - `Ready(Ok/Failed/Cancelled)` — immediate terminal host future;
   - `Ready` result block → the host validates/copies/normalizes the
     block to a packet (`PacketHeader` status + `opaque_refs`) and frees
     it via `rut_host_result_free_v1`;
   - `0` — still pending/running; the record stays in the host table with
     an explicit wake source (native wake registration, browser pending
     fetch id, or timer);
   - negative/trap → terminal FAILED trap for that future.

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
through `ProviderDriver` (`poll_async`). A terminal result is normalized
to a packet, staged into the runtime temp buffer via
`rut_runtime_host_buffer(len)`, and delivered with:

```text
rut_runtime_host_future_settle(host_fut_handle: i32,
                               packet_ptr: i32,
                               packet_len: i32) -> i32
```

The status comes from `PacketHeader.status` (no separate status
argument). Returns `0` handled/ignored (including late/unknown/foreign),
`-1` cleaned OOM (engine terminal `OutOfMemory`), `-2` cleaned malformed
/decode protocol error (engine terminal `InvalidPacket`). The runtime
reads the self-describing header, releases `opaque_refs` via
`opaque_drop` on failure/unknown/error, and on OK **validates the full
packet shape before allocating cells**, then decodes; a partial
allocation failure drops created cells and releases only untransferred
pins. Settle is the sole freer of the temp buffer on every called path.
`host_buffer` returning `0` (OOM) makes the engine skip settle and bump
the `OpaqueTable` generation as sole reset authority (no double release).

Cancellation/drop of a rut future calls `host_future_cancel`, which
reaches the provider's `rut_host_cancel_async_v1` barrier (`0` =
cancelled/released or unknown; negative error; trap = reset failure).
Stale/late wakes are generation-fenced.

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
pending fetch ids (JS Promise resolves the generation-fenced table and
invokes the wake callback), or a timer. A running record with **zero**
wake sources is `DriveOutcome::Unwakeable` (or boot-refused for a
`PendingUnwakeable` row): the top-level driver converts it to a
`TrapKind::UnwakeablePending` terminal trap + ordered reset, never a
block or spin. `Wait::Block` (native) blocks only on wakeable sources;
the browser drives `Wait::NonBlock` exclusively with `nextDeadline` and
`resume()`.

## The embedder's loop

The provider is bound entirely by manifest/policy — the embedder writes
no handler closures:

```rust
let compiled = rut_driver::Session::builder()
    .bundle(program)
    .build()
    .compile()?;
// provider_targets() -> allowlist any native artifacts
let mut engine = rut_wasmtime::Engine::builder(compiled.into_engine_input()?)
    .provider_policy(policy)
    .limits(limits)
    .build()?;
engine.call_offer::<_, ()>("main", ())?;
engine.drive(rut_host::Wait::Block)?;      // idle or trap
```

`drive` runs turns: clock advance → ready task polls → host-future polls
→ settle → drain → repeat, until `Idle`, `Blocked { next_deadline }`
(virtual-clock host), or `Unwakeable`. The browser's `RutEngine` runs the
same driver with `ClockMode::Virtual`/`Wait::NonBlock` and `Date.now`
([the browser wasm engine](browser.md)).

## In-tree users

The standard `http` package's `http_send` (`net/index.rut`), `http_body`
and `http_stream_next` (`stream/index.rut`) are `export host async
function` rows; its native provider implements them with reqwest worker
threads and native wake, and its `web-wasm` provider implements them over
the `browser:fetch` capability. Mount `pkgs/http/rut` (or its source zip)
and let the policy allow the native artifact — the full walkthrough is
[the GitHub viewer example](../examples/06-github-viewer-cli.md).

Plain `host function` rows (synchronous, run to completion inside the
crossing) are the other half of the boundary — see [embedding and native
modules](embedding.md) and [providers](providers.md).
