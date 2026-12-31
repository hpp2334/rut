# Resource limits and fuel

Two knobs make rut safe for third-party code: a **heap budget** and
**fuel**. Both are set at boot, both bind on the runtime's own accounting
inside the guest's shared linear memory — not on the OS — and both
exhaust into **terminal traps** followed by an ordered hard reset. There
is no suspended frame and no fuel resume.

```rust
pub struct Limits {
    pub fuel: u64,                     // checkpoint units; 0 = uncapped
    pub cancel_fuel: u64,              // fresh graceful-cancel allowance; 0 = uncapped
    pub heap_limit_bytes: Option<u64>, // None = uncapped; Some(0) rejected loud
}
```

`Limits::default()` has `fuel: 0`, `cancel_fuel: 1_000_000`, and
`heap_limit_bytes: None`. Browser `run(fuel: bigint, heapBytes: bigint)`
maps `0n` to uncapped (`fuel = 0`, `heap_limit_bytes = None`); positive
fuel is checkpoint units; positive `heapBytes` passes through (values >
`i64::MAX` clamp to `i64::MAX` at the i64 runtime ABI).

## Fuel

- **What a unit counts.** Fuel is a **coarse host budget** measured in
  checkpoints, not per-operation interpreter ticks. The compiler inserts
  `RuntimeIntrinsic::FuelTick { cost: 1 }` at every typed function entry
  (including async poll functions, release thunks, generated helper
  functions, and offer adapters) and at every loop-body entry (`while`,
  C-style `for`, `for-of`, aggregate repetition/array-repeat). Recursion
  is covered by function entry. The runtime core carries the same
  checkpoint (`fuel_check`) at its own loops and long operations (copies,
  equality/hash, release/init walks, task scans, map key work), so runtime
  work is bounded by the same budget. Coarse checkpoint counts are not
  comparable to any older op-count budget.
- **Semantics.** The checkpoint uses the i64 globals
  `__fuel`/`__fuel_used` exported by the runtime glue:
  `__fuel < 0` means **uncapped** — no decrement, telemetry only;
  otherwise `__fuel_used` increments by the cost with a saturation clamp
  at `i64::MAX`, and if remaining `__fuel < cost`, the checkpoint calls
  `rut_runtime_fuel_exhausted` (which calls the host `fuel_exhausted`
  hook) then `unreachable`. Otherwise `__fuel -= cost`,
  `__fuel_used += cost`.
- **Budget lifetime.** One budget covers one top-level invocation/session:
  a native `call_offer` plus its derived `drive` turns, or one browser
  `run` session including its `resume()` legs. `resume()` **never adds
  fuel** and has no fuel argument; if remaining budget is below the next
  checkpoint cost, the next checkpoint traps `OutOfFuel`. Native hosts
  may renew only while no guest frame is active:
  `HostEngine::set_fuel(&mut self, fuel: u64) -> Result<(), FuelError>`
  refuses while a wasm call is active and is persistent for subsequent
  top-level invocations until changed or `reset()` (a fresh engine
  defaults to `Limits.fuel`). Browser `run` is a full fresh session reset
  using its `fuel` argument.
- **Uncapped encoding.** Native `Limits.fuel: u64` maps `0` to `__fuel =
  -1`; a positive value clamps to `i64::MAX` (documented clamp; no
  overflow/negative remainder). The glue initializes `__fuel = -1` /
  `__fuel_used = 0`; the host writes both defensively before
  `rut_runtime_init` and sets the session budget before the first
  offer/drive. A fresh runtime instance starts `__fuel_used = 0`.
- **Exhaustion is terminal.** `OutOfFuel` unwinds to the host as a
  terminal trap (`TrapKind::OutOfFuel`). The engine reads the bounded
  terminal `TrapPacket` (v2: primary site plus up to 64 frames) from
  fixed scratch before teardown, then runs the
  ordered hard reset: quiesce/cancel provider futures/wakes → atomically
  bump the `OpaqueTable` generation + flush queued release queue + drop
  remaining live handles/provider resources once → provider reset
  (`rut_host_reset_v1` on core lanes; component cancel/drop on WASI) and
  capability-host reset → drop/recreate external provider instances and
  the guest Store, Memory, and Table. No frame remains suspended;
  `resume()` never continues a fuel trap; a fresh `call`/`run` retries
  with a new budget. The reset tears the guest down wholesale.
- **Reporting.** Native `HostEngine::fuel_used()` is cumulative across
  calls and automatic trap resets since creation or the last explicit
  `reset()` (automatic reset snapshots/adds `__fuel_used` before
  clearing; explicit `reset()` clears it). Browser `RunResult.fuelUsed`
  is a u64 decimal string cumulative across `run`+`resume` for that
  session; a trap envelope reports usage up to the trap; a fresh `run`
  resets it to `"0"`; `abandon`/compile replacement discards the cancelled
  session (next envelope `"0"`); cancel fuel is not charged to session
  `fuelUsed`; any cancel-escalated hard-reset trap is reported in
  `abandon`'s JSON result.
