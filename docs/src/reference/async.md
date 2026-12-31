# Async and await

rut's concurrency is **pull-based**. Each async body is transformed at
the typed-IR level into a **named heap state record**, a generated
release thunk, and a generated **poll function** — tasks are future
handles, never suspended stacks. `await` saves the live state into the
record and returns `PENDING`; the engine later calls the poll function
again. There are no promises, no microtask queue, and no implicit
scheduling: **the host owns time**. One noun (`Future<T>`, imported from
`"builtin"`), one driver per future, one pender (`sleep`; providers may
back host async rows).

| | Push (promises) | rut (poll) |
|---|---|---|
| created | starts executing on the next microtask | **cold** — nothing runs until awaited or launched |
| completion | pushes callbacks through a job queue | nobody drives ⇒ nobody pays |
| storage | promise + reaction lists | one heap state record per async body instance; tasks are handles |
| cancellation | abort flag / never settles | flag checked at poll entry / awaits; state released through the release thunk once |
| host integration | the host must drain a job queue | the engine drives: `call_offer`, then `drive(wait)`; raw doors stay public for hand-driving |

## `Future<T>` — the one async type

Every async producer answers the **same** type: an `async function` call, an
`async { }` block, `sleep`, `select2`, `completer` — all `Future<..>`,
so `await`/`select2`/`launch_future` never ask "which kind".
`Future<T>` is the **engine's own type** — a type kind composed
structurally like `map<K, V>`, still **import-gated** (`import { Future
} from "builtin"`). The source declares no field and no constructor; a
user type cannot BE a future. A future is one runtime heap cell in one of
three states:

- **cold** — a `Guest` source (poll function index, release thunk index,
  state pointer, state descriptor) or a `Race`/`Completer`; nothing has
  run yet;
- **running** — driven by exactly one source: a task (its own, once
  launched — or started by its first awaiter), or an engine source (a
  timer, a host future, a manual resolver, a race);
- **settled** — `Done` (the answer), `Failed` (a trap), or `Cancelled`.

The compiler emits the state allocation and future mint
(`StateAlloc`/`FutureMint` intrinsics) in the async block's body and the
launcher/await intrinsics; the runtime mints and owns the cells.

## `async function`, `async { }`, and `await`

```rut
import { Logger } from "ink";
import { launch_future, sleep } from "builtin";

async function countdown(n: uint32) -> uint32 {
    let log = Logger::new("count");
    let i = n;
    while (i > 0) {
        await sleep(1000);            // the ONLY suspension point
        i -= 1;
        log.info(f"tick {i}");
    }
    return i;
}

offer function main() {
    launch_future(countdown(3));      // trigger; receipt ignored
}
```

```text
tick 2
tick 1
tick 0
```

`async function` is genuine **sugar** — the compiler compiles the left
side AS the right side, and both sides of the law are writable programs:

```rut
async function work() -> nil { BODY }
// ≡
function work() -> Future<nil> {
    return async { BODY };
}
```

The `async { }` **block** is the primitive: one expression form
(keyword before a block). Evaluating it **mints the future** — the mint
is pure, so an async block is legal in sync code (`launch_future(async
{ .. })`, a `select2` arm); the body runs when driven. Its type is
`Future<T>` with `T` inferred from the block's `return` statements
(function-body rules); an annotated position pins it
(`let f: Future<string> = async { .. }`). The block's reads capture the
enclosing locals **by value** at the mint (the capture law: scalars
copy, ref-headed handles share their cell), and a `return` inside the
block answers **the future** — not any enclosing function.

Rules:

- `async function f(..) -> T` describes a value of type `Future<T>`.
  Its body is the desugared `return async { .. }`: a call mints the cold
  cell and returns it — **calling it runs nothing**. It runs when the
  future is `await`ed or launched.
- `await` is legal only inside an async body (an `async function` or an
  `async { }` block), and its operand must be a `Future<..>` — plain
  type identity, since every producer mints the same type kind.
- `launch_future(launch_future(f))` is a **type error**: the receipt is
  not a `Future` ([launched futures](launched-futures.md)).
