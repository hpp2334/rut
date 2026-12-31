# The async model

rut's concurrency is **pull-based**, built on one noun: `Future<T>` —
the engine's own type kind, imported from `builtin`. Calling an `async
function` (or evaluating an `async { }` block) runs nothing — it
produces a cold future. The future runs when something *drives* it: an
`await` inside another async body, or a launch into the engine's task
queue. There are no promises, no microtask queue, and no implicit
scheduling: **the host owns time**, and nothing runs unless the driving
loop runs it.

## Pull, not push

| | push (promises) | pull (rut futures) |
|---|---|---|
| created | starts on the next microtask | cold — nothing runs until awaited or launched |
| idle cost | reactions and queues exist whether or not anyone waits | nobody drives ⇒ nobody pays |
| per-await allocation | promise + callback lists | one state record per async body instance; tasks are handles, not stacks |
| cancellation | abort flags layered on top | flag checked at poll entry / each await / return boundary; dropped state tears down inline |
| host integration | the host must run a job queue | the engine drives: `call_offer` then `drive(wait)`; raw doors stay public for hand-driving |

## The surface

```rut
import { launch_future, sleep } from "builtin";
import { Logger } from "ink";

async function countdown(log: Logger, n: uint32) -> nil {
    for (let i = n; i > 0; i -= 1) {
        log.info(f"{i}");
        await sleep(1000);             // the only suspension spelling
    }
}

offer function main() -> nil {
    let log = Logger::new("countdown");
    launch_future(countdown(log, 3));  // the other consume: launch
}
```

The rules:

- **The state record is the context.** An async body is transformed at
  the typed-IR level into a named heap state record (ordinary record
  layout/RC) plus a generated `release` thunk and a generated **poll
  function**. The state record holds only the values live across an
  `await` — locals, temporaries, and capture cells needed past a
  suspension — behind a state-word header and an `init_bits` header: a
  bitset with one bit per reference field stored in the record, sized
  to those fields with no fixed slot cap. The release thunk uses scratch
  independent of state size, releases only initialized state refs once,
  and clears their init bits; child-future ownership and cancellation
  live in the runtime ownership graph, not in the state record or
  release thunk. Nothing in the body names or probes any of this.
- **Calling does not run.** `async function f(..) -> T` answers a
  `Future<T>`; it runs when awaited or launched. `async function` is sugar —
  `function f(..) -> Future<T> { return async { .. }; }` is the same program,
  because the `async { }` block is the primitive: one expression form
  that mints the future where it stands (legal in sync code — the mint
  is pure), its `return` answering the future, its reads capturing the
  enclosing locals by value.
- **One driver, any waiters.** A future is driven exactly once — started
  by its first awaiter, or by its own task once launched. Anyone else who
  awaits it is a waiter: `await f` on a launched future joins it. A
  second launch is a runtime trap. The launch returns its own receipt
  type, which is not a future and cannot be launched or awaited.
- **Every producer has one type.** An async function call, an async block,
  `sleep`, the race/completer mints — all `Future<..>`, so `await`
  never asks "which kind". `Future<T>` is the engine's own type kind,
  composed structurally like `map<K, V>` and closed to users: no
  source field, no source constructor — the engine mints the cell, so a
  user type cannot BE a future.
- **No silent discard.** A `Future<T>` in a bare expression statement,
  a statement-block tail, or a `when` statement arm is a compile
  diagnostic: ``discarded `{ty}` — a cold future runs nothing until it is awaited or launched; `await` it or `launch_future` it, or bind it with `let _ =` to discard it explicitly``.
  `let _ = f;` is the only silent escape; a Future in a value position
  carries the await/launch advice instead of a generic mismatch.
  `launch_future(receipt)` is an argument mismatch naming the receipt,
  and `await` on a receipt diagnoses the same way.

## What the compiler emits

An async body becomes a state record, a release thunk, and a poll
function selected by a guest `br_table` over the record's state:

```text
future cell (a runtime heap cell):
  state     Cold | Running | Settled(Done | Failed | Cancelled)
  source    Guest { poll_fn_idx, release_fn_idx, state_ptr, state_desc }
            | Host { host_fut_handle, result_desc }
            | Timer { deadline_ms } | Race | Completer
  answer    the settled value (Done)         (held until the cell dies)
  trap      the rejected trap (Failed)
  listeners the waiters registered on this future: (owner_future, task_id, task_generation)

