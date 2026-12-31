# Launched futures

A launched future's receipt —
`LaunchedFutureHandle<T>` — is its own type, and it is the
entire management surface. Everything in this chapter is spelled in that
vocabulary ([async and await](async.md)).

## Surface status

| Feature | Spelling | Status |
|---|---|---|
| launch | `launch_future(f)` | live |
| cancel | `h.abort()` | live |
| join | `await f` on a launched future | live |
| race | `select2(a, b)` (a `builtin` export) | live |
| first-of | `select_all(futs)` (a `builtin` export) | live |
| manual futures | `completer::<T>()` (a `builtin` export) | live |
| structured scopes | `scope { .. }` | specified, not built |

## The receipt — `LaunchedFutureHandle<T>`

```rut
export struct LaunchedFutureHandle<T> {
    public function abort(self) -> bool;
}
```

Laws:

- The receipt is **not a `Future`**: `await h` diagnoses — `` cannot
  `await` a LaunchedFutureHandle — the receipt is not a Future and
  cannot be re-launched `` — the type system rejects it, never a runtime
  check.
- It is **not re-launchable**: `launch_future` takes a `Future<T>`, and
  a receipt is not one — `launch_future::<nil>(h)` on a
  `LaunchedFutureHandle<nil>` is the plain argument
  mismatch `` argument 1 is `LaunchedFutureHandle<nil>`, `Future<nil>`
  expected ``. A future is **driven exactly once** — its driver is the
  launch (or its first awaiter); a second launch traps
  (`the future is already driven or settled`). Any number of waiters
  may `await` it while it runs — that is the join, below.
- One member: `abort()` — `true` only when this call initiates
  cancellation of an unsettled future; every later call returns `false`
  immediately, even before the cancelled task polls, and an abort after
  settle returns `false`.

## Cancellation

`launch_future` starts a cold `Guest` child by atomically marking it
`Running`, creating exactly one task, and pushing that task to the back
of the ordinary ready FIFO — behind the priority FIFO of inline cold
children and woken waiters. The initiating `abort()` marks the future
cancelled:

- a **running task** is flagged; it checks the flag at poll entry, each
  await, and its return boundary — cancellation never interrupts
  mid-expression;
- a **waiting task** is detached from its wait list (timer / host future
  / child) and marked ready so it reaches its cancel check; a cold task
  cancelled before its first drive never runs its body, and its Guest
  state is released through `release_fn` once;
- a cancelled owner recursively cancels its owned child futures even
  when another reference retains them: a running child task is
  flagged, detached and requeued on the priority FIFO, a cold Guest
  child releases its state through its release thunk once and settles
  `Cancelled`, and waiters wake and observe `Cancelled` (a retained
  alias cannot keep the child alive or let it settle `Done`; a later
  joiner observes cancellation);
- a cancelled task's state record releases its initialized refs through
  `release_fn`, `[disposal]` bodies run in the queued drain, and the
  future settles `Cancelled` — which cancels the tasks waiting on it,
  so a chain of awaiters cancels too;
- an engine-sourced future (timer, race, host future) settles
  `Cancelled` directly — a pending `sleep`'s timer entry is dropped, a
  race cancels/detaches its inline children, a host future calls the
  provider cancel barrier.

There is no in-body probe: a body never reads its own cancellation as a
value. Cancellation is not a wasm trap: it is a status the poll function
returns.

```rut
import { DisposalContext } from "builtin";

struct Drops {
    n: u32;


    [disposal] function release(self, cx: DisposalContext) { self.n += 1; }
}


async function job() -> nil {
    let buf = Drops { n: 0 };
    await sleep(5000);
    // if `job` is aborted while suspended here, its state record releases
    // `buf` through the queued drain, and the future settles Cancelled
}
```

A catchable fault (including `panic`) inside a launched future does the
same walk with `Failed`: cleanup releases the state, the future rejects
with the trap, and waiters re-raise a clone. Only a terminal trap
(`OutOfFuel`, `OutOfMemory`, shadow overflow, host wasm trap) unwinds to
the host and triggers the ordered hard reset, which skips guest disposal.

## Join

A future has one driver and any number of waiters. Awaiting an
already-launched future **joins** it: the awaiting task registers as a
waiter, and when the launch's task settles the future, every waiter
wakes with the same answer — on the driving loop, not through a
callback:

```rut
async function echoed<T>(f: Future<T>) -> T {
    let h = launch_future(f);
    let v = await f;            // the launch drives, the await joins it
    return v;
}
```

A `Failed` future re-raises its trap in each waiter; a `Cancelled` one
cancels them — a join never answers a zero value for a future that did
not finish. Dropping/cancelling a waiter does not cancel a launched
future. Ownership is a runtime graph: a future minted while a task runs
is owned by that task until `launch_future` detaches it or it becomes
the task's settled answer; externally minted futures awaited as
parameters are joins, not owned children. Cancelling the parent
recursively cancels its owned children even when another reference
retains them, and a child handed to `launch_future` is detached and
survives. The settled future owns exactly one reference to its answer:
each waiter's take clones it and teardown releases it once. Future-cell
death atomically cancels and detaches all its tasks (removing
ready/timer/waiter entries and generation-fencing stale task handles)
before freeing the future/state cell.

## Racing — `select2` / `select_all`

