# Async and await

rut's concurrency is **pull-based**. An `async function` compiles to an
ordinary function; `await` is one engine operation that parks the
running task's call stack, and the engine resumes that stack in place.
There are no promises, no microtask queue, and no implicit scheduling:
**the host owns time**. One noun (`Future<T>`, imported from
`"builtin"`), one driver per future, one pender (`sleep`; an embedder
may mount its own).

| | Push (promises) | rut (poll) |
|---|---|---|
| created | starts executing on the next microtask | **cold** — nothing runs until awaited or launched |
| completion | pushes callbacks through a job queue | nobody drives ⇒ nobody pays |
| allocation | promise + reactions per `then` | one task stack per launched future; nested awaits share it |
| cancellation | abort flag / never settles | the parked stack is unwound — frames release top-down |
| host integration | the host must drain a job queue | the engine drives: `run_until_idle(wait)`; raw doors stay public for hand-driving |

## `Future<T>` — the one async type

Every async producer answers the **same** type: an `async function` call, an
`async { }` block, `sleep`, `select2`, `completer` — all `Future<..>`,
so `await`/`select2`/`launch_future` never ask "which kind".
`Future<T>` is the **engine's own type** — a type kind composed
structurally like `map<K, V>`, still **import-gated** (`import { Future
} from "builtin"`). The source declares no field and no constructor; a
user type cannot BE a future. A future is one heap cell in one of three
states:

