# The runtime and core wasm

A rut program does not run in a custom instruction interpreter. The
compiler emits **structured core wasm** for the program, and a separate,
precompiled **`rut-runtime`** core module — committed as
`crates/rut-runtime/artifacts/rut_runtime.wasm` — provides the heap,
values, futures/tasks, disposal, faults, and builtin intrinsics. Both the
native engine (`rut-wasmtime`, wasmtime JIT + `wasmtime-wasi` p3 for
WASI 0.3 component providers + `wasmtime-wasi-http` p3) and the browser
engine (`rut-wasmi` inside `rut-wasm`) instantiate the exact same runtime
and guest modules in one shared Memory and one shared funcref Table.

## One guest thread

The rut language and guest execution are **single-threaded**: a program
is one guest task on one engine-owned thread, driving one `Memory`, one
funcref `Table`, one runtime stack, and cooperative futures/tasks that
interleave on that thread rather than run in parallel. The guest-wasm
contract exposes no wasm threads, atomics, shared memory, spawn/join, or
parallel-loop surface, and guest modules stay within the portable
feature allowlist that excludes `threads` and atomics; guest state is
engine-thread-owned and reached only by the engine's driving thread.
Host-side work (native provider workers, the WASI component adapter's
host worker, browser callbacks, embedder Rust) may run on OS threads, but
host threads never read or write guest cells or linear memory; a
host-future wake is a host-side signal only, queueing work for the engine
thread and never re-entering the guest.

## The shared linear memory and table

The engine creates **one** `Memory` and **one** funcref `Table`:

- `rut:memory.memory` — imported by runtime and guest as `(min 0, no
  max)`; the engine chooses initial/maximum pages from the layout and
  heap limit.
- `rut:table.table` — imported by runtime as `(funcref, min 0, no max)`,
  by the guest as `(funcref, min = max = table_size)`. The engine creates
  it with `initial = maximum = table_size`; there is no `table.grow`.
  The guest's active element segments fill `0..table_size`; the runtime
  emits no table entries and never grows the table. Runtime glue
  trampolines (`glue.wat`) `call_indirect` over guest-owned indices;
  descriptors carry table indices.

Boot order (both engines, shared `rut-host` turn driver):

1. instantiate the runtime module, then the guest module (linking
   runtime exports/globals into guest imports; active segments fill table
   + static data);
2. write `__fuel = -1` and `__fuel_used = 0` (glue defaults these; the
   host writes them defensively before init);
3. call `rut_runtime_init(static_end, heap_limit_bytes)` (`0` =
   uncapped heap) to record the allocator limit/start;
4. set the session budget, clock, and provider bindings;
5. run offers / drive tasks.

A fresh session reset drops and recreates the Store, Memory, Table, and
runtime heap.

## Memory layout

All fixed regions sit below `STATIC_BASE = 0x400000`:

| constant (`rut-abi::layout`) | value | meaning |
|---|---|---|
| `RUNTIME_STACK_BASE` / `RUNTIME_STACK_BYTES` | `0` / `0x80000` (512 KiB) | Rust linear stack; wasm-ld `--stack-first`, `__stack_pointer` starts at `0x80000` and grows down; the post-link guard turns every write below `0` or above `0x80000` into stackless `terminal_fault(OutOfMemory)` |
| `RUNTIME_DATA_BASE` / `RUNTIME_DATA_BYTES` | `0x80000` / `0x40000` (256 KiB) | link-script fixed runtime data |
| `SHADOW_STACK_BASE` / `SHADOW_FRAME_BYTES` / `SHADOW_STACK_FRAMES` / `SHADOW_STACK_BYTES` | `0xC0000` / `16` / `1024` / `0x4000` | active-function trace frames `(fn_id, call_site_id)`; overflow → `ShadowStackOverflow` |
| `TRAP_SCRATCH_BASE` / `TRAP_SCRATCH_BYTES` | `0xC4000` / `0x10000` (64 KiB) | fixed scratch for bounded terminal `TrapPacket` bytes |
| `TRAP_SLOT_BASE` / `TRAP_SLOT_BYTES` | `0xD4000` / `16` | fixed slot storing the terminal trap byte length |
| `STATIC_BASE` | `0x400000` | `.. static_end`: guest static data |
| heap | `heap_start = align_up(static_end, 16)` | `INITIAL_HEAP_BYTES = 256 KiB` initial; limit per `heap_limit_bytes` |

