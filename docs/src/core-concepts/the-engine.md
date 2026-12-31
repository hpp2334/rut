# The execution engine

A compiled rut program is **one guest core-wasm module plus `Emitted`
metadata**, converted by the driver into the engine-neutral
`EngineInput`. Two engines execute that same artifact: native
**`rut-wasmtime`** (wasmtime JIT + WASI 0.3 component providers via
`wasmtime-wasi` p3 / `wasmtime-wasi-http` p3) and browser
**`rut-wasmi`** (wasmi inside `rut-wasm`). Both share one runtime module,
one ABI, one host layer (`rut-host`), and one provider driver. Nothing
interprets a custom instruction stream: the guest module is ordinary
structured core wasm.

## The guest artifact

```text
Emitted {
  module: Vec<u8>            // guest core wasm (structured control, direct calls,
                             //   call_indirect over one shared funcref table)
  static_end: u32            // end of guest static data; heap_start = align_up(static_end, 16)
  table_size: u32            // imported funcref table capacity (guest fills 0..table_size)
  offers: Vec<OfferSig>      // name, export_symbol, params, ret
  host_demands: Vec<HostDemandRow>  // exact Spec, module_path, leaf, row_hash,
                             //   binding_id, type_params, params, ret, is_async
}
```

A compiled guest module:

- imports `rut:memory.memory` (min 0, no max — the engine owns the
  Memory), `rut:table.table` (funcref, min = max = `table_size`), the
  `rut:runtime` functions and the two mutable i64 globals
  `__fuel`/`__fuel_used`, and one uniform host-row import per binding,
  `h{:08x}(args_ptr: i32, args_len: i32) -> i32`;
- exports its offer adapters (`OfferAdapter(args_ptr, args_len) ->
  packet_ptr`), `rut_poll(poll_fn_idx, fut_handle, state_ptr) -> i32`
  (the async poll selector), guest memory re-export, and active element
  segments filling the funcref table;
- contains no start section and no feature outside the pinned MVP +
  mutable-globals + sign-ext + bulk-memory + multi-value allowlist
  (`rut-wasmcheck` validates that at build/boot).

The emitted code walks typed bodies with structured control (`if`/`when`/
`loop`/`for`), locals mapped from typed bindings, `i32` handles for
references, and wasm scalar types for primitives. Arithmetic and
bounds/option/downcast checks lower to explicit guarded runtime calls
that raise a fault handle — catchable language faults never rely on raw
wasm traps. Only engine/internal `unreachable` traps remain raw wasm
traps.

## The runtime and the glue

`crates/rut-runtime` is a `#![no_std]` Rust core plus `glue.wat`,
assembled/linked by `scripts/build-runtime-wasm.sh` into the committed
`artifacts/rut_runtime.wasm` (feature `embed` only exposes those bytes).
The same artifact bytes are included by both engines.

`glue.wat` imports the shared memory/table, defines exported mutable i64
globals `__fuel` (initialized `-1`) and `__fuel_used` (initialized `0`),
defines the runtime ABI wrappers and export `rut_runtime_fuel_exhausted`,
and implements the funcref-table trampolines (`call_indirect` over the
guest-owned table indices). The runtime core holds:

- the one explicit runtime heap: a pinned `Heap` in the runtime state
  with a `HeapAlloc` handle passed to every container, over the region
  starting at `align_up(static_end, 16)`; the backend grows that region
  only through engine-checked linear-memory growth, every allocation
  checks the recorded byte limit (`rut_runtime_init(static_end,
  heap_limit_bytes)`; `0` = uncapped) before any write, and any failure
  is a direct terminal `OutOfMemory` (no `Option`/null/cleanup/rollback
  path); byte accounting is `heap_used`/`heap_peak`;
- values: tagged cells + static type descriptors (60-byte `TypeDesc`:
  layout, ref-field mask, release thunk index at offset 56, no disposal
  slot), clone/retain/release/move, records, arrays, strings/bytes,
  maps, options, tuples;
- future/task/clock machinery: future cells, a two-level ready queue,
  waiter registrations, a timer wheel ordered by `(deadline, seq)`, the
  virtual clock (`advance`, `next_deadline`), `sleep`, `race2`,
  `race_all`, `completer`/`resolve`, `launch`/`abort`, cancellation;