- **Graceful cancel allowance.** `Limits.cancel_fuel` (default
  1_000_000) is a separate fresh allowance independent of remaining
  session fuel. The host protocol: save session `__fuel`/`__fuel_used`,
  set `__fuel` to the cancel allowance (`-1` if 0), drive cancel to idle,
  restore the saved session counters discarding cancel increments, and
  discard the cancelled session. Cancel-allowance exhaustion or a
  terminal fault during cancel escalates to a hard reset preserving the
  full trap handle.

## The heap budget

| | |
|---|---|
| **What counts** | every runtime heap allocation: its charged size = per-allocation header reservation + requested payload size, rounded up to 16 bytes |
| **What does not** | guest static data (immutable `string` literals + metadata), host-side Rust state, provider memory |
| **Check points** | every allocation route, through the one explicit pinned `Heap`/`HeapAlloc`: cell mint, array/map growth, string/bytes concat, future/task/state records, decode/copy cells, temp/packet buffers, teardown worklist |
| **On failure** | direct terminal `OutOfMemory` (`TrapKind::OutOfMemory`) — the live-budget check (`used + charge <= limit`), overflow/pointer checks, and the region/engine-memory bounds run **before** handing the allocation to the backend or writing payload bytes; there is no `Option`/null result, no partial allocation, and no cleanup, rollback, or error-return path |
| **Pages** | initial pages = `ceil((heap_start + 256 KiB)/64 KiB)`; max = `max(initial, ceil((heap_start + heap_limit)/64 KiB))` saturating, capped at 2 GiB/32768 pages (`0` uncapped ⇒ 2 GiB); `heap_start = align_up(static_end, 16)`; limits clamp to `i64::MAX` |
| **Observability** | `rut_runtime_heap_used` / `HostEngine::heap_used()` / browser `heapBytes` = current live bytes; `rut_runtime_heap_peak` = session high-water mark |

`Limits.heap_limit_bytes: Some(0)` is refused loud at engine build
(`Err`), not treated as a sentinel. The heap limit is recorded by
`rut_runtime_init`; there is no live setter — a larger budget means a
fresh engine/session.

### The allocator

The runtime has **no global allocator** and no `alloc` crate path: it is
`no_std` on `wasm32`, with no `#[global_allocator]`, no `GlobalAlloc`,
and no `alloc::*` containers. The pieces are:

- **Explicit pinned `Heap`.** `RuntimeState` owns one `Heap` field,
  initialized in place at `heap_start = align_up(static_end, 16)` (the
  state itself sits in a static cell, never a heap box); there is no
  `static mut HEAP` metadata. `HeapAlloc` is a `Copy` handle to that one
  pinned heap implementing `allocator_api2::alloc::Allocator`;
  `RuntimeState.alloc: HeapAlloc` is passed explicitly to every runtime
  container.
- **Audited no_std backend.** The allocator backend is pinned
  `dlmalloc = "=0.2.13"` (`default-features = false`), instantiated as
  `Dlmalloc<RegionSystem>` with `new_with_allocator` — never dlmalloc's
  default `System`/global path. `allocator-api2 = "=0.2.22"`
  (`default-features = false`, **no** `alloc` feature) supplies only the
  `Allocator` trait and `Layout`/`AllocError` types. The map uses a
  vendored pinned `rut-hashbrown` 0.15.5 (`third_party/hashbrown`,
  `HashTable<MapSlot, HeapAlloc>`) with the same explicit allocator and
  no `alloc` dependency.
- **Region, growth, and limits.** `RegionSystem` implements
  `dlmalloc::Allocator`; it hands out segments only inside
  `[heap_start, region_cap_end)` with
  `region_cap_end = min(heap_start + limit, 2 GiB)` (`None` capped at
  2 GiB / `MAX_POINTER + 1`), and grows linear memory only through
  checked `memory_grow` calls inside the engine's Memory maximum
  (`max_pages(static_end, limit)` is the hard ceiling). It never releases
  or remaps segments (`remap` null, `free_part`/`free` false,
  `can_release_part` false, `allocates_zeros` false, page size 64 KiB).
  Any backend refusal (region end, memory max, alignment/size overflow)
  becomes the same direct terminal `OutOfMemory` (`Heap::alloc`,
  `alloc_zeroed`, and `realloc` never return failure to callers).
- **Header, kind tags, and accounting.** Every allocation carries an
  `AllocHeader` immediately before its payload (magic, `AllocKind`,
  payload/raw layout, charged bytes) so alignment above 16 works and raw
  frees can verify their origin. `AllocKind` is
  `{ Generic, Temp, Packet, State }`: `State` allocations are zeroed
  before return; `temp_free` refuses a wrong/absent header (`-1`),
  `packet_free` also checks the packet magic, and `free_state` checks the
  state kind. The adapter keeps exact `used` and `peak` counters:
  `alloc`/`realloc` check the charged total against the limit before the
  backend call, record the header, zero state payloads, and on free
  invalidate the header before returning the segment and subtracting the
  charge.