- **cold** — a body (the function's id) and its captured arguments;
  nothing has run yet;
- **running** — driven by exactly one source: a task (its own, once
  launched — or its first awaiter's stack, inline), or an engine source
  (a timer, a host future, a manual resolver, a race);
- **settled** — `Done` (the answer), `Failed` (a trap), or
  `Cancelled`.

The engine mints the cell (`Op::MakeFuture` in the body that spells the
async block — a spelled `async { }`, or an `async function`'s desugared
body — the launcher natives, and a host async row's thunk whose
signature answers `Future<T>`) and `Op::Await` consumes it.

## `async function`, `async { }`, and `await`

```rut
import { Logger } from "ink";
import { launch_future, sleep } from "builtin";

async function countdown(n: u32) -> u32 {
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
(`let f: Future<str> = async { .. }`). The block's reads capture the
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
  type identity, since every producer mints the same type kind. An
  `await` reached with no task running traps (`await outside an async
  body`) — the op parks the running task's stack, so there must be one.
- `launch_future(launch_future(f))` is a **type error**: the receipt is
  not a `Future` ([launched futures](launched-futures.md)).
- Cancellation is an unwind of a parked stack
  ([launched futures](launched-futures.md)): a task can only be
  cancelled while parked — or it is flagged and dies at its next park.
  Its frames release top-down, `[disposal]` bodies run in the drain,
  and its future settles `Cancelled`; a cancelled future cancels the
  tasks waiting on it. A trap does the same with `Failed`, and the trap
  re-raises in each waiter.

## The standard launcher set

The typed async surface lives in `builtin`, auto-mounted into every
package compile — no package offer and no `deps` row. Its names ride
`builtin`'s root exports beside `Future`:

```rut
export function launch_future<T>(f: Future<T>) -> LaunchedFutureHandle<T>;
export function sleep(ms: u32) -> Future<nil>;
// LaunchedFutureHandle<T>: the receipt — one member, abort() -> bool
// Either2<A, B>, select2, select_all, Completer, completer
```

The seven raw launcher rows — `launch`, `abort`, `sleep`, `race2`,
`race_all`, `completer`, `resolve` — are `builtin`'s package-private
`intrinsic function` declarations, the engine intrinsics the typed
surface lowers to. They are not exported: there is no `futures`
package, no `builtin::launcher` namespace, no `builtin.launcher`
capability, and no mount or offer step. A launch is
`launch_future(f)`, a cancel is `LaunchedFutureHandle::abort()`.
Because `builtin` is auto-mounted, the typed launcher always exists;
the raw driving doors stay embedder API.

Host async functions declared in any package's source —
`export host async function fetch(url: str) -> bytes;` — are one row
whose signature answers `Future<bytes>`; the embedder backs the row
with one `async` Rust handler the engine drives
([the host futures bridge](host-futures.md)).

## What the compiler emits

An async body compiles as an ordinary function: its locals are
registers, its `return` is an ordinary `Ret`. The async surface is two
ops and seven natives:

| Op | Shape | Meaning |
|---|---|---|
| `MakeFuture` | `dst, func, argv_off, argc` | mint a **cold** future over the body `func`, the pooled argument registers its captured values; `dst` holds the future |
| `Await` | `fut, dst` | the await: a settled future writes its answer into `dst`; otherwise the running task parks on the future's listener list |

The seven natives ride `Op::CallNat`, spelled as `intrinsic function`
rows in `builtin`'s package-private `launcher` module: `launch`
(a cold body future gets its own task), `abort` (`true` iff the future
was unsettled), `sleep` (a `Future<nil>` timer armed at
`now + max(ms, 1)`), `race2` / `race_all` (a cold race future — an
empty cohort traps), `completer` (a running manual future), `resolve`
(`true` iff it settled a pending manual future).

The countdown above walks like this:

```text
main          Call countdown(Logger, 3)   — an ordinary call; the body mints the future
countdown     MakeFuture { func: async@.., args: (Logger, 3) }  — a COLD cell; nothing runs
              Ret                              — the call returns the cold future
launch_future CallNat launch                   — the future gets its own task;
                                                 the task's stack enters async@
async@ step   ordinary ops — the loop, the counter,
              CallNat sleep  -> a timer future armed at now + 1000
await         Await { fut, dst }   — the task parks on the timer's
                                     listener list; its call stack is
                                     stowed, and the machine's active
                                     stack returns to the root
clock lane    the deadline expires -> the timer settles Done(nil)
              -> the task wakes Ready, its stack is swapped back in
                 at the saved pc, the answer lands in dst
return        Ret — async@'s frame settles its future Done(i);
              the task is freed
```

A nested `await` — a body awaiting a future another body drives —
parks the same task again: every frame of its call chain is stowed
whole, each at its own saved pc. Nothing copies a frame anywhere to
survive a park: suspension stops a stack and keeps it.

## One driver, any waiters

A future is driven exactly once — inline on its first awaiter's stack,
or by its own task once launched. Everyone else who awaits it is a
**waiter**: the task parks on the future's listener list and wakes with
the same answer when it settles. So awaiting an already-launched future
is a legal **join**:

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

## Generic async functions and async methods

An async function may be generic — its body is typechecked once in its
owner as a template against the type parameters' placeholders, and each
specialization is lowered from that template into the program once per
instantiation where a call site asks for it
([Templates and specialization](compiler.md#templates-and-specialization));
the Linker keeps one body per key program-wide.
An async method is an ordinary method whose body contains `await`: it
can be called directly, dispatched through an interface (an ordinary
`CallI`; the dispatch body mints the future), and imported across
packages (the export row is the body's own):

```rut
// a generic async function
async function pair<T>(a: T) -> (T, T) {
    await sleep(1);
    return (a, a);
}

// an async method, called directly and through an interface
struct Clock { n: u32;
    public async function tick(self) -> u32 { await sleep(10); return self.n; }
}
```

An `async` interface member and a member returning `Future<T>` are the
same signature; an async function has an ordinary function value
(`fn(P) -> Future<T>`). What stays refused: `await` on a receipt (a
`LaunchedFutureHandle` is not a `Future`).

## `sleep(0)` is `sleep(1)`

The `sleep` native arms its deadline at `now + max(ms, 1)`: a zero
sleep stays a **real yield** — the task parks, the clock advances one
tick, and the rest of the queue gets its turn before the sleeper
resumes. A timer future settles only when the clock lane expires it.

## The driving loop

The engine owns the loop. Build, call the offer function, drive to idle, handle
the trap — one door does the whole drive
([the embedder's driving contract](embedding.md#the-embedders-driving-contract)):

```rust
vm.call::<_, ()>("boot", (args,))?;
match vm.run_until_idle(rut_vm::interp::Wait::Block) {
    Ok(rut_vm::interp::Idle::Drained) => {},  // every task retired
    Ok(_) => unreachable!(),                  // Block never answers WouldBlock
    Err(trap) => { /* print and exit; other tasks may stay pending */ }
}
```

Under `Wait::Block` (the native lane) the driving thread parks on the
machine's wake cell whenever nothing but settling host futures remains
— a worker that never completes hangs the run by law; `Wait::NonBlock`
(the wasm lane) never parks and answers `Idle::WouldBlock`, and the
embedder yields and re-enters. The raw doors under the protocol stay
public for the two honest hand-driving uses — an embedder that owns an
event loop (a frame per tick) and tests that want per-step control:

| Engine API | Meaning |
|---|---|
| `vm.run_until_idle(wait)` | the driving protocol — drain tasks, expire due timers, poll host futures, park — to idle or trap |
| `vm.run_ready() -> usize` | drain the ready task queue, then poll watched host futures, until a spin produces no completion |
| `vm.next_deadline() -> Option<u64>` | expire due timer futures (each settles `Done`); answer the earliest remaining deadline |
| `vm.now_ms()` / `vm.set_now(t)` | read / advance the deterministic virtual clock |
| `vm.pending_tasks() -> usize` | ready tasks + armed timers + watched host futures (+ a fuel park) — the idle test |

The hand-drive test shape (deterministic; the engine loop is
deterministic too when no host future is watched — pure timers
fast-forward the virtual clock). One caveat: this is the timer-only
shape — a watched host future spins it forever (`run_ready()` finds
nothing, `next_deadline()` answers `None`); a test with host futures
rides `run_until_idle` instead:

```rust
while vm.pending_tasks() > 0 {
    vm.run_ready()?;
    if let Some(d) = vm.next_deadline() { vm.set_now(d + 1); }
}
```

Fuel rides the existing per-op budget
([resource limits](resource-limits.md)): a task step that runs out
parks the task — its stack stays parked at the pc — and propagates
`OutOfFuel`; `add_fuel(n)` + `resume()` continues that stack in place.
A parked task's stack is heap-charged while it parks and refunded when
the task runs, dies, or is destroyed.

See [launched futures](launched-futures.md) for receipts, cancellation, and the
race/completer tier (`select2` / `select_all` / `completer`);
[the host futures bridge](host-futures.md) for backing a host
async function with Rust.