Engine pages: initial = `ceil((heap_start + 256 KiB) / 64 KiB)` (covers
runtime regions, static data, and aligned heap start); maximum =
`max(initial, ceil((heap_start + clamp(limit)) / 64 KiB))` with
saturating add and a 2 GiB / 32768-page cap (`0` uncapped ⇒ 2 GiB;
`u64` > `i64::MAX` clamps to `i64::MAX` for the i64 runtime ABI). All
valid wasm pointers stay < 2 GiB so they remain positive `i32`; only `0`
is null. Native provider result pointers are target-width `*mut u8`
(non-null, 8-aligned, header readable, payload ≤ 256 MiB; trusted
in-process code, no linear-memory bounds claim).

## Static data

The static pool holds only **immutable language data and metadata**:

- `str` literal cells and their UTF-8 buffers;
- descriptors (type layout, ref-field masks, disposal/release table
  indices, weak flags), vtables / member-slot tables, trace metadata
  (function names, module paths, spans and call-site tables),
  release/disposal indices, const string pool entries.

Static addresses carry the rc sentinel: clone/drop are no-ops, a `Weak`
watching static yields `nil`, and static data is never written or freed.
`bytes` and composite literals allocate fresh heap cells at their literal
sites. Guest shadow-stack frames use `(fn_id, call_site_id)` pairs: push
`(fn_id, 0)` at function entry (root and leaf included), update the
current frame's `call_site_id` at each call site / host crossing (never
push a second frame), and pop on every return, early exit, and
fault-cleanup path. A terminal wasm trap unwinds without pops; terminal
capture reads the header before reset, and reset clears the shadow
header.

## The runtime ABI

`rut-abi::runtime` is the authoritative symbol/signature table; the
runtime module exports the complete ABI plus `rut_runtime_fuel_exhausted`
and imports runtime hooks from `rut:engine`:

- `fuel_exhausted`, `fatal_trap(kind)`, `opaque_retain(handle)`,
  `opaque_drop(handle)`;
- host-future hooks `host_future_cancel/status/len/read/release`;
- host-result hooks `host_result_status/len/read/release`.

The hooks follow strict ownership rules:

- `host_future_read` / `host_result_read` return `0` ok (transfers
  ownership/pins), `-1` malformed/unknown, `-2` buffer too small (leaves
  ownership on the record/token). A negative read never releases the
  packet's `opaque_refs`; the runtime releases pins only after a
  successful `read(0)` followed by a decode failure, exactly once.
- `opaque_drop` returns `0` after decrement/release or an idempotent
  no-op for unknown positive handles, `-1` only for malformed `<= 0`.
- `host_future_cancel` is idempotent (`0` known/unknown positive, `-1`
  only malformed).

The runtime exports:

- tasks/futures/clock: `rut_runtime_ready`,
  `rut_runtime_task_poll_fn/fut/state_ptr`,
  `rut_runtime_complete_poll(task, status)`, `rut_runtime_pending`,
  `rut_runtime_next_deadline`, `rut_runtime_advance(now_ms)`,
  `rut_runtime_cancel_all`, `rut_runtime_cancel_task`,
  `rut_runtime_future_cancelled`, `rut_runtime_drain`,
  `rut_runtime_temp_alloc/temp_free`, `rut_runtime_packet_alloc/
  packet_free`, `rut_runtime_host_buffer`,
  `rut_runtime_host_future_settle`;
- launchers: `launch`, `abort`, `sleep`, `race2`, `race_all`,
  `completer`, `resolve`;
- values: retention/release/clone/move, record/field, scalar/option/
  tuple/array/str/bytes/map operations, string/bytes helpers, format —
  the `rut-abi::runtime::values` table;
- trace/opaque wrappers: `rut_runtime_trace_push/trace_site/trace_pop`,
  `rut_runtime_site_set(span_start, span_end, trace_meta)`,
  `rut_runtime_opaque_retain/opaque_drop`;
- faults: `fault_pending`, `fault_take`, `fault_raise`, `trap_len`,
  `trap_read`, `trap_free`, `terminal_trap(handle)`,
  `terminal_trap_take`, `terminal_trap_len`, `terminal_fault(kind)`,
  `fault_new`;
