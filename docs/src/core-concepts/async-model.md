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
| per-await allocation | promise + callback lists | one task stack per launched future; nested awaits share it |
| cancellation | abort flags layered on top | native: the parked stack is unwound |
| host integration | the host must drain a job queue | the engine drives: `run_until_idle(wait)`; raw doors stay public for hand-driving |

## The surface

```rut
import { launch_future, sleep } from "builtin";
import { Logger } from "ink";

async function countdown(log: Logger, n: u32) -> nil {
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

```text
3
2
1
```

The rules:

- **The stack is the context.** An async body is an ordinary function
  body: its parameters and locals are registers, its `return` is an
  ordinary `Ret`. Nothing is rewritten into a state machine — at an
  `await` the whole running task's call stack simply stops and is kept,
  and the resume point is the saved pc. Nothing in the body names or
  probes any of this.
- **Calling does not run.** `async function f(..) -> T` answers a
  `Future<T>`; it runs when awaited or launched. `async function` is sugar —
  `function f(..) -> Future<T> { return async { .. }; }` is the same program,
  because the `async { }` block is the primitive: one expression form
  that mints the future where it stands (legal in sync code — the mint
  is pure), its `return` answering the future, its reads capturing the
  enclosing locals by value.
- **One driver, any waiters.** A future is driven exactly once — inline
  on its first awaiter's stack, or by its own task once launched.
  Anyone else who awaits it is a waiter: `await f` on a launched future
  joins it. A second launch is a runtime trap. The launch returns its
  own receipt type, which is not a future and cannot be launched or
  awaited.
- **Every producer has one type.** An async function call, an async block,
  `sleep`, the race/completer mints — all `Future<..>`, so `await`
  never asks "which kind". `Future<T>` is the engine's own type kind,
  composed structurally like `map<K, V>` and closed to users: no
  source field, no source constructor — the engine mints the cell, so a
  user type cannot BE a future.

## What the engine runs

An async body compiles as an ordinary function. What makes it async is
one op and one data structure:

```text
future cell (a heap cell, like any other):
  state     Cold | Running(driver) | Settled(Done | Failed | Cancelled)
  body      the function id + captured arguments   (while Cold)
  answer    the settled value                      (while Settled(Done))
  listeners the tasks parked on this future, and the races it settles