- Cancellation is a flag plus release cleanup ([launched futures](launched-futures.md)): a running task is flagged and checks
  cancellation at poll entry, each await, and its return boundary; a
  waiting task is detached from its wait list and marked ready to reach
  a cancel check; a cold task cancelled before first drive never runs
  its body, and its Guest state is released through the release thunk
  once. Its state record releases initialized refs through the release
  thunk, and its future settles `Cancelled`; a cancelled owner
  recursively cancels its owned
  child futures — even when another reference retains the child —
  flagging, detaching and requeueing a running child task on the
  priority FIFO and releasing a cold child's state through its release
  thunk once; waiters wake and observe `Cancelled`. A failed future
  does the same with `Failed`, and the trap re-raises in each waiter.

## What the compiler emits

An async body is transformed into:

1. **A named state record type** (ordinary record layout/RC) allocated
   in the runtime heap by `StateAlloc { desc }`: a state-word header, an
   `init_bits` header — a bitset with one bit per reference field stored
   in the record, with no fixed slot cap — and only the values live
   across an `await` — scalars, refs, and capture cells needed past a
   suspension. The synthetic state descriptor sets manual field drop.
   `FutureMint { poll_fn_idx, release_fn_idx, state_ptr }` moves the
   state cell into the future.
2. **A generated `release_fn(state_ptr)`** (funcref-table thunk) that
   walks its typed `(offset, bit)` release entries using one shared
   scratch local — scratch use is independent of state size — releases
   each initialized state ref once through `rut_runtime_value_release`,
   and clears its init bit. It never releases uninitialized or
   moved-out slots, and it does not own child futures — ownership and
   cancellation of child futures live in the runtime ownership graph,
   not in compiler state.
3. **A generated poll function** `poll_fn(fut, state_ptr) -> i32`,
   selected by a `br_table` through guest `rut_poll(poll_fn_idx, fut,
   state)` (the selector is not a table index).

Poll statuses (`rut-abi`): `PENDING=0, DONE=1, FAILED=2, CANCELLED=3`.
Each poll begins with the state dispatch and a cancel check
(`rut_runtime_future_cancelled(fut)`):

- cancelled → release state via `release_fn`, cancel the future, return
  `CANCELLED`;
- success → move the answer into the future cell (`FutureResolve`),
  release remaining state, return `DONE`; the runtime clears
  `state_ptr`/`release_fn_idx` and frees the state cell raw with
  field-drop disabled (no double drop);
- catchable fault → `fault_take()` into a local (slot now clear),
  `release_fn`, check `fault_pending()` again; if cleanup raised a new
  fault, take it and call `terminal_trap(new_handle)` (preserving the
  full trap); otherwise `FutureReject(fut, trap)` and return `FAILED`
  (waiters re-raise a clone via `FutureRaise`);
- await blocked → `FutureAwait(child)` returns `READY=0`, `PENDING=1`,
  `FAILED=2`, `CANCELLED=3`, or `COLD_STARTED=4`. The runtime knows the
  current polling task from its scheduling context, so waiters are keyed
  by `(owner_future, task_id, task_generation)` with no owner args in
  the call. `READY` takes an owned clone (`FutureTake`); `PENDING`
  registered the waiter and the parent returns `PENDING`;
  `COLD_STARTED` atomically starts a cold `Guest` or `Race` child as an
  **inline child** — its one Guest task enters the back of the
  **priority FIFO** (the inline-child and woken-waiter lane ahead of
  unrelated root/launched tasks) — and then registers the waiter unless
  the race already settled; `FAILED` propagates a cloned trap;
  `CANCELLED` cancels the parent. No nested wasm poll recursion ever
  happens.