- heap: `rut_runtime_heap_used`, `rut_runtime_heap_peak`;
- builtin intrinsics (the canonical `rut-abi::runtime::IntrinsicTable` catalog): `rut_runtime_reflect_*`,
  `rut_runtime_stack_trace_capture/render`, `rut_runtime_weak_*`,
  `rut_runtime_codec_*`, and the launcher exports.

Poll statuses are `PENDING=0, DONE=1, FAILED=2, CANCELLED=3`; host
future status `RUNNING=0, DONE=1, FAILED=2, CANCELLED=3`; packet/result
status `OK=0, FAILED=1, CANCELLED=2`.

## Fuel

Fuel globals are exported by `glue.wat` as mutable `i64`:
`__fuel` initialized `-1`, `__fuel_used` initialized `0`. Semantics:

- `__fuel < 0` means **uncapped**: no decrement, telemetry still
  increments (saturating at `i64::MAX`).
- Positive `__fuel` is decremented by each checkpoint's `cost` (always 1
  today); when remaining `__fuel < cost`, the checkpoint calls
  `rut_runtime_fuel_exhausted`, which calls the host `fuel_exhausted`
  hook and then `unreachable` — a terminal wasm trap.
- Compiler checkpoints are inserted at every typed function entry (async
  poll functions, release thunks, helper functions, offer adapters) and
  every loop-body entry; runtime loops carry their own `fuel_check`.
- `__fuel_used` starts at 0 for a fresh runtime instance and saturates at
  `i64::MAX`. Terminal reset snapshots/adds `__fuel_used` before
  clearing (`HostEngine::fuel_used` is cumulative across calls and
  automatic trap resets since creation or the last explicit `reset`).

The host maps `Limits.fuel: u64` to `__fuel` (`0` ⇒ `-1` uncapped;
positive clamps to `i64::MAX`), sets it before the first offer/drive, and
may renew it only while no wasm frame is active (`set_fuel`). A
top-level invocation/session consumes one budget; `resume` never
refuels. `Limits.cancel_fuel` is a separate fresh allowance for graceful
cancellation (`0` = uncapped): the host saves session counters, sets
`__fuel` to the cancel allowance, drives cancel to idle (disposal still
runs even if the session fuel was zero), restores the saved counters
discarding cancel increments, and discards the cancelled session.

## Faults and traps

A **catchable language fault** uses the runtime fault slot:
`fault_pending` reports one, `fault_take` moves the trap handle into a
local and clears the slot, cleanup runs (`release_fn`), then the
function either re-raises via `fault_raise` or rejects a future with
`FutureReject`. A fault raised during cleanup escalates: take the new
handle and call `terminal_trap(handle)` (the full trap is preserved).
Division/remainder by zero, signed overflow, bad shift, float-to-int
truncation, index bounds, option unwrap/nil deref, invalid cast/unbox,
panics/asserts, and missing map keys all produce explicit fault handles
with a primary site `(module, span, line, col)` and call frames — never
reliance on raw wasm traps. Every guest body (including async poll and
release frames) pushes a trace frame carrying its module path; the
compiler installs the site with `rut_runtime_site_set(span_start,
span_end, trace_meta)` at expression guard sites (deduped while
unchanged), and runtime helper faults read the state's one trap-site
register `(module_path, span_start, span_end, line, col)`. Bounds faults
carry the failing index/range and length; length faults carry the
operation and the negative value.

A **terminal trap** (`OutOfFuel`, `OutOfMemory`, shadow overflow,
malformed provider protocol, host wasm trap) encodes a bounded
`TrapPacket` into the fixed `TRAP_SCRATCH` region and stores the length
in the fixed slot; the engine reads `terminal_trap_take()` +
`terminal_trap_len()` **before** reset directly via `GuestMemory` (no
guest allocation, no checkpoint, no heap access — so OutOfFuel/OutOfMemory
cannot re-trap during readback), then performs the ordered hard reset.
The packet carries the last known site/frames. Guest `[disposal]` does
not run on reset; provider finalizers/reset still run in teardown.

`TrapPacket` v2 layout (little-endian):

```text
{ kind: u32, flags: u32 (bit0 = TRUNCATED),
  site_present: u32, site_module: u32,
  site_span_start: u32, site_span_end: u32,
  site_line: u32, site_col: u32,
  message_len: u32, module_count: u32,
  module_bytes_len: u32, frame_count: u32 }    // 48-byte fixed header
module_table: [(off: u32, len: u32); module_count]
module_bytes: [u8; module_bytes_len]           // UTF-8 paths, <= 512 B each
message_utf8: [u8; message_len]                // <= 16 KiB, UTF-8-boundary
frames: [(module_idx: u32, line: u32, col: u32); frame_count] // <= 64, keep first
```

