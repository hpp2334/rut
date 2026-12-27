# The host futures bridge

Native Rust code can back a rut async function. The contract is one
`async` handler per operation: the handler answers a Rust future, and the
engine is its executor. The engine owns the future; the embedder never
touches a rut cell.

## Declaring a host async function

In any package's source ([host functions](host-fns.md)):

```rut
/// fetch `url`; the answer is the response body
export host async function fetch(url: str) -> bytes;
```

Rules:

- Concrete crossing value types only — type parameters cross as
  prepended `u32` type-id operands (never as value-signature types);
  parameter and answer types come from the crossing set
  ([the host boundary](../core-concepts/host-boundary.md)), and an
  async answer is one crossing shape, never a tuple.
- Arity 0–8.
- `async` is sugar over `Future<T>`: asyncness is a **type fact**, not a
  row family. The row is **one** host row whose return shape is
  `Future<bytes>` — the same `HostKey`, `HostBindingId` and
  `HostFuncCode` shape as a sync host row, with no async flag, no
  family/suffix rows, and no expansion. Calling it compiles to an
  ordinary `Op::Call` of the host row, whose answer is the rut
  `Future<T>`. The future is driven by `await` or `launch_future`
  exactly like any other future; the engine polls its handler future
  while it is watched (awaited, launched, or raced).

## The handler is a future

The embedder binds the row with one Rust closure returning a future:

```rust
use rut_vm::{ HostPkg, Trap };

let mut pkg = HostPkg::new("mypkg");
rut_vm::pkg_async_fn!(pkg, ("index.rut", "fetch"), (String,) -> Vec<u8>,
    |url: String| async move {
        let (tx, rx) = rut_vm::oneshot::<Vec<u8>>();
        std::thread::spawn(move || {
            let data = std::fs::read(&url).unwrap_or_default();
            let _ = tx.send(data);
        });
        rx.await.map_err(|_| Trap::new(rut_vm::TrapKind::Invalid, "worker dropped"))
    });
// the built pkg rides the run chain: .host(pkg.build())
// (Session::builder().bundle(program).host(pkg.build()).build().compile()?)
```

The handler takes the row's owned crossing parameters (no `&mut Vm` — a
future cannot re-enter the machine) and answers
`Future<Output = Result<T, Trap>>`; `T: Answer` — the encode half of the
typed boundary, sealed like `Ret` (the read half). `?` works inside the
future, and an `Err` traps at the `await`. A borrowed `&str` parameter
cannot ride into a `'static` future: spell owned `String`/`Vec<u8>`.

**Thread law**: the VM stays single-threaded. A worker touches only its
own shared state and the receiver's registered waker — every rut cell is
minted on the VM thread when the future is polled to `Ready`. An answer
born off the VM thread is `Hosted<T>`, boxed ON the VM thread at the
poll ([opaque — erasure and downcast](opaque.md)).

**Cancellation is a drop**: no abort closure exists. The rut future's
death releases its box, which drops the Rust future and runs its `Drop`s.
A worker learns of the cancellation the Rust way — `Sender::send`
answers `Err` with the value back.

## `oneshot`

The one primitive an async handler needs to bridge a worker or another
runtime to the engine:

| Member | Thread | Meaning |
|---|---|---|
| `rut_vm::oneshot::<T>() -> (Sender<T>, Receiver<T>)` | any | a single-value channel; the receiver is a Rust `Future<Output = Result<T, Canceled>>` |
| `Sender::send(v: T) -> Result<(), T>` | any thread | deliver the answer and wake the receiver's registered waker; a dropped receiver answers `Err(v)` |
| dropping the sender | any | answers `Err(Canceled)` and wakes the receiver |
| `Receiver` | VM thread | the future the handler awaits; registering its waker is the engine's `HostWakes` cell |

## Registering — `pkg_async_fn!`

`pkg_async_fn!` registers **one** row at its structured
`(module_path, leaf)` locator:

```rust
rut_vm::pkg_async_fn!(pkg, ("net/index.rut", "fetch"), (String,) -> Vec<u8>, handler);
// registers the one row in module `net/index.rut`; the driver resolves
// (package, "net/index.rut", "fetch") against the mounted Spec/ModuleTree
```

The raw twin `register_async!` (on a `HostRegistry` built outside the
chain) takes the dense `HostBindingId` from the host plan:

```rust
let plan = compiled.host_plan();
let id = plan.binding_id("mypkg", "net/index.rut", "fetch").expect("mypkg row");
let mut hosts = rut_vm::interp::HostRegistry::new();
rut_vm::register_async!(hosts, id, (String,) -> Vec<u8>, handler);
```

| Emitted row | Signature | Role |
|---|---|---|
| `Func::Host` at `HostBindingId` (label `mypkg:net:fetch`) | `(args) -> Future<T>` | the host row; its adapter runs the one async handler, wraps the future in the engine's `HostFuture`, and mints the rut `Future<T>` eagerly |

The binding's derived signature is `HostSig::new(&[args...],
Shape::future(T::SHAPE))` — the same `Future<T>` shape the declaration
carries, so the boot join and the driver's install check compare the
two structurally. There is no per-row family, no `async` flag on
`HostRow`/`HostFuncCode`, and no suffix expansion; the single handler is
bound to the same row as its declaration.

Rut side, the handler's Rust surface is invisible — callers see a normal
async function:

```rut
import { encode_utf8, launch_future, sleep } from "builtin";

// `fetch` is the host's async function (the mypkg:fetch row above);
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

## Eager start and the executor

The adapter polls the boxed future **once at the mint**:

- `Ready(Ok(answer))` mints the rut future already settled (`Done`); the
  answer is marshaled onto the heap on the VM thread right there;
- `Ready(Err(trap))` mints it `Failed(trap)` — the trap re-raises at the
  `await`;
- `Pending` mints it `Running` over the boxed future's store cell.

While the rut future is watched, `run_ready()` polls the box once per
spin with the machine's waker (`Waker::from(vm.host_wakes())`): a
`Ready` settles the rut future and wakes its waiters; `Pending` stays in
the poll set. The waker bumps the machine's wake cell, so a future woken
from another thread wakes the parked driving loop.

## The embedder's loop

One door drives everything — the engine's protocol at the `Block`
policy parks on the machine's wake cell until a handler future makes
progress, so idle and trap are the only exits
([the embedder's driving contract](embedding.md#the-embedders-driving-contract)):

```rust
vm.call::<_, ()>("main", ())?;
vm.run_until_idle(rut_vm::interp::Wait::Block)?;
```

Inside each turn, `run_ready()` drains the ready task queue, polls the
watched host futures once each (a ready one settles and queues its
awaiting task), then drains again — one pass settles a completed host
future end to end. `vm.pending_tasks()` counts ready tasks, armed
timers, and the watched host set, so a worker that never completes keeps
the machine busy forever — the flip side of drop-cancellation, and the
law under `Block`: no wall-clock budget, no hang guard. An event-loop
host that cannot park hand-drives instead: one `run_ready()` pass per
tick, or the `Wait::NonBlock` policy, which answers
`Idle::WouldBlock` the moment only host-parked work remains.

The virtual clock works here too: drive with finite fuel and
`vm.set_now` for deterministic tests
([resource limits](resource-limits.md)).

## In-tree users

The standard HTTP lane registers one `async` handler per row:
`http_send` (in `net/index.rut`), `http_body`, and `http_stream_next`
(in `stream/index.rut`) are `export host async function` rows whose
handlers await reqwest worker threads' signals (or the fixture lane's
virtual clock). Their `HostPkg` registrations use the exact module-path
locators — `("net/index.rut", "http_send")`,
`("stream/index.rut", "http_body")`,
`("stream/index.rut", "http_stream_next")` — one handler and one row
each. Mount it with `pkgs/http/rut`; the full walk-through is
[the GitHub viewer example](../examples/06-github-viewer-cli.md).

Plain `host function` rows (synchronous, run to completion inside the
crossing) are the other half of the boundary — see
[embedding and native modules](embedding.md).
