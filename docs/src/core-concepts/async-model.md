# The async model

rut's concurrency is **pull-based**, built on one noun: `Future<T>` —
a closed `intrinsic struct` in `builtin`, engine-minted only. Calling an `async function` (or
evaluating an `async { }` block) runs nothing — it produces a cold
future. The future runs when something *drives* it: an `await` inside
another async body, or a launch into the VM's queue. There are no promises, no
microtask queue, and no implicit scheduling: **the host owns time**, and
nothing runs unless the driving loop runs it.

## Pull, not push

| | push (promises) | pull (rut futures) |
|---|---|---|
| created | starts on the next microtask | cold — nothing runs until awaited or launched |
| idle cost | reactions and queues exist whether or not anyone waits | nobody drives ⇒ nobody pays |
| per-await allocation | promise + callback lists | one hidden frame record per call |
| cancellation | abort flags layered on top | native: the frame is dropped at a checkpoint |
| host integration | the host must drain a job queue | the engine drives: `run_until_idle(wait)`; raw doors stay public for hand-driving |

## The surface

```rut
import { launch_future, sleep } from "futures";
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

- **No context is injected.** An async function's parameters are ordinary
  values; the frame record is the context — the resume state and the
  cancel flag are fields the weave reads directly, and nothing in the
  body names or probes them.
- **Calling does not run.** `async function f(..) -> T` answers a
  `Future<T>`; it runs when awaited or launched. `async function` is sugar —
  `function f(..) -> Future<T> { return async { .. }; }` is the same program,
  because the `async { }` block is the primitive: one expression form
  that mints the frame where it stands (legal in sync code — the mint
  is pure), its `return` answering the future, its reads capturing the
  enclosing locals by value.
- **One consume law.** A future is consumed by `await` *or* by
  `launch_future` — exactly one. The launch returns its own receipt
  type, which is not a future and cannot be launched or awaited again.
- **Every producer has one type.** An async function call, an async block,
  `sleep`, the race/completer mints — all `Future<..>`, so `await`
  never asks "which kind". The walls hold by nominal closure: no
  constructor, no user-writable members — a user type cannot BE a future (which is
  how the standard `sleep` itself is minted: engine-side, sealed under
  the struct spelling).

## What the compiler emits

An async producer compiles to one hidden frame — an ordinary heap
cell — with a woven yield that the driving loop calls once per
resumption (the `Future<T>` struct's designated slot — the engine ABI,
unspelled):

```text
frame:  [0]=state      the checkpoint enum's member — the pc
        [1]=cancelled  the frame's abort flag
        [2]=awaiter    the frame awaiting THIS one
        [3]=pending    the future THIS one parks on
        [4]=answer     the completion's value lane
        [5..]=locals   every binding, mirrored into the frame
        [..]=park run  one slot per register in use at a park

entry:      dispatch on state
per await:  probe the parked future's state
              done    -> resume with its value
              pending -> link awaiter/pending edges, park, return
resume arm: cancelled-probe -> drop path | restore locals -> continue
```

The state field *is* the program counter: resume dispatch is a jump
table over the checkpoint enum. Because locals are mirrored into the
frame cell and every other register in use is spilled by the park into
the frame's park-spill run, parking releases nothing the body still
needs, and no liveness analysis decides what survives a suspension. The
whole weave rides existing bytecode — no new opcodes, no new runtime
machinery.

## Cancellation is drop

`handle.abort()` flags the frame's cancellation and re-enqueues it. The
probe at its next checkpoint branches to the drop path: locals release
in reverse binding order, `[disposal]` members run at refcount zero,
and any pending `sleep` dies with the frame. Cancellation **never interrupts
mid-expression** — the checkpoint probe is the only place a
cancellation becomes observable, so a cancelled function dies at a
known-clean boundary. This is the same machinery that frees any heap
object (see [memory](memory.md)); coroutine frames get no special case.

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
  future is parked: pure timers fast-forward the virtual clock.
- Each queue entry owns one reference; a completed drive re-enqueues
  the awaiting frame through a one-directional edge pair, so wake
  wiring never forms a cycle.
- Fuel accounting rides the ordinary per-op budget: a drive that runs
  out parks the frame at its checkpoint and resumes there later.

## Host futures: `export host async function`

Native code joins the same model. Any package's source spells the row:

```rut
export host async function http_send(c: opaque, method: str, url: str,
                            headers: str, body: bytes) -> opaque;
export host async function http_stream_next(s: opaque) -> ?bytes;
```

and the embedder binds it with **one closure** that starts the work —
the sugar mints the future's state cell (wired to the machine's wake
cell) and hands it to the closure as its FIRST parameter:

```rust
rut_vm::register_async!(hosts, "http::stream::http_stream_next",
    (Opaque<HttpStream>,) -> Option<Vec<u8>>,
    move |c: Completer<Option<Vec<u8>>>, s: Opaque<HttpStream>| {
        let w = c.clone();
        std::thread::spawn(move || {
            w.complete(read_chunk(s));     // settle from any thread
        });
    });
```

`Completer<T>` is a small shared cell: `complete(v)`/`fail(msg)` are
callable from any thread (atomics plus a mutex — the VM stays
single-threaded), `fail`'s message becomes the trap **at the await**,
and every settle bumps the machine's wake cell, so a parked driving
loop wakes to it. An optional abort closure runs when the script
cancels a pending future (late results are then simply discarded). The
macro registers the whole row family the weave drives — start, probe,
take, cancel — and the load-time check verifies the expansion against
the declaration, so a decl and its bodies cannot drift apart. IO
written with plain `async`/`await` Rust maps onto this naturally: the
work leaves the VM, and completion is one enqueue back into the ready
queue.

## Structured concurrency, honestly

The language today keeps the engine vocabulary deliberately small: launch,
abort, and await. Racing (`select2` / `select_all`) and the manually
resolvable future (`completer<T>()`) are stdlib surface over the same
engine rows — the losers of a race are cancelled through the ordinary
abort path. Joining a launched future (`await handle`) parses but is
compile-gated, and structured scopes (a block that cancels
its children on exit) are the same story. What exists now is already
enough to structure real programs — the launch/abort receipt gives you
explicit ownership of background work, and drop-based cancellation gives
it a clean off switch — but nothing in the model silently cancels
siblings on your behalf. See the reference on [async and
await](../reference/async.md), [launched futures](../reference/launched-futures.md), and the
[host futures bridge](../reference/host-futures.md); the
[GitHub viewer CLI](../examples/06-github-viewer-cli.md) example shows a
full program living inside this loop.