Maximum encoded size is 48 + 65*8 + 65*512 + 16384 + 64*12 = 51 000
bytes (< 64 KiB). Truncation (message or path on a UTF-8 boundary, more
than 64 frames, or the 64 KiB total cap) sets `TRUNCATED` and drops
trailing frames. No source text or function-name pool rides in the
packet; only module paths, the message, and frame positions.

## Queued disposal

Refcount-to-zero destroys a cell through the **queued disposal law**:

1. a refcount hit zero pins the cell and nulls its weak watchers before
   any user code runs;
2. the cell is queued (not disposed inline);
3. `rut_runtime_drain()` drains the queue LIFO, looping until empty, and
   is called at call/drive boundaries (after each offer/poll turn, before
   returning);
4. a dispose body runs with the pinned cell; after the body, fields
   release in declaration/sum/array/opaque/closure order through an
   explicit iterative runtime worklist (`RVec<i32, HeapAlloc>` over
   `state().alloc`), never recursive `release` calls on the wasm stack;
   worklist allocation failure is terminal `OutOfMemory`, and a deep
   linked list completes without a raw wasm trap;
5. cancellation drops locals at suspension points through the same
   queue/drain; static/immortal cells skip disposal;
6. a catchable fault inside a dispose body escalates to a terminal reset
   preserving the full trap handle.

A `[disposal]` hook is engine-only: every source method call to it is
refused at compile time naming the cell-death hook, and `DisposalContext`
is engine-minted.

The host's opaque last-drop release queue is flushed at the same
boundaries, so provider drops are deterministic without running inline
inside guest release.

## Opaque handoff

`opaque` has two distinct layers:

- **Language erasure boxes** are ordinary runtime heap cells with
  checked downcast/identity/inner release (`opaque(v)`,
  `opaque::downcast::<T>`, `unopaque::<T>`).
- **Provider opaque handles** are global handles in `rut-host`'s
  `OpaqueTable`: a refcount + local mapping table with a generation
  fence. Packet occurrences are listed in `opaque_refs` (one global pin
  each). A successful decode transfers each pin to the guest cell or
  `HostOpaque` exactly once (no extra retain); failed/unknown/late/cancel
  paths release each pin via `opaque_drop` once. Provider-local handles
  (`u32`, `0` = null) are translated/deduped/refcounted by
  `ProviderDriver`. `opaque(nil)` crosses as provider null handle 0;
  a non-nil rut erasure box without a provider handle crossing a provider
  row faults `Invalid`.

On terminal reset, the `OpaqueTable` generation is bumped atomically as
the **sole release authority** (stale tokens/drops become no-ops) and the
queued normal last-drop release queue is flushed; all still-live
handles/provider resources are dropped once during ordered teardown
before provider reset/recreate. No queued drop fires after reset.

## The runtime build artifact

`scripts/build-runtime-wasm.sh` builds `rut_runtime.wasm` from the
no_std runtime core + `glue.wat` with the pinned stable `1.100.0`
toolchain and the fixed flags in `scripts/wasm-flags.env`:

- runtime core flags: `--import-memory` / `--no-entry`, no own memory;
  `-C target-cpu=mvp` with the pinned feature disables; `.ld` with
  `--stack-first -z stack-size=0x80000`;
- a deterministic post-link transform (`wasmparser` + `wasm-encoder
  =0.240.0`) inserts an out-of-memory guard after every
  `__stack_pointer` `global.set`; the validator asserts every write is
  guarded;
- guest modules use the same pinned flags plus `--no-entry` and may only
  re-export imported memory;
- `web-wasm` core provider modules use MODULE flags (own exported
  `memory`, max ≤ 32768 pages, no `--import-memory`); WASI 0.3 component
  providers are built for `wasm32-wasip3` with the distinct component
  build recipe (no core-module memory/no-entry flags) and validated as
  components.

`--check` reproduces and validates imports/exports/globals/limits/
features/thunks byte-for-byte. `rut-wasmcheck` is the one validator used
by the runtime lane, compiler, pack/load, and engines — core module
validation for runtime/guest/`web-wasm` and component validation for
WASI 0.3 providers.
