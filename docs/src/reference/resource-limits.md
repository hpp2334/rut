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

Browser `run(fuel: bigint, heapBytes: bigint)` maps `0n` to uncapped
(`fuel = 0`, `heap_limit_bytes = None`); positive fuel is checkpoint
units; positive `heapBytes` passes through (values > `i64::MAX` clamp to
`i64::MAX` at the i64 runtime ABI). `cancel_fuel` defaults to `1_000_000`
checkpoint units.

## Fuel

- **What a unit counts.** Fuel is a **coarse host budget** measured in
  checkpoints, not per-operation interpreter ticks. The compiler inserts
  `RuntimeIntrinsic::FuelTick { cost: 1 }` at every typed function entry
  (including async poll functions, release thunks, generated helper
  functions, and offer adapters) and at every loop-body entry (`while`,
  C-style `for`, `for-of`, aggregate repetition/array-repeat). Recursion
  is covered by function entry. The runtime core carries the same
  checkpoint (`fuel_check`) at its own loops and long operations (copies,
  equality/hash, release/init walks, task scans), so runtime work is
  bounded by the same budget. Coarse checkpoint counts are not
  comparable to any older op-count budget.
- **Semantics.** The rendered checkpoint uses the i64 globals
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
  terminal `TrapPacket` from fixed scratch before teardown, then runs the
  ordered hard reset: quiesce/cancel provider futures/wakes → atomically
  bump the `OpaqueTable` generation + flush queued release queue + drop
  remaining live handles/provider resources once → provider
  `rut_host_reset_v1` → drop/recreate providers, Store, Memory, Table.
  No frame remains suspended; `resume()` never continues a fuel trap; a
  fresh `call`/`run` retries with a new budget. Guest `[disposal]` does
  not run on a terminal reset.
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
  set `__fuel` to the cancel allowance (`-1` if 0), drive cancel to idle
  (so queued disposal runs even after session fuel reached 0), restore
  the saved session counters discarding cancel increments, and discard
  the cancelled session. Cancel-allowance exhaustion or a terminal fault
  during cancel escalates to a hard reset preserving the full trap
  handle.

## The heap budget

| | |
|---|---|
| **What counts** | everything the runtime heap tracks: cell headers + payloads, buffer blocks, string blocks, future/state records |
| **What does not** | guest static data (immutable `str` literals + metadata), host-side Rust state, provider memory |
| **Check points** | every heap allocation route: cell mint, array growth (`push` reallocation), string concat, state allocation, decode/copy cells |
| **On failure** | terminal `OutOfMemory` (`TrapKind::OutOfMemory`); the check runs **before any write** where possible, and a partial allocation cleanup returns an error |
| **Pages** | initial pages = `ceil((heap_start + 256 KiB)/64 KiB)`; max = `max(initial, ceil((heap_start + heap_limit)/64 KiB))` saturating, capped at 2 GiB/32768 pages (`0` uncapped ⇒ 2 GiB); `heap_start = align_up(static_end, 16)` |
| **Observability** | `HostEngine::heap_used()` — current live bytes (`rut_runtime_heap_used`); runtime `heap_peak` for high-water |

`Limits.heap_limit_bytes: Some(0)` is refused loud by policy (`Err`),
not treated as a sentinel. The heap limit is recorded by
`rut_runtime_init`; there is no live setter — a larger budget means a
fresh engine/session.

## The trap contract

| Trap | Raised by | Frame state | Recovery |
|---|---|---|---|
| `OutOfMemory` | heap limit at an allocation check, or the runtime stack guard | terminal; bytes stay consistent | ordered hard reset + fresh session |
| `OutOfFuel` | checkpoint saw remaining `__fuel < cost` | terminal | ordered hard reset; next run has a fresh budget |
| `ShadowStackOverflow` | trace shadow stack full | terminal | ordered hard reset |
| catchable faults (`Overflow`, `DivByZero`, `IndexOutOfBounds`, `NilDeref`, `BadUnbox`, `Panic`, `Invalid`, …) | explicit compiler-emitted checks / runtime intrinsics | runtime fault slot take/clear + cleanup | propagated as values/faults; a future rejects with the trap |

Terminal trap readback runs from fixed `TRAP_SCRATCH`/`TRAP_SLOT`
regions with no checkpoints and no heap allocation (the engine may set
`__fuel = -1`), so `OutOfFuel`/`OutOfMemory` cannot re-trap during
readback.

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
with no wake source is `DriveOutcome::Unwakeable`, which the top-level
driver converts to a terminal `UnwakeablePending` trap + ordered reset.
`PendingUnwakeable` provider rows are refused at boot. WASI 0.3 component
async rows are wakeable (`WakeSource::WasiComponent` from the component
adapter's host worker).

Anything blocking that cannot be bounded by fuel (IO, locks) belongs on a
native provider worker thread that signals the host wake hook and
delivers through a host future — the guest thread never blocks on it
([the host futures bridge](host-futures.md)).

## Fairness

Within one session, the ready queue is **two-level**: a priority FIFO
deque holds inline cold children and woken waiters, and unrelated
root/launched ready tasks sit FIFO behind it. A cold child completes
before unrelated ready tasks (depth-first continuation), while timer
order by `(deadline, sequence)` is preserved. A poll turn runs one task
to its next suspension/return; fuel bounds each of those runs.