task (the scheduler's unit):
  stack     the task's OWN call stack — parked whole at a suspension
  park      Ready | Fuel | Waiting — why it is not running
  answer    the wake: the settled future + the await's destination

await  (one op):  settled -> the answer into dst, the task keeps running
                  running -> park: the task joins the future's listeners,
                             its stack is stowed, the machine's active
                             stack returns to the root
                  cold body -> the task runs it INLINE on its own stack
```

A task is a call stack plus its park reason. Suspending stops the stack
and keeps it; resuming swaps it back in as the machine's active stack
at the saved pc. No frame ever copies its state anywhere to survive a
park — the machine has one active stack, and a drive step swaps a
task's stack in and the previous one out; synchronous calls are
unchanged. A parked task's stack is heap-charged while it parks and
refunded when the task runs, dies, or is destroyed.

## Cancellation is an unwind

`handle.abort()` cancels the future. A task can only be cancelled
while parked — or it is flagged and dies at its next park. Cancelling a
parked task unwinds its stowed stack: frames release top-down,
`[disposal]` bodies run in the drain, and each frame's future settles
`Cancelled` — which cancels the tasks waiting on it, so a whole chain
of awaiters unwinds. Cancellation **never interrupts
mid-expression** — a running task dies at its next park, at a
known-clean boundary. This is the same machinery that frees any heap
object (see [memory](memory.md)); unwound frames get no special case.
A trap does the same walk with `Failed`, and the trap re-raises in each
waiter.

## The driving loop

The engine owns the loop: build, call the offer function, ride
`vm.run_until_idle(wait)` to idle or trap — the embedder never writes
a pump ([the embedder's driving
contract](../reference/embedding.md#the-embedders-driving-contract)):

```rust
vm.call::<_, ()>("main", ())?;                   // script boots, launches futures
vm.run_until_idle(rut_vm::interp::Wait::Block)?; // idle or trap — the only exits
```

- `sleep(ms)` arms a deadline on the VM's **virtual clock**
  (`vm.now_ms()` / `vm.set_now()`). A test host advances the clock by
  hand and gets fully deterministic schedules — a UI host just maps it
  to wall time. The engine loop is deterministic too when no host
  future is watched: pure timers fast-forward the virtual clock.
- The scheduler's queues are three: `task_ready` (tasks whose next step
  is due), `future_timers` (timer futures by deadline — the clock lane
  expires them), and `future_host_pending` (the watched host futures
  the loop polls). Each queue entry owns one reference, released when
  the entry leaves.
- Fuel accounting rides the ordinary per-op budget: a task step that
  runs out parks the task mid-step — its stack stays parked at the pc —
  and `add_fuel(n)` + `resume()` continues it; an abandoned fuel park
  (anything else driving the machine first) is a cancellation.

## Host futures: `export host async function`

Native code joins the same model. Any package's source spells the row:

```rut
export host async function http_send(c: opaque, method: str, url: str,
                            headers: str, body: bytes) -> opaque;
export host async function http_stream_next(s: opaque) -> ?bytes;
```

and the embedder binds it with **one `async` handler**: the handler
takes the row's owned crossing parameters (no `&mut Vm`) and answers a
Rust future; the engine polls it and settles the rut `Future<T>`:

```rust
let mut http = rut_vm::HostPkg::new("http");
rut_vm::pkg_async_fn!(http, ("stream/index.rut", "http_stream_next"),
    (Opaque<HttpStream>,) -> Option<Vec<u8>>,
    move |s: Opaque<HttpStream>| async move {
        let (tx, rx) = rut_vm::oneshot::<Option<Vec<u8>>>();
        std::thread::spawn(move || {
            let _ = tx.send(read_chunk(s));    // deliver from any thread
        });
        rx.await.map_err(|_| {
            rut_vm::Trap::new(rut_vm::TrapKind::Invalid, "reader dropped")
        })
    });
// Session::builder()...host(http.build()) resolves ("stream/index.rut",
// "http_stream_next") against the mounted http package's Spec/ModuleTree.
```

`oneshot::<T>()` is a single-value channel whose receiver is a Rust
future; `Sender::send` is callable from any thread and wakes through the
receiver's registered waker — the engine's wake cell — so a parked
driving loop wakes to it. An `Err(Trap)` from the handler future becomes
the trap **at the await**. Cancelling the rut future drops the handler
future and runs its `Drop`s; a worker learns of the drop because
`Sender::send` answers `Err` with the value back. `Hosted<T>` carries a
payload born off the VM thread and boxes it there, at the ready poll.
The row is **one** ordinary host row answering `Future<T>` — async is a
type fact, not a family: no async flag, no suffix rows — with the same
`HostKey`, `HostBindingId` and `HostFuncCode` shape as a sync host row.
The load-time check compares its `Future<T>` shape against the
declaration, so a decl and its body cannot drift apart. IO written with
plain `async`/`await` Rust maps onto this naturally: the work leaves the
VM, and completion is one wake back into the loop.

## Structured concurrency, honestly

The language keeps the engine vocabulary deliberately small: launch,
abort, and await. Racing (`select2` / `select_all`) and the manually
resolvable future (`completer<T>()`) are ordinary rut over the same
package-private launcher rows; the typed surface is exported from
`builtin` beside `Future<T>` — the losers
of a race are cancelled through the ordinary abort path, and a
cancelled child never wins a race. Joining a launched future (`await f`) is live — the
launch drives, the await joins. Structured scopes (a block that
cancels its children on exit) remain specified, not built. What exists
now is already enough to structure real programs — the launch/abort
receipt gives you explicit ownership of background work, and
unwind-based cancellation gives it a clean off switch — but nothing in
the model silently cancels siblings on your behalf. See the reference
on [async and await](../reference/async.md), [launched
futures](../reference/launched-futures.md), and the
[host futures bridge](../reference/host-futures.md); the
[GitHub viewer CLI](../examples/06-github-viewer-cli.md) example shows a
full program living inside this loop.
