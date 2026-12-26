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
| race | `select2(a, b)` (the futures package) | live |
| first-of | `select_all(futs)` (the futures package) | live |
| manual futures | `completer<T>()` (the futures package) | live |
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
  a receipt is not one — `launch_future<nil>(h)` on a
  `LaunchedFutureHandle<nil>` is the plain argument
  mismatch `` argument 1 is `LaunchedFutureHandle<nil>`, `Future<nil>`
  expected ``. A future is **driven exactly once** — its driver is the
  launch (or its first awaiter's stack); a second launch traps
  (`the future is already driven or settled`). Any number of waiters
  may `await` it while it runs — that is the join, below.
- One member: `abort()` — `true` if the future was unsettled (the task
  is cancelled, or an engine-sourced future settles `Cancelled`),
  `false` when it had already settled (a repeat abort is stable and
  harmless).

## Cancellation

`abort()` cancels the future. **A task can only be cancelled while
parked — or it is flagged and dies at its next park** — cancellation
never interrupts mid-expression.

A parked task's cancellation is an **unwind of its parked stack**:

1. the frames release **top-down** — every ref-typed register in each
   frame, innermost first;
2. `[disposal]` bodies run in that drain ([the Rc heap](rc-heap.md));
3. each frame's future settles `Cancelled` — which cancels the tasks
   waiting on it, so a chain of awaiters unwinds too.

A running task is flagged instead and dies at its next park. An
engine-sourced future (a timer, a race, a host future) settles
`Cancelled` directly — a pending `sleep`'s timer entry is dropped, a
race cancels its children. There is no in-body probe: a body never
reads its own cancellation as a value.

```rut
import { DisposalContext } from "builtin";

struct Drops {
    n: u32;


    [disposal] function release(self, cx: DisposalContext) { self.n += 1; }
}


async function job() -> nil {
    let buf = Drops { n: 0 };
    await sleep(5000);
    // if `job` is aborted while parked here, its parked stack unwinds:
    // buf's `[disposal]` member fires in the drain, then the frames
    // release top-down
}
```

## Join

A future has one driver and any number of waiters. Awaiting an
already-launched future **joins** it: the awaiting task parks on the
future's listener list, and when the launch's task settles the future,
every waiter wakes with the same answer — on the driving loop, not
through a callback:

```rut
async function echoed<T>(f: Future<T>) -> T {
    let h = launch_future(f);
    let v = await f;            // the launch drives it, the await joins it
    return v;
}
```

A `Failed` future re-raises its trap in each waiter; a `Cancelled` one
cancels them — a join never answers a zero value for a future that did
not finish.

## Racing — `select2` / `select_all` (the futures package)

```rut
import { Logger } from "ink";
import { launch_future, sleep, select2, Either2 } from "futures";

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
- The **losers are cancelled** the moment a winner settles: their
  parked stacks unwind (`[disposal]` members fire in the drain, pending
  sleeps die with them). A cancelled child never wins a race — a
  loser's cancellation is never read as a result.
- `select_all<T>(futs)` races a whole `[Future<T>]` cohort and
  resolves with `(i, v)` — the winner's index and value — cancelling
  every other still-live member. Ties (two members already settled)
  break by index order. An empty cohort traps
  (`a race with no member has no winner`).

`Either2` is an ordinary generic struct (`left: ?A; right: ?B`) —
rut's enums are the C-style member set, so the two-sided answer is
private fields plus accessors, not pattern arms.

## Manual futures — `completer<T>()`

`completer<T>()` mints a `Future<T>` **and** the resolution right
beside it — the primitive that turns a plain callback into a future the
whole `await`/`select2` vocabulary drives:

```rut
import { Future } from "builtin";
import { Logger } from "ink";
import { completer, Completer, launch_future, sleep } from "futures";

// a PLAIN function returning a Future; no async block needed:
function fetch_like(tag: str) -> Future<str> {
    let (f, done) = completer<str>();
    launch_future(settle_later(done, tag));   // the "callback" side
    return f;
}

async function settle_later(done: Completer<str>, tag: str) -> nil {
    await sleep(10);
    done.resolve(tag);
}

async function consume(log: Logger) -> nil {
    let v = await fetch_like("tag!");         // parks until the resolve
    log.info(v);
}

offer function main() {
    let log = Logger::new("completer");
    launch_future(consume(log));
}
```

- `done.resolve(v)` settles the future and wakes its waiter; it
  answers `false` when the future already settled — resolved,
  cancelled, or abandoned (the same stability `abort()` has). The
  right consumes itself: one resolve.
- `Completer<T>` is only the **right**, not the future — a
  `LaunchedFutureHandle` sibling. `await` diagnoses on it; the engine
  minted future it settles is the awaitable.

## Structure and fairness

- Launched futures are **unstructured**: aborting a future does not
  abort futures it awaits. Structured scopes — `scope { .. }`
  cancelling children on exit — are the specified remedy.
- The task queue is **round-robin**: each step runs a task to its next
  park or completion, so one greedy task cannot starve the queue.
  Priorities are not in the model.
- `vm.pending_tasks()` counts ready tasks, armed timer futures, watched
  host futures, and a fuel park — the idle test behind the engine's
  driving loop, `run_until_idle` ([async and await](async.md),
  [the embedder's driving
  contract](embedding.md#the-embedders-driving-contract)).
- A trap inside a launched future propagates out of the driving loop
  as `Err(Trap)`; the task is torn down either way — its parked stack
  unwinds, its future settles `Failed`, and the trap re-raises in its
  waiters.