```rut
import { Logger } from "ink";
import { launch_future, sleep, select2, Either2 } from "builtin";

async function slow_fetch() -> str {            // the stand-in for any slow producer
    await sleep(200);
    return "data";
}

async function fetch_or_timeout() -> str {
    let winner = await select2(slow_fetch(), sleep(50));
    if (winner.is_a()) {
        return winner.a_value();
    }
    return "timeout";
}

async function run_race(log: Logger) -> nil {
    log.info(await fetch_or_timeout());   // "timeout" — sleep(50) wins the race
}

offer function main() {
    let log = Logger::new("race");
    launch_future(run_race(log));
}
```

- `select2(a, b)` races two futures; the call **mints the race** —
  nothing runs until `await` (or `launch_future`) drives it. The
  answer is `Either2<T, U>`: `is_a()`/`a_value()` read the first
  future's side, `is_b()`/`b_value()` the second's. The winner's type
  is the function signature's `Either2<T, U>` — computed at the call site,
  never a cast.
- The **losers are cancelled** the moment a winner settles: their state
  records release through the queued drain, pending sleeps are dropped.
  A cancelled child never wins a race — a loser's cancellation is never
  read as a result; a `Cancelled` child never decides, and a race with
  every child cancelled settles `Cancelled`, while `Done`/`Failed` decide
  if any child reaches them (ties break by lowest index).
- `select_all::<T>(futs)` races a whole `[Future<T>]` cohort and
  resolves with `(i, v)` — the winner's index and value — cancelling
  every other still-live member. Ties break by index order. An empty
  cohort faults (`a race with no member has no winner` — kind
  `EmptyRace`).

`Either2` is an ordinary generic struct (`left: ?A; right: ?B`) —
rut's enums are the C-style member set, so the two-sided answer is
private fields plus accessors, not pattern arms.

## Manual futures — `completer::<T>()`

`completer::<T>()` mints a `Future<T>` **and** the resolution right
beside it — the primitive that turns a plain callback into a future the
whole `await`/`select2` vocabulary drives:

```rut
import { Future, completer, Completer, launch_future, sleep } from "builtin";
import { Logger } from "ink";

// a PLAIN function returning a Future; no async block needed:
function fetch_like(tag: str) -> Future<str> {
    let (f, done) = completer::<str>();
    launch_future(settle_later(done, tag));   // the "callback" side
    return f;
}

async function settle_later(done: Completer<str>, tag: str) -> nil {
    await sleep(10);
    done.resolve(tag);
}

async function consume(log: Logger) -> nil {
    let v = await fetch_like("tag!");         // waits until the resolve
    log.info(v);
}

offer function main() {
    let log = Logger::new("completer");
    launch_future(consume(log));
}
```

- `done.resolve(v)` settles the future and wakes its waiter; it
  answers `false` when the future already settled — resolved,
  cancelled, or abandoned (the same stability `abort()` has), and a
  repeat resolve disturbs nothing. The right consumes itself: one
  resolve. The resolver's argument is **borrowed**: on success the
  settled future acquires its own owned copy of a reference-typed
  answer, so the caller's handle stays valid and may be dropped
  immediately without losing the payload the waiter receives. On
  success the future owns that one answer reference until teardown,
  each waiter's take clones it, and teardown releases it once; a failed
  resolve acquires or releases nothing.
- `Completer<T>` is only the **right**, not the future — a
  `LaunchedFutureHandle` sibling. `await` diagnoses on it; the engine
  minted future it settles is the awaitable.
- A bare statement, block tail, or `when` statement arm that discards a
  `Future<T>` diagnoses with the await/launch advice instead of running
  nothing; `let _ = f;` is the only silent escape. See
  [Discarded futures and value-position hints](async.md#discarded-futures-and-value-position-hints).

## Structure and fairness

- Launched futures are **unstructured**: `launch_future` detaches a
  future from its minter, and aborting a task does not cancel a future
  it merely joins. Ownership is a runtime graph beside task scheduling,
  not a refcount side effect: a future minted while a task runs is owned
  by that task until `launch_future` detaches it or it becomes the
  task's settled answer; an externally minted future awaited as a
  parameter is a join, not an owned child; a parent's `abort()` cancels
  its owned children recursively even if another reference retains
  them. `OwnerKind` is the scheduling classification only — ownership
  lives in the runtime ownership graph. Structured scopes —
  `scope { .. }` cancelling children on exit — are the specified remedy.
- Scheduling is two-level as in [async and await](async.md): the
  priority FIFO holds inline cold children and woken waiters ahead of
  unrelated root/launched ready tasks; `launch_future` pushes its task
  to the back of the ordinary ready FIFO. Timers order by
  `(deadline, sequence)`; `sleep(0)` is `sleep(1)`. One greedy task
  cannot starve unrelated work because each poll turn runs a task to
  its next suspension/return, and fuel bounds it.
- `HostEngine::pending()` counts unfinished tasks, armed timers, and
  watched host futures — the idle test behind `drive`
  ([async and await](async.md), [the embedder's driving
  contract](embedding.md#the-embedders-driving-contract)).
- A catchable fault inside a launched future rejects that future (the
  trap re-raises in its waiters); a terminal trap propagates out of the
  driving loop as `Err(Trap)` and resets the session; pending work with no
  wake source is `DriveOutcome::Unwakeable` → terminal
  `UnwakeablePending` reset.
