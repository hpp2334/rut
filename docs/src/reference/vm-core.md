# VM core

One VM, one thread, one heap. The VM (`rut-vm`) interprets
[typed bytecode](typed-bytecode.md) over an RC heap with inline
destruction — no JIT, no garbage-collection pass, no background threads.

## The machine

```rust
pub struct Vm {
    code: Code,                   // the program + consts + threaded table
    heap: Heap,                   // the RC heap — refcounted, self-managed
    stack: CallStack,             // the ONE ACTIVE call stack: frames + register windows
    budget: Budget,               // fuel: the per-op countdown + the ops-spent counter
    hosts: HostLane,              // the host-fn dispatch rows (joined from
                                  // the HostRegistry at construction) and the trap channel
    sched: Sched,                 // the async driving loop: tasks, timer futures,
                                  // the virtual clock, the wake cell
}
```

`Vm`'s state fields are private. The program is read through `vm.program()`, and the heap and budget are observed or refueled through the telemetry/budget doors — `vm.heap_usage()`, `vm.heap_peak()`, `vm.fuel_used()`, and `vm.add_fuel()`. Engine domain modules borrow the capsules only through capsule methods; `Domains` is engine-internal.

A `Vm` is single-threaded by construction. The `CallStack` capsule holds
the frames and the one register window stack; its fields are
private to the frame module, and every transition crosses its doors.
A rut frame is one plain record, `RutFrame { func, pc, base, ret_dst }` —
its registers are the window `stack[base .. base + n)`, so a "register"
is a frame slot named by index (the addressing mode of a register-based
bytecode, not a hardware register). A host dispatch pushes a `Frame::Host`
for its body's duration, so rut and host frames interleave on the one
stack. Calls push a window, returns and unwinds truncate the stack back
to the survivor's top; nothing is swapped out and no register file is
allocated per call. Per-function side tables (reference-typed register
indices, per-type field layouts, baked type representations) keep the
hot loop free of type-table lookups.

## The interpreter loop

Every decoded op has a handler — `decode` is a table index, not a byte
scan. On native targets the default engine is a **threaded** dispatcher
(`rut-vm-threaded`): every op ends by tail-calling the next op's handler,
so dispatch is a jump and hot state stays in registers. A portable loop
over the same handler methods backs wasm and other targets; both backends
call the same threaded handler methods, every op has a handler, and
behavior is identical, only the dispatch shape differs. There is no bail
path and no separate match interpreter.

- Direct calls are an index + jump; interface (itable) calls are two loads
  (itable row) + an indirect jump.
- Refcount retain/release are inline in the loop; a release to zero
  nulls the weak list, queues the type's `dispose` body (the
  `[disposal]` contract), and frees
  ([The Rc heap and destructors](rc-heap.md)).
- Fuel is accounted per op — one cheap tick per op, checked every op;
  the heap budget is charged per allocation. There is no interrupt lane:
  nothing preempts a running program between fuel ticks.