- **Containers.** Every runtime container takes `HeapAlloc` explicitly
  (`rt/support.rs`): `RVec<T, A = HeapAlloc>`, `RBox<T, A>`,
  `RString<A>`, `RQueue<T, A>`, and `RSortedMap<K, V, A>`; the map is
  `RMap` (`rt/map.rs`) over `HashTable<MapSlot, HeapAlloc>` with
  deterministic FNV-1a content hashing, fuel-charged key work, and
  **unordered snapshot iteration** — no insertion order is stored or
  promised. `map::with_capacity(n)` actually reserves
  (`n < 0` is the catchable `Invalid` fault `map::with_capacity: negative
  capacity`; an impossible reservation size is terminal `OutOfMemory`).
- **Failure has one shape.** All allocation helpers and container growth
  either return the allocation or diverge into terminal `OutOfMemory`;
  there is no `try_alloc`, `DecErr::Oom`, null check, or partial-cleanup
  branch in the runtime's allocation routes or compiler-emitted code. The
  compiler emits no null-OOM guards around
  `rut_runtime_temp_alloc`/`packet_alloc` (positive sizes never return 0;
  a semantic size `<= 0` keeps the empty `0` convention). Semantic faults
  (`Invalid`, `NilDeref`, `IndexOutOfBounds`, `Overflow`, …) remain
  catchable.

## The trap contract

| Trap | Raised by | Frame state | Recovery |
|---|---|---|---|
| `OutOfMemory` | heap limit at an allocation check, backend/region/engine-memory refusal, teardown worklist allocation, or the runtime stack guard | terminal; no partial allocation or cleanup path | ordered hard reset + fresh session |
| `OutOfFuel` | checkpoint saw remaining `__fuel < cost` | terminal | ordered hard reset; next run has a fresh budget |
| `ShadowStackOverflow` | trace shadow stack full | terminal | ordered hard reset |
| catchable faults (`Overflow`, `DivByZero`, `IndexOutOfBounds`, `NilDeref`, `BadUnbox`, `Panic`, `Invalid`, …) | explicit compiler-emitted checks / runtime intrinsics | runtime fault slot take/clear + cleanup | propagated as values/faults; a future rejects with the trap |

`OutOfMemory` is always terminal: there is no partial-allocation cleanup
or rollback path and no allocation API that returns an error to guest or
host code. Cell teardown releases container children through an explicit
runtime worklist (`RVec<i32, HeapAlloc>` over `state().alloc`), never
recursive `release` calls on the wasm stack: a deep linked list drops
cleanly without a raw wasm `Invalid`/backtrace, and a genuine resource
limit (including worklist allocation failure) is a clean terminal trap
with source metadata. Terminal trap readback runs from fixed
`TRAP_SCRATCH`/`TRAP_SLOT` regions with no checkpoints and no heap
allocation (the engine may set `__fuel = -1`), so
`OutOfFuel`/`OutOfMemory` cannot re-trap during readback; the v2 packet
carries the primary site and frames, and CLI `rut run` renders
`trap: Kind — message`, `  --> module:line:column`, the source line/caret
when available, and one `  at module:line:column` per frame
([Diagnostics](diagnostics.md)).

## Hang detection

The host owns time; the recipes differ by embedder:

| Host | Recipe |
|---|---|
| native service / CLI | finite `fuel` or uncapped; a terminal `OutOfFuel` traps + resets; `drive(Wait::Block)` waits only on real wake sources |
| UI / game | drive frames with `Wait::NonBlock` under a virtual clock, renew `set_fuel` per frame (idle only); a runaway script starves at the next checkpoint |
| wasm page | grant finite fuel; a new `run` after a trap starts fresh with a fresh budget; `nextDeadline` + `resume()` drive pending timers/fetches |
| tests | finite fuel + the virtual clock (`set_now`) → fully deterministic hang proofs |

One hang no recipe sees: a pending host future with **zero wake sources**.
The engine does not spin or block on it: a running host-future record
with no wake source makes the driver answer `DriveOutcome::Unwakeable`,
which the top-level driver converts to a terminal `UnwakeablePending`
trap + ordered reset. A provider row that returns
`AsyncPoll::PendingUnwakeable` is exactly such a zero-wake-source future
on the `web-wasm` core lane. WASI 0.3 component async rows are wakeable
(`WakeSource::WasiComponent` from the component adapter's host worker),
and a browser fetch carries `BrowserFetch(id)`; a pending fetch with no
wake callback still parks until a later `resume()`.

Anything blocking that cannot be bounded by fuel (IO, locks) belongs on a
host worker thread — the WASI component adapter's host worker or a Rust
provider/embedder worker — that signals the host wake hook and delivers
through a host future; the guest thread never blocks on it
([the host futures bridge](host-futures.md)).

## Fairness

Within one session, the ready queue is **two-level**: a priority FIFO
deque holds inline cold children and woken waiters, and unrelated
root/launched ready tasks sit FIFO behind it. A cold child completes
before unrelated ready tasks (depth-first continuation), while timer
order by `(deadline, sequence)` is preserved. A poll turn runs one task
to its next suspension/return; fuel bounds each of those runs.