The future cell's source is `Guest { poll_fn_idx, release_fn_idx,
state_ptr, state_desc } | Host { host_fut_handle, result_desc } |
Timer { deadline_ms } | Race | Completer`; answers/trap values are owned
by the cell until its last reference drops. Every waiter gets its own
owned clone/retain on `FutureTake`/`FutureRaise`.

## One driver, any waiters

A future is driven exactly once — started by its first awaiter, or by
its own task once launched. Everyone else who awaits it is a **waiter**:
the task registers and wakes with the same answer when it settles. So
awaiting an already-launched future is a legal **join**:

```rut
async function echoed<T>(f: Future<T>, log: Logger) -> T {
    let h = launch_future(f);
    let v = await f;            // the launch drives it, the await joins it
    return v;
}
```

A second `launch` on a driven or settled future is a runtime trap
(`the future is already driven or settled`); a launch of an
engine-sourced future that already runs is a no-op. A `Failed` future
re-raises its trap in every waiter; a `Cancelled` one cancels them.
Dropping a waiter does not cancel a launched future. Ownership is a
runtime graph: a future minted while a task runs (async call/block,
`sleep`, race, completer, host future) is owned by that task until
`launch_future` detaches it or it becomes the task's settled answer; an
externally minted future awaited as a parameter is a join and is not
owned. Cancelling a parent recursively cancels its owned children even
when another reference retains them: a retained alias observes
`Cancelled`, a later joiner never receives a `Done` answer, and a
future handed to `launch_future` is detached and survives the parent's
cancel. The future cell owns exactly one reference to its settled
answer: `FutureResolve` transfers ownership, `Completer.resolve` borrows
and acquires its own owned copy of a reference-typed answer on success
(acquiring or releasing nothing on failure), `FutureTake` clones per
waiter, and teardown releases the answer once.

## Discarded futures and value-position hints

A `Future<T>` value is never silently discarded. In a bare expression
statement, a statement-block tail (such as `if (true) { work() }`), or
a `when` statement arm, it is a compile diagnostic:

```text
discarded `Future<nil>` — a cold future runs nothing until it is awaited or launched; `await` it or `launch_future` it, or bind it with `let _ =` to discard it explicitly
```

`let _ = f;` is the only silent escape; discarding any non-Future
statement value stays quiet, and `let _ = work();` / `let f = work();` /
`await work();` / `launch_future(work());` are legal silent controls.

Where a `Future<T>` lands in a value position that expects a non-Future
value, the mismatch carries the same await/launch advice instead of a
bare mismatch: the shared hint is
`` `Future<T>` is a cold future; `await` it to get `T`, or `launch_future` it ``.
For example:

- `return work()` (returning `nil`):
  ``return type mismatch: `nil` expected, `Future<nil>` returned — `Future<nil>` is a cold future; `await` it to get `nil`, or `launch_future` it``
- `let x: nil = work();`:
  ``let `x` is `nil` but the initializer is `Future<nil>` — `Future<nil>` is a cold future; `await` it to get `nil`, or `launch_future` it``
- `1 + work()` (a `Future<int32>` operand):
  ``operands cannot mix `int32` and `Future<int32>` — `Future<int32>` is a cold future; `await` it to get `int32`, or `launch_future` it``
- a format-string interpolation reference holding a `Future<T>` or a call
  argument with a future appends/emits the same await/launch hint.

A `LaunchedFutureHandle<T>` receipt is not a `Future`: `launch_future` on
a receipt reports
``argument 1 is `LaunchedFutureHandle<nil>`, `Future<nil>` expected — a receipt is not a Future and cannot be re-launched``,
and `await h` reports
``cannot `await` a LaunchedFutureHandle — the receipt is not a Future and cannot be re-launched``.

## Task scheduling

```text
task: { future_handle, owner: Root | Launched | InlineChild,
        sched: Ready | Waiting(Timer | HostFuture | ChildFuture),
        generation }