task (a scheduler handle, not a stack):
  future    the future handle this task polls
  owner     Root | Launched | InlineChild
  sched     Ready | Waiting(reason: Timer | HostFuture | ChildFuture)
  generation  (unique per task instance; stale wakeups are ignored)
```

`owner` is the scheduling classification (`OwnerKind`) only. The
runtime ownership graph lives beside task scheduling in runtime state:
a future minted while a task runs (async call/block, `sleep`, race,
completer, host future) is owned by that task until `launch_future`
detaches it or it becomes the task's settled answer, and an externally
minted future awaited as a parameter is a join, not an owned child.
Cancelling an owner recursively cancels its owned children even when
another reference retains them; a child handed to `launch_future` is
detached and survives the parent's cancel. A settled future owns
exactly one reference to its answer; `Completer.resolve` borrows its
argument and acquires its own owned copy of a reference-typed answer on
success (a failed resolve changes nothing), each waiter's take clones
it, and teardown releases it once.

Poll statuses are fixed constants: `PENDING=0`, `DONE=1`, `FAILED=2`,
`CANCELLED=3`. Each poll starts with the state dispatch and a cancel
check (`rut_runtime_future_cancelled(fut)`). On success it moves the
answer into the future cell, calls `release_fn` for the remaining state
fields, and returns `DONE`; the runtime clears the source and frees the
state cell raw with field-drop disabled (no double drop) after the
terminal poll. On a catchable fault it takes the fault handle from the
runtime fault slot, releases the state, checks for a cleanup fault
(escalating to a terminal trap with the full trap handle), and rejects
the future; waiters re-raise the cloned trap. Every async body is
ordinary wasm functions — no wasm stack is ever suspended in place.

When a poll hits an `await` on a pending child, `FutureAwait` registers
the waiter once (keyed by the current polling task), saves the
continuation state, and returns `PENDING`. Starting a cold child
atomically transitions it `Cold→Running` and enqueues one task on the
**priority FIFO** as an inline child (inline cold children and woken
waiters run ahead of unrelated launched/root tasks, which sit on the
ordinary FIFO; `launch_future` enqueues its task on that ordinary FIFO),
preserving depth-first continuation and timer `(deadline, seq)` order;
`sleep(0)` is `sleep(1)`. At most one task per future ever exists.

## Cancellation is a flag plus inline teardown

`abort()` returns `true` only on the call that initiates cancellation
of an unsettled future; every later call and an abort after settle
return `false` immediately. A task is never interrupted mid-expression:
a running task is flagged and checks cancellation at poll entry, each
await, and its return boundary; a waiting task is detached from its
wait list and marked ready so it reaches a cancel check; a cold task
cancelled before its first drive never runs its body, and a cold Guest
child releases its state through `release_fn` once. Cancellation
releases the state record's initialized refs through `release_fn` (the
generated release thunk; cells tear down inline at their last release,
and no user death hook exists), recursively cancels the owner's owned
child futures — flagging, detaching and requeueing a running child task
on the priority FIFO even when another reference retains the child — and
settles the future `Cancelled` — which cancels tasks waiting on it, so a
chain of awaiters cancels too; a retained alias observes `Cancelled` and
a later joiner never receives a `Done` answer. A failed future does the
same walk, and the trap re-raises in each waiter.

A **catchable language fault** (overflow, nil deref, panic, …) is never
a wasm trap: the runtime sets a fault slot, the generated cleanup takes
and clears it, runs the release pass, and rejects the future (or
propagates up the caller). Only **terminal traps** — `OutOfFuel`,
`OutOfMemory`, shadow-stack overflow, host wasm traps — unwind to the
host, which performs the ordered hard reset (guest cells are discarded
with the Store/Memory/Table; no user code runs).

## The driving loop

The engine owns the loop: build with `EngineInput`, call the offer
function, then `drive` to idle or trap — the embedder never writes a
pump ([the embedder's driving
contract](../reference/embedding.md#the-embedders-driving-contract)):

```rust
let outcome = engine.call_offer::<_, ()>("main", ());
engine.drive(rut_host::Wait::Block)?;                   // idle or trap
```

The driver's steps repeat until idle, blocked, or unwakeable:

1. read/advance the clock (`set_now`; `sleep(0)` is `sleep(1)`);
2. pop the next ready task (`rut_runtime_ready`), read its poll function
   / future / state pointer, call guest `rut_poll(poll_fn_idx, fut,
   state)`, then `rut_runtime_complete_poll(task, status)`;
3. poll pending host-future records through `ProviderDriver`; a ready
   result is staged into the runtime temp buffer and delivered with
   `rut_runtime_host_future_settle(handle, ptr, len)` (status lives in
   the packet header);
4. repeat; the host flushes its opaque drop queue (`flush_drops`) at
   each boundary.

A pending host future with no wake source (no component completion, no
browser fetch id, no Rust wake, no timer) is `DriveOutcome::Unwakeable`: the
top-level driver turns it into a terminal `UnwakeablePending` trap and
hard reset instead of blocking or spinning. Native hosts pass
`Wait::Block` with `ClockMode::Real` (or a virtual clock) and sleep/wait
on wake sources; the browser drives `Wait::NonBlock` with
`ClockMode::Virtual`, reports `nextDeadline` for JS timers, and wakes on
a generation-fenced JS callback that schedules a later `resume()`.

## Host futures: `export host async function`

Host code joins the same model through a **provider artifact**. Any
package's source spells the row:

```rut
export host async function http_stream_next(s: opaque) -> ?bytes;
```

and the package manifest declares provider artifacts (`wasi` 0.3
component, `web-wasm` core module) or a `kind: "rust"` declaration that
implement it. The provider SDK declares one async row per spelling
(`async_row!(module = "stream/index.rut", http_stream_next: (opaque) ->
bytes)`) — an `async fn` handler on the `wasm32-wasip3` component lane,
or the `AsyncPoll<T>` state machine on the `web-wasm` core lane. The
host layer (`ProviderDriver`) invokes it via core ABI v1 or the component
WIT `call-async`, performs an **eager first poll at mint** (ready
outcomes/result blocks settle immediately; pending becomes a
host-future record with an explicit wake source — browser fetch wake,
Rust wake, or `WakeSource::WasiComponent` from the component host
worker), and
delivers terminal records into the runtime through the settle call
above. Cancelling the rut future calls the host-future cancel hook,
which reaches the provider's `cancel_async` barrier or component WIT
`cancel(token)`.

The row is **one** ordinary host row answering `Future<T>` (the demand
carries `is_async: true` and the answer-only inner `T` shape) — async
is a type fact, not a row family: no `__start`/`__take` suffix rows, no
async flag on the runtime export, no registration string. See [host
functions](../reference/host-fns.md), [host futures and
providers](../reference/host-futures.md), and [providers — manifest,
ABI, and build](../reference/providers.md).

## Structured concurrency, honestly

The language keeps the engine vocabulary deliberately small: launch,
abort, and await. Racing (`select2` / `select_all`) and the manually
resolvable future (`completer::<T>()`) are ordinary rut over the same
package-private launcher rows; the typed surface is exported from
`builtin` beside `Future<T>` — the losers
of a race are cancelled through the ordinary abort path, and a
cancelled child never wins a race. Joining a launched future (`await f`) is live — the
launch drives, the await joins. Structured scopes (a block that
cancels its children on exit) remain specified, not built. What exists
now is already enough to structure real programs — the runtime
ownership graph cancels a task's own minted children when the task is
cancelled (while `launch_future` detaches a future and an externally
minted future awaited as a parameter is a join), and the launch/abort
receipt gives you explicit control of background work with
flag-based cancellation with inline state teardown as its off switch. See
the reference on [async and await](../reference/async.md), [launched
futures](../reference/launched-futures.md), and the
[host futures bridge](../reference/host-futures.md); the
[GitHub viewer CLI](../examples/06-github-viewer-cli.md) example shows a
full program living inside this loop.