- fault pairs (`fault_pending`/`fault_take`/`fault_raise`, normal trap
  handles, fixed `TRAP_SCRATCH`/`TRAP_SLOT` terminal encoding) and
  `terminal_trap`;
- inline value teardown at refcount zero (weak nulling first, then the
  iterative field/array/map/opaque/closure worklist — no user hook
  runs), opaque retain/drop wrappers (host opaque payload drops are
  flushed by `flush_drops` at offer/drive boundaries), host-future
  settle, temp buffers, packet allocation, value accessors, trace push/
  site/pop;
- builtin intrinsic exports (`rut_runtime_reflect_*`, stack-trace,
  weak, codec, and launcher rows) — builtin rows are lowered to these
  runtime calls and never become provider demands.

There is no guest-disposal hook or drain export: refcount zero is the
entire death path, and cells tear down inline through the iterative
worklist.

Both compiler checkpoints and runtime loops decrement `__fuel` and
increment `__fuel_used` (saturating at `i64::MAX`) via the same globals.
`unreachable` follows every fuel hook call, so exhaustion always traps.

## Memory layout and limits

All regions live below `STATIC_BASE = 0x400000` in the shared linear
memory:

| region | base | size | use |
|---|---|---|---|
| runtime stack | `0x0` | `0x80000` (512 KiB) | Rust linear stack grows down from `0x80000`; bounded writes call `fatal_trap(OutOfMemory)` |
| runtime data | `0x80000` | `0x40000` (256 KiB) | fixed link-script data |
| shadow stack | `0xC0000` | `0x4000` (16 KiB) | 1024 frames × 16 B; one frame per active function; overflow → `ShadowStackOverflow` |
| trap scratch/slot | `0xC4000` | `0x10000` + 16 B | terminal trap bytes + length |
| guest static | `0x400000` | `.. static_end` | immutable `string` literals + descriptors/vtables/trace metadata |
| runtime heap | `align_up(static_end, 16)` | initial 256 KiB, limit per `heap_limit_bytes` | all mutable cells/blocks |

The engine creates one Memory and one funcref Table per session. Initial
pages cover all regions below `STATIC_BASE`, guest static data, and the
initial heap. The maximum pages follow the limit formula
(`ceil((heap_start + heap_limit)/64KiB)`, saturating, capped at 2 GiB /
32768 pages; `0` = uncapped → 2 GiB). All valid wasm pointers stay below
2 GiB so they remain positive `i32`; pointer `0` is the null sentinel.
`Limits.heap_limit_bytes: None` is uncapped; `Some(0)` is refused loud by
policy; `Some(n > i64::MAX)` clamps to `i64::MAX` for the i64 runtime ABI.

Guest static data is limited to immutable `string` literal cells/buffers
plus metadata/descriptors/vtables/trace/release table indices.
Static addresses are immortal (rc sentinel: clone/drop no-op; weak over
static yields `nil`; never written or freed). `bytes` and composite
literals allocate fresh heap cells. Shadow-stack frames record one
`(fn_id, call_site_id)` per active function: push on entry (root/leaf
included), update the current frame's call site at each call/host
crossing (never a second frame), pop on return/early exit/fault cleanup.
Terminal trap capture reads the header before reset and reset clears it.

## Fuel and traps

Fuel is a **coarse host budget**, not a per-operation cost contract.
The compiler inserts `RuntimeIntrinsic::FuelTick { cost: 1 }` at every
typed function entry (including poll functions, release thunks, helper
functions, offer adapters) and at every loop-body entry; the runtime
core carries `fuel_check` in its own loops. The inline render reads the
exported i64 globals, adds `cost` to `__fuel_used` with a saturation
clamp, and when `__fuel >= 0` checks `__fuel < cost` → calls
`rut_runtime_fuel_exhausted` then `unreachable`, else subtracts and
adds. `__fuel = -1` means uncapped (the host passes `0` = uncapped; a
positive `u64` clamps to `i64::MAX`). The budget belongs to one
top-level invocation/session; `resume()` never adds fuel; native hosts
renew only while no guest frame is active (`HostEngine::set_fuel`).