```

`owner` is the scheduling classification (`OwnerKind`) only. The
runtime ownership graph lives in runtime state beside task scheduling:
a future minted while a task runs records that task as its owner, the
task tracks its owned children, and cancelling the owner recursively
cancels them even if another reference retains them.

The ready queue is two-level: the priority FIFO — inline cold children
and woken waiters — is drained ahead of the ordinary FIFO of unrelated
root/launched ready tasks; `launch_future` enqueues its task on the
ordinary FIFO. Waking the currently polling task sets a pending-ready
generation bit so `complete_poll(task, PENDING)` preserves `Ready`
without duplicate enqueue. Timers order by `(deadline_ms, seq)`;
`sleep(0)` is `sleep(1)`.
`rut_runtime_ready()` pops the next ready task, sets the current task
context, and returns its id (>0, or 0 when none);
`rut_runtime_complete_poll(task, status)` clears it. Task accessors:
`rut_runtime_task_poll_fn`, `task_fut`, `task_state_ptr`.

## The standard launcher set

The typed async surface lives in `builtin`, auto-mounted into every
package compile — no package offer and no `deps` row. Its names ride
`builtin`'s root exports beside `Future`:

```rut
export function launch_future<T>(f: Future<T>) -> LaunchedFutureHandle<T>;
export function sleep(ms: uint32) -> Future<nil>;
// LaunchedFutureHandle<T>: the receipt — one member, abort() -> boolean
// Either2<A, B>, select2, select_all, Completer, completer
```

The seven raw launcher rows — `launch`, `abort`, `sleep`, `race2`,
`race_all`, `completer`, `resolve` — are `builtin`'s package-private
`intrinsic function` declarations, lowered to runtime exports
(`rut_abi::runtime::launchers`). They are not exported: there is no
`futures` package, no `builtin::launcher` namespace, and no mount or
offer step. Because `builtin` is auto-mounted, the typed launcher always
exists; the raw driving doors stay embedder API.

Host async functions declared in any package's source —
`export host async function fetch(url: string) -> bytes;` — are one demand
row with `is_async: true` whose guest value is `Future<bytes>`; the
package's provider (a `wasi`/`web-wasm` artifact or `kind: "rust"` declaration)
backs it with one async row the host layer drives
([the host futures bridge](host-futures.md)).

## Generic async functions and async methods

An async function may be generic — its body is typechecked once in its
owner as a template against the type parameters' placeholders, and each
specialization is lowered from that template into the program once per
instantiation where a call site asks for it ([Templates and
specialization](compiler.md#templates-and-specialization)); the Linker
keeps one body per key program-wide.
An async method is an ordinary method whose body contains `await`: it
can be called directly, dispatched through an interface (an ordinary
interface call; the dispatch body mints the future), and imported across
packages (the export row is the body's own).

## `sleep(0)` is `sleep(1)`

The sleep launcher arms its deadline at `now + max(ms, 1)`: a zero sleep
stays a **real yield** — the task waits, the clock advances one tick,
and the rest of the queue gets its turn before the sleeper resumes.
`sleep` accepts the full `uint32` range; deadlines cap at `i64::MAX`; a
timer settles only when the clock lane expires it via
`rut_runtime_advance(now_ms)`.

## The driving loop

The engine owns the loop. Build, call the offer function, then `drive`
to idle or trap — one door does the whole drive ([the embedder's driving
contract](embedding.md#the-embedders-driving-contract)):

```rust
let res = engine.call_offer::<_, ()>("boot", (args,));
let outcome = engine.drive(rut_host::Wait::Block)?;
// DriveOutcome::Idle — every task retired
// DriveOutcome::Blocked { next_deadline } — virtual clock host advances time
// DriveOutcome::Unwakeable — terminal UnwakeablePending reset
res?;
```

`drive` repeats until idle/blocked/unwakeable:

1. `set_now`/advance the clock (`advance(now_ms)` wakes expired timers);
2. pop a ready task, read its poll function/future/state, call guest
   `rut_poll`, then `rut_runtime_complete_poll(task, status)`;
3. poll pending host-future records via `ProviderDriver`; stage ready
   results into the runtime temp buffer and deliver with
   `rut_runtime_host_future_settle`;
4. repeat from step 2.

`Wait::Block` (the native engine's blocking lane) parks on real wake sources when nothing
else is ready — a host wake registration, a signal from a provider
worker, or a timer. `Wait::NonBlock` never blocks: a virtual-clock host
gets `Blocked { next_deadline }` and calls `set_now`/`drive` again (the
browser drives this way with `Date.now` + `nextDeadline` + `resume()`).
The raw doors under the protocol stay public for tooling and tests that
want per-step control: raw turn helpers live in `rut-host`'s
`HostCore`; `pending()` is the idle test; `set_now` feeds the virtual
clock.

Fuel is a coarse checkpoint budget ([resource limits](resource-limits.md)):
an exhausted checkpoint traps `OutOfFuel` terminally and the engine hard
resets — no task step is suspended at a pc; there is no fuel resume.

See [launched futures](launched-futures.md) for receipts, cancellation,
and the race/completer tier (`select2` / `select_all` / `completer`);
[the host futures bridge](host-futures.md) for backing a host async
function with a provider artifact or `kind: "rust"` declaration.