- The engine never re-checks an operand's shape — a register holding
  its declared type, a field index against the record's layout — the
  compiler established all of it when it emitted the ops ([the
  finished program](loading.md#the-finished-program)); the loop only
  re-establishes what a script's data can violate at run time (nil,
  bounds, erased types).

## The host boundary

The embedder's host-function binding table (`HostRegistry`) is built **before**
the `Vm` exists and is consumed at construction: the program's function
table is a dense `Vec<Func>` of `Func::Rut(FuncCode)` and
`Func::Host(HostFuncCode { binding, label, params, ret })`, and every
`Func::Host` row's `binding: HostBindingId` is resolved against the
registry immediately, so a declared-but-unbound host function is a
*construction error*, never a mid-run trap. `Spec`, `ModuleId` and the
compiler `HostKey` never enter the VM; the registry and `HostPkgContext`
speak only `HostBindingId` plus shapes. The join produces one dense
dispatch row per function — an adapter code pointer, the body's state
word, the declared return type, and its is-reference verdict — so calling
a host function costs one table copy, no name work, no allocation. A
host row has no bytecode: no register file, pools, spans or positions,
and `FuncCode` carries no `host` field.

- Host bodies are plain Rust functions over `&mut Vm` and slots; arity is
  capped at 8 (the boundary's tuple law), and signatures are derived from
  the body's Rust shape, not written by hand.
- A host body records a trap in a VM-side channel rather than returning
  `Result`; the trap fires before any destination register is written.
- **Re-entrant calls** (a host function calling back into rut) enter on the
  same frame stack, directly above the crossing's `Frame::Host`, under
  the same budget. Returns stop at the host frame and hand the value
  back to the body; a propagated nested trap unwinds only the frames
  above it, leaving the outer frame parked *at the host op*, and
  `resume()` re-runs the host function. A host function that prefers to handle the
  situation itself can catch the trap, add fuel, and retry its nested
  call. `Vm::is_parked()` answers whether a fuel park holds — a root
  frame or a task stack stopped at its pc — the resume door's shape.
- The async host-function lane (`register_async!`/`pkg_async_fn!`) binds
  one Rust `async` handler to the one `Func::Host` row the compiler emits
  for a `host async function` declaration — the row's return is
  `Future<T>`, so async is a type fact, not a family (no async flag, no
  suffix rows); the engine polls the boxed handler future while it is
  watched ([The host futures bridge](host-futures.md)).

## Traps

Bugs are traps, errors are values. Arithmetic overflow, division by
zero, indexing out of bounds, nil dereference,
`panic(...)`, a failed downcast guard, and budget exhaustion all unwind as
`Err(Trap)` — never a Rust panic:

```rust
pub struct Trap { pub kind: TrapKind, pub msg: String }

pub enum TrapKind {
    OutOfFuel, OutOfMemory, Interrupted,
    Overflow, DivByZero, IndexOutOfBounds,
    Panic, BadUnbox, Invalid, NilDeref,
}
```

**Traps are catchable only at the host boundary.** `vm.call(...)` returns
`Result`; rut code never catches one — errors in rut are `(T, err)` tuples
([Errors and optionality](../tutorial/errors.md)). On the way out,
frames are dropped and destructors run: `dispose` bodies fire, borrow
guards release. The `Vm` itself survives a trap — the next call starts
clean.

## Budgets

```rust
pub struct Limits {
    pub fuel: Option<u64>,          // per-op countdown
    pub heap_limit_bytes: Option<u64>,
}
```

- **Fuel** counts ops down. Exhaustion parks the frame at its pc — the
  loop state *is* the frame — so `add_fuel(n)` + `resume()` continues it;
  nothing is lost or restarted. Loop back-edges carry `LoopHead`
  markers so tight loops still park.
- **Heap budget** is checked at every allocation; over-limit allocation
  traps `OutOfMemory` the same parkable way.
- **Heap accounting** is live: `heap_usage()` reports current bytes,
  `fuel_used()` accumulates across resumes.
- **No interrupt lane.** There is no host-requested stop and no
  preemption point; a runaway program is bounded by fuel alone. Native
  (host) bodies run outside the fuel budget and are expected to be fast.
- `Vm::new_from_compiled(c)?.limits(l).build()` takes the limits
  (`.limits(..)` on the builder, or the parts a `Compiled` hands
  over); unset limits mean unbounded fuel and heap — embedders that
  need budgets pass them explicitly
  ([Resource limits and fuel](resource-limits.md)).

## Tasks and the driving loop

A **task** is one parked call stack plus its park reason — the
scheduler's unit of async work. The machine has ONE active stack: a
drive step swaps the task's stack in and the previous one out, and
swaps back when the step parks or ends. Suspending stops a stack and
keeps it; resuming continues it at its saved pc. There is no microtask
queue and no job executor — three queues and a virtual clock:

- `tasks` — the task table (slot-map ids); a parked task's stack is
  stowed whole in its slot. No frame ever copies its state anywhere to
  survive a park.
- `task_ready: VecDeque<u32>` — tasks whose next step is due; each
  parked task holds one reference to the future it waits on.
- `future_timers: BTreeMap<u64, Vec<Slot>>` — timer futures by deadline
  against the VM's **virtual clock** (`now_ms` / `set_now` —
  deterministic; the host advances it explicitly, or maps it to wall
  time). An expired timer future settles `Done`.
- `future_host_pending: Vec<Slot>` — the watched host futures the loop
  polls: a host future is polled while it is **watched** — awaited,
  launched, or raced.
- `run_until_idle(wait)` — the engine's driving loop over these parts:
  drain the task queue and poll the host futures to quiescence, then,
  per turn — a pending deadline: jump the virtual clock to it (`set_now`
  — the deterministic fast-forward; `next_deadline` expires the due
  timers as a side effect) and, under `Wait::Block` with host work
  sharing the wait, park on the machine's wake cell bounded by it —
  or answer `WouldBlock` under `Wait::NonBlock` — until idle or trap
  ([the embedder's driving
  contract](embedding.md#the-embedders-driving-contract)).
- `run_ready()` drains the task queue one step per task, then polls the
  watched host futures, until a spin produces no completion;
  `next_deadline()` expires due timer futures and answers the earliest
  remaining deadline; `pending_tasks()` is the idle test.
- A future settles exactly once — settling is the one way a future
  changes state. The answer is stored on the cell, and every task on
  the future's listener list is queued with its wake: a failed future
  re-raises its trap in each waiter, a cancelled one cancels them, a
  done one hands each waiter the same answer.
- Fuel accounting rides the ordinary per-op budget: an exhausted task
  step parks the task mid-step — its stack STAYS the machine's active
  stack, stopped at the pc — and `add_fuel(n)` + `resume()` continues
  it; nothing is lost or restarted. An abandoned fuel park (anything
  else drives the machine first) is a cancellation.
- The budget sees a parked task: a parked task's stack is
  heap-charged while it parks and refunded when the task runs, dies,
  or is destroyed.

The engine never owns a wall clock: sleeps are virtual-clock deadlines,
and tests virtualize time by advancing the clock — full determinism
([Async and await](async.md), [Launched futures](launched-futures.md)).

## Heap integration

Allocation, retain, and release are inline loop work. There is **no
collection pass at all**: destruction happens at release-to-zero, so
nothing ever interrupts a frame. Strong reference cycles leak by design;
the weak-reference machinery and the shutdown leak report are the
diagnostic surface ([Weak references and the cycle
collector](weak-refs.md), [The Rc heap and destructors](rc-heap.md)).
Heap layout, cell formats, and the bump allocator are [The VM
heap](vm-heap.md).
