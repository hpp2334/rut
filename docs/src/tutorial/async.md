# Async: futures and await

rut's concurrency is **pull-based**. An `async function` compiles into a
*future* — a cold value that runs nothing until something drives it.
There are no promises that start on creation, no microtask queue, no
implicit scheduling: the host owns time, and code progresses only when
a driving loop pumps it. The model is described in
[the async model](../core-concepts/async-model.md), with the full
surface in [async and await](../reference/async.md) and
[launched futures](../reference/launched-futures.md).

## `async function`, `async { }`, and `await`

Calling an `async function` runs nothing: it returns a cold future — a
`Future<T>`, the ONE async type every producer answers (an `async function`
call, an `async { }` block, `sleep`, the race/completer mints). `await`
is the in-body suspension point, and it consumes the future:

```rut
async function countdown(log: Logger, n: uint32) {
    let i = n;
    while (i > 0) {
        log.info(f"t-{i}");
        await sleep(500);       // await here; the state record saves the continuation
        i -= 1;
    }
    log.info("lift-off");
}
```

A `Future<T>` is never silently discarded: a future in a bare
statement, a statement-block tail, or a `when` statement arm is a
compile diagnostic:
``discarded `Future<nil>` — a cold future runs nothing until it is awaited or launched; `await` it or `launch_future` it, or bind it with `let _ =` to discard it explicitly``.
`let _ =` is the only silent escape; discarding any non-Future
statement value stays quiet. A future in a value position (return, `let`
initializer, call argument, arithmetic, f-string) gets the
`` `Future<T>` is a cold future; `await` it to get `T`, or `launch_future` it ``
advice instead of a generic mismatch — `return work()` reports
``return type mismatch: `nil` expected, `Future<nil>` returned — `Future<nil>` is a cold future; `await` it to get `nil`, or `launch_future` it``.
A `LaunchedFutureHandle` receipt is not a Future: `launch_future(receipt)`
is an argument mismatch naming the receipt, and `await h` diagnoses the
receipt directly.

`async function` is sugar over
the `async { }` block — the block is the primitive, an expression that
mints the future where it stands and answers `Future<T>`:

```rut
let f: Future<nil> = async {          // mints cold; runs when driven
    log.info("later");
};
launch_future(f);
```

Two consume paths:

- **`await fut`** — drive it from this async body, or **join** a future
  something else already drives. Legal only inside
  an async function or async block, and only for `Future<..>` values (which
  is every producer). A future is driven exactly once — started by its
  first awaiter, or by its own task once launched; everyone else who
  awaits it is a waiter that wakes with the same answer. The async body
  is compiled to a heap state record + poll function; `await` saves the
  live state and returns `PENDING`, never parking a wasm stack.
- **`launch_future(fut)`** — hand it to the driving loop and keep a
  receipt. Returns a `LaunchedFutureHandle<T>`, which is *not* a future:
  it cannot be awaited or re-launched. It enqueues its task on the
  ordinary ready FIFO; only inline cold children and woken waiters ride
  the priority FIFO. Its `abort()` returns `true` only on the call that
  initiates cancellation (every repeat and an abort after settle return
  `false` immediately). A running task is flagged and dies at its next
  cancel check, a waiting task is detached and marked ready to reach
  one, a cold Guest child's state releases through its release thunk
  once; cells tear down inline at their last release and no user death
  hook runs. Aborting a parent also cancels its owned child futures —
  even when another reference retains them — while a future handed to
  `launch_future` is
  detached and survives; an externally minted future awaited as a
  parameter is a join and is not owned.

`sleep(ms)` is the one built-in pender — a `Future<nil>` armed on the
runtime's clock at `now + max(ms, 1)`. `sleep(0)` is `sleep(1)` — a real
yield.

Both `launch_future` and `sleep` come from `builtin` (auto-mounted — no
package offer and no `deps` row):

```rut
import { launch_future, sleep } from "builtin";
```

## Who drives?