Exhaustion is a **terminal trap** (`TrapKind::OutOfFuel`): the engine
reads the bounded terminal `TrapPacket` from fixed scratch before
teardown (checkpoint-free and heap-free), then runs the ordered hard
reset — quiesce/cancel provider futures/wakes, bump the `OpaqueTable`
generation and flush queued host opaque drops and drop remaining live
handles once, call provider `rut_host_reset_v1`, drop/recreate providers
and the Store/Memory/Table. There is no guest death hook: normal
completion, cancellation, and graceful `abandon()` tear cells down
inline at their last release, and a terminal reset discards the guest
Store/Memory/Table without running guest code.

Catchable language faults (`DivByZero`, `Overflow`, `IndexOutOfBounds`,
`NilDeref`, `BadUnbox`, `Panic`, `Invalid`, …) use the runtime fault
slot; the generated cleanup takes and clears the handle, releases the
live values, and raises/propagates it. `TrapKind` discriminants are
pinned in `rut-abi` (OutOfFuel=0, OutOfMemory=1, Interrupted=2,
Overflow=3, DivByZero=4, IndexOutOfBounds=5, Panic=6, BadUnbox=7,
Invalid=8, NilDeref=9, UnwakeablePending=10, Busy=11, Cancelled=12,
InvalidPacket=13, ProviderProtocol=14, ProviderResetRequired=15,
ShadowStackOverflow=16, EmptyRace=17).

## The engine API

Both engines expose the same `HostEngine` trait from `rut-host`:

```rust
let mut engine = rut_wasmtime::Engine::builder(input)
    .provider_policy(policy)
    .limits(limits)
    .build()?;                       // instantiates runtime → guest, binds providers
let answer: i64 = engine.call_offer("main", ())?;
let outcome = engine.drive(rut_host::Wait::Block)?;   // Idle / Blocked / Unwakeable
let lines = engine.take_output_lines();
let fuel = engine.fuel_used();
let heap = engine.heap_used();
```

| method | meaning |
|---|---|
| `call_offer_value(&str, &[HostValue]) -> Result<HostValue, Trap>` | encode args packet into guest temp, call the offer adapter, copy/free the result packet, decode status-dependent packet |
| `call_offer<A: HostArgs, R: HostRet>(..)` | the typed convenience over the same door |
| `drive(Wait) -> Result<DriveOutcome, Trap>` | run poll turns to `Idle`, `Blocked`, or `Unwakeable` (no concurrent Running state) |
| `clock_mode(ClockMode)`, `set_now`, `now_ms` | choose Real (native Block sleeps/waits) or Virtual (host-fed) clock |
| `pending()`, `next_deadline()` | unfinished task/timer/host counts and earliest deadline |
| `set_fuel(u64) -> Result<(), FuelError>` | idle-only renewal of the persisted starting budget |
| `fuel_used()`, `heap_used()` | telemetry |
| `take_output_lines()` | captured provider/browser lines since last take |
| `cancel_all() -> Result<(), Trap>` | graceful cancellation under the `cancel_fuel` allowance |
| `reset() -> Result<(), Trap>` | ordered teardown; failure still drops/recreates and reports |

`call_offer` requires idle (`pending() == 0`, else `Trap { kind: Busy }`)
and drives no future. A runtime budget applies to one top-level
invocation/session; browser `run` is a full fresh session reset using
its `fuel` argument, and `abandon()` gracefully cancels pending work
using a fresh `cancel_fuel` allowance (default `1_000_000` checkpoint
units) saved/restored around the cancel so session `fuelUsed` is not
charged.

## Providers sit outside the guest

Every provider instance runs outside the guest: a `wasi` 0.3 component
has its own wasmtime Store/component instance on the component
adapter's host worker thread (no raw memory exposure), a `web-wasm`
core module has its own wasmi Store/Memory, and an in-process `rust`
provider runs directly in the embedding process with no Store or
artifact. `ProviderDriver` in `rut-host` owns selection/policy,
descriptor-row binding, normalized `ProviderOutcome` handling
(core-ABI adapters decode/free their own result blocks; the component
adapter returns canonical-ABI values), async host-future records (with
`WakeSource::WasiComponent` for component completion), result tokens,
the opaque table, and the ordered reset; engines supply only the
instance adapters. See [providers — manifest, ABI, and build](../reference/providers.md)
and [the browser wasm engine](../reference/browser.md).

The full details live in the reference: [resource limits and
fuel](../reference/resource-limits.md), [the runtime and core
wasm](../reference/engine.md), [embedding and host
modules](../reference/embedding.md), and [async and
await](../reference/async.md).
