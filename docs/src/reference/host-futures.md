# The host futures bridge

Native Rust code can back a rut async function. The contract is one closure
per operation: spawn the work, hand out a **`Completer<T>`**, and settle
it from anywhere. The engine owns the future; the embedder never
touches a cell.

## Declaring a host async function

In any package's source ([host functions](host-fns.md)):

```rut
/// fetch `url`; the answer is the response body
export host async function fetch(url: str) -> bytes;
```

Rules:

- Concrete crossing signatures only — no generic host async functions;
  parameter and answer types come from the crossing set
  ([the host boundary](../core-concepts/host-boundary.md)).
- Arity 0–8.
- Calling one **runs nothing inside rut**: the call site compiles to
  `Op::Call` of the row's `__start` thunk plus `Op::HostFuture` — a
  future born **running** over the host state cell the `__start`
  answer boxed. It is driven by `await` or `launch_future` exactly
  like any other future; the engine polls its `__yield` row while the
  future is watched (awaited, launched, or raced).
- The declared name itself is **never dispatched** — calling through it
  traps with a teaching message: the future is minted at the call
  site; `await` (or `launch_future`) drives it.

## `Completer<T>`

The completion cell — the one helper a host async function's body needs:

| Member | Thread | Meaning |
|---|---|---|
| `Completer::with_wake(wakes) -> Completer<T>` | the row sugars (`__start`, VM thread) | a fresh cell: atomic state + a mutex slot + the machine's wake cell, one `Arc` — the body never mints, the sugar hands it in |
| `.clone()` | any | another handle on the **same** cell — never a copy of the state |
| `.complete(v: T)` | any thread | settle with the answer |
| `.fail(msg: String)` | any thread | settle with a failure — `msg` **becomes the trap at the await** |
| `.poll() -> i32` | any | the driving loop's probe: `PENDING` (0) / `READY` (1) / `FAILED` (2) |
| `.take_result() -> Result<T, Trap>` | VM thread | drain the answer — one take; a second take traps; taking while pending traps |

`T: Answer` — the encode half of the typed boundary, sealed like `Ret`
(the read half): the answer types are rut-vm's own vocabulary. An
answer born off the VM thread is `Hosted<T>` — the payload the worker
completes with, boxed ON the VM thread at the take. The completer
itself crosses boxed under `opaque` — the `__start` row answers the
box, and that box is the state cell the future's host source holds
([opaque — erasure and downcast](opaque.md)). The handle the caller
sees is `Future<T>`, the engine's own type; the cell it drives is
engine representation.

**Thread law**: the VM stays single-threaded. Worker threads touch only
the completer's atomics + mutex; every rut cell is minted on the VM
thread when the answer is marshaled.

**Late answers are disclosed best-effort**: after a cancellation the
thread runs to its blocking completion and the result is simply never
taken.

## Registering — `pkg_async_fn!`

One closure (plus an optional abort hook) expands into the five rows
the engine drives. On the installer lane the row names are bare and the
pkg's scope prefixes at the install; the raw `register_async!` twin
(full `scope::name` strings on the bare registry) is the escape hatch —
same emitter, same family:

```rust
use rut_vm::{ HostPkg, Completer, Vm };

let mut pkg = HostPkg::new("mypkg");
rut_vm::pkg_async_fn!(pkg, "fetch", (String,) -> Vec<u8>,
    |c: Completer<Vec<u8>>, url: String| {
        let w = c.clone();
        std::thread::spawn(move || {
            match std::fs::read(url) {
                Ok(data) => w.complete(data),
                Err(e) => w.fail(e.to_string()),
            }
        });
        // return; the future parks on the handed cell
    });
// the built pkg rides the run chain: .pkg(pkg.build())
```

| Emitted row | Signature | Role |
|---|---|---|
| `mypkg::fetch` | `(args) -> T` | the decl row — a teaching trap, never dispatched |
| `mypkg::fetch__start` | `(args) -> opaque` | calls the closure, boxes the `Completer` — the state cell the future's host source holds |
| `mypkg::fetch__yield` | `(state) -> i32` | the probe the **engine polls** while the future is watched: 0 pending / 1 ready / 2 failed |
| `mypkg::fetch__take` | `(state) -> T` | marshals the answer onto the heap **on the VM thread** — the engine calls it to settle the future; a `Hosted<T>` answer is boxed here, at the take; a failure becomes the future's trap |
| `mypkg::fetch__cancel` | `(state)` | the abort hook the engine calls when the future is cancelled; otherwise the disclosed no-op |

The abort-closure form receives a `Completer<T>` clone (safe to move
anywhere); without it, cancellation is the documented best-effort law —
the thread finishes, the late result is discarded.

Rut side, the closure's own surface is invisible — callers see a
normal async function:

```rut
import { encode_utf8 } from "builtin";
import { launch_future, sleep } from "futures";

// `fetch` is the host's async function (the mypkg::fetch row family above);
// a stand-in body keeps the block runnable end to end:
async function fetch(path: str) -> bytes {
    await sleep(5);
    return encode_utf8("hostname");
}

async function grab(path: str) -> bytes {
    let body = await fetch(path);
    return body;
}

offer function main() {
    launch_future(grab("/etc/hostname"));
}
```

## The embedder's loop

One door drives everything — the engine's protocol at the `Block`
policy parks on the machine's wake cell until the completers answer,
so idle and trap are the only exits
([the embedder's driving contract](embedding.md#the-embedders-driving-contract)):

```rust
vm.call::<_, ()>("main", ())?;
vm.run_until_idle(rut_vm::interp::Wait::Block)?;
```

Inside each turn, `run_ready()` drains the ready task queue, polls the
watched host futures (each poll runs the `__yield` probe; a ready one
settles through `__take` and its awaiting task is queued), then drains
again — one pass settles a completed host future end to end.
`vm.pending_tasks()` counts ready tasks, armed timers, and the watched
host set, so a worker that never completes keeps the machine
busy forever — the flip side of best-effort cancellation, and the law
under `Block`: no wall-clock budget, no hang guard. An event-loop host
that cannot park hand-drives instead: one `run_ready()` pass per tick,
or the `Wait::NonBlock` policy, which answers `Idle::WouldBlock` the
moment only host-parked work remains.

The virtual clock works here too: drive with finite fuel and
`vm.set_now` for deterministic tests
([resource limits](resource-limits.md)).

## In-tree users

The standard HTTP lane is a `register_async!` client: `http_send`
(living in the package's `net/` mod), `http_body`, and
`http_stream_next` (in `stream/`) are `export host async function` rows whose
bodies park `Completer`s answered from reqwest worker threads (or the
fixture lane's virtual clock); the registrations spell the paths
(`"net::http_send__start"` et al). Mount it with `pkgs/http/rut`; the full
walk-through is
[the GitHub viewer example](../examples/06-github-viewer-cli.md).

Plain `host function` rows (synchronous, run to completion inside the
crossing) are the other half of the boundary — see
[embedding and native modules](embedding.md).