You never write a driving loop — and neither does the embedder: the
*engine* owns it. The `rut run` CLI boots the program, calls the offer,
and `drive(Wait::Block)`: the engine runs ready tasks, advances the
clock to timer deadlines, polls host futures, and waits only on real
wake sources, until nothing is pending
([the embedder's driving
contract](../reference/embedding.md#the-embedders-driving-contract)).
So a program launches work from `main` and the output simply appears:

```sh
rut run countdown/   # a module dir (rut.jsonc + src/index.rut); main launches the countdown
```

```text
t-3
t-2
t-1
lift-off
```

Launched work outlives `main`: `rut run` drives every launched future
to completion before exiting — **host-backed included**. A launched
host async function ([the host futures
bridge](../reference/host-futures.md)) waits on a host-future record
whose provider worker signals the engine's wake source (component worker
completion, browser fetch wake, or Rust wake); the CLI
waits on the engine's wake sources until those answers land, so the run
ends only at idle or trap. The flip side is law, not a bug: pending work
with no wake source is `Unwakeable` and becomes a terminal
`UnwakeablePending` trap + reset — never an unbounded hang. Cancellation
stays best-effort: `abort()` reaches the provider's cancel barrier; a
worker that already started its blocking call runs to completion and the
late answer is simply discarded.

Calling an async function and awaiting it in the same body is the
straight-line case; launching is for concurrency — independent work
that overlaps through the loop's interleaving.

## Talking to the network: the `http` package

The standard `http` package is async-only where work actually waits.
Everything else — the client, the verbs, the builder — is sync
construction sugar:

```rut
import { HttpClient } from "http";

let client = HttpClient::new();
let (resp, err) = await client.get(url).build().send();
if (err != nil) {
    let why: string = err!.reason;   // the transport failure's text
    return 1;
}
```

The shape, step by step:

- `client.get(url)` (or `request()`, `post`, `put`, `patch`, `del`)
  hands back a `RequestBuilder`; `.method(..)`, `.url(..)`,
  `.header(k, v)` (repeatable), `.body(bytes)` chain on it.
- `.build()` freezes a re-sendable `Request`.
- **`.send()` is the async point.** It answers the **answer channel**
  — `(resp, err)`, exactly one side nil, always — and resolves at
  *headers*: the wire body is still unread.
- From the response side, take one of two readbacks:
  - `await resp!.body()` — drain the remaining body in one future;
  - `resp!.byte_stream()` then `await stream::next()` — one chunk per
    future, `nil` at end-of-stream, for bounded-memory downloads.

Errors come back as data, not traps — on the **answer channel**:
success is `(Response, nil)`, and every status a program observes is
real — 4xx and 5xx included (`resp.ok()` is the 2xx test); a transport
failure is `(nil, SendError)` and `err.reason` carries the text. The
channel's invariant (err nil ⇒ resp real) is the program's knowledge:
each use of a nil side spells the assert — an un-marked use does not
compile, and a marked use on nil traps `NilDeref` at the `!`. A
mid-read wire death stays data — `nil` from `next()` with the reason
in `stream.error()`.

A complete request handler from the repository's GitHub-viewer example —
send, then drain:

```rut
async function do_list(client: HttpClient, owner: string, repo: string, rf: string) -> int32 {
    let url = f"https://data.jsdelivr.com/v1/packages/gh/{owner}/{repo}@{rf}";
    let (resp, err) = await client.get(url).build().send();
    if (err != nil) {
        let why: string = err!.reason;
        eprint(f"rgh: network error: {why}");
        return 1;
    }
    if (!resp!.ok()) {
        let v = resp!.status(); eprint(f"rgh: CDN {v}");
        return 1;
    }
    let (tree, e) = decode_root_bytes(await resp!.body());
    if (e != nil) {
        let why: DecodeJsonError = e!;
        let at2 = why.at; eprint(f"rgh: bad tree JSON at {at2}");
        return 1;
    }
    // ... print the tree ...
    return 0;
}
```

The stream lane walks chunks — send, then loop:

```rut
let (resp, err) = await client.get(url).build().send();
if (err != nil) { return 1; }        // the transport failure — held, answered
let stream = resp!.byte_stream();
while (true) {
    let c = await stream.next();
    if (c == nil) {
        let rerr = stream.error();
        if (rerr != nil) { return 1; }   // failed mid-read
        break;                            // clean end of stream
    }
    let chunk: bytes = c!;
    total += chunk.length();
}
```

## Racing futures and the join tier

`select2(a, b)` races two futures and answers the first-ready side as
an `Either2` (`is_a()`/`a_value()` or `is_b()`/`b_value()`); the losers
are cancelled through the abort flag plus inline state teardown. A
cancelled child never wins a race.
`select_all(futs)` extends the race to a cohort, answering `(i, v)`.
Joining a launched future's value is live: `await f` on a future
another task drives **joins** it — the awaiting task registers and wakes
with the same answer. What stays refused is `await` on the *receipt*:
`await h` on a `LaunchedFutureHandle` diagnoses
``cannot `await` a LaunchedFutureHandle — the receipt is not a Future and cannot be re-launched``.
A manual `Completer<T>`'s `done.resolve(v)` borrows its argument: on
success the settled future acquires its own owned copy of a
reference-typed answer, so the resolver may drop its handle immediately
and the waiter still receives the payload; a failed resolve returns
`false` and acquires or releases nothing. See
[launched futures](../reference/launched-futures.md) for the race and
completer surfaces.

## Parallelism

The language has none: one guest task runs single-threaded on the
engine's one thread with one shared linear memory, one funcref table, and
one runtime heap ([the execution engine](../core-concepts/the-engine.md));
async is the whole concurrency story — futures and tasks are cooperative
interleaving, never parallel execution. The language exposes no threads,
atomics, shared memory, or parallel-loop surface. A host that wants
parallelism runs separate engine sessions, and host-side adapters — the
WASI component adapter's host worker, Rust provider workers, browser
callbacks — may run on OS threads; those are host implementation
threads, not rut language threads, and they never share guest cells or
linear memory (results cross only through host futures and wakes on the
engine thread). rut defines no surface for sharing guest cells.

## Put it together

```rut
import { launch_future, sleep } from "builtin";
import { Logger } from "ink";

async function countdown(log: Logger, n: uint32) {
    let i = n;
    while (i > 0) {
        log.info(f"t-{i}");
        await sleep(500);
        i -= 1;
    }
    log.info("lift-off");
}

offer function main() {
    let log = Logger::new("countdown");
    launch_future(countdown(log, 3));
}
```

```text
t-3
t-2
t-1
lift-off
```

Next: [the packages](packages.md).
