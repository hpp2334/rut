# The Rc heap and destructors

rut's heap is **reference-counted** and lives in the guest's shared
linear memory under the `rut-runtime` allocator. When an object's strong
count reaches zero it is queued for destruction and disposed at the next
boundary, deterministically. There is no collector: strong cycles leak
by design — [weak references](weak-refs.md) are the answer. One rut
program runs on one guest execution with one runtime heap and no
atomics, so the counters are plain cells.

## The cell model

Everything except primitives and `function` values is a heap cell:

| Inline (moved by plain copy) | Heap cells (refcounted handles) |
|---|---|
| `u8..u64`, `i8..i64`, `u`/`isize`, `f32`, `f64`, `bool`, `nil` | `str`, `bytes`, `[T]`, enums, structs, interface objects, `opaque` boxes, `?T` boxes, future cells, async state records |

Assignment, argument passing, and returning copy the **handle** (retain),
never the bytes. Mutation through one alias is visible through every
alias — reference semantics is the one default regime; there is no eager
copy anywhere. `bytes::concat(a, b)` is the **only** materializer on
`bytes`.

There is no borrow syntax and no lifetimes: a handle simply keeps its
referent alive, so nothing dangles.

## Refcounting rules

The compiler knows the static type of every binding, so ref-aware
operations are emitted only where a reference can flow:

- Primitives and `function` values move with a plain move — no counting.
- References move with a ref move — retain the new, release the old;
  both steps are exact.
- Function boundaries pass references in typed locals; call/return
  sequences emit the paired inc/dec. A loop over a `[f64]` does no
  per-element counting.
- **Overflow**: an increment past the maximum *immortalizes* the object —
  the count is pinned to the sentinel (the same sentinel static data
  carries) — a deliberate leak instead of unsoundness.
- Debug builds assert the full counter discipline: retain/release
  pairing, no underflow, no double destruction.

**Temporary regions and borrowed reads.** Every owned non-persistent
reference temporary is released at the end of the evaluation region that
consumed it — a statement body, an `if`/`while`/`for` condition or
header, a `when` scrutinee, a block tail, a return expression — and every
early `break`/`continue`/`return` drops the active regions before
branching. Persistent binding cells, parameters, captures and async state
record slots are not temporaries; the frame-exit sweep remains only for
leftover cleanup. A read-only consumer (array/record/field read, slice,
`opaque::downcast`) retains the reference it reads and never claims the
container's ownership; a container transfer (`pop`, move) transfers
ownership exactly once. A temporary whose release is the last strong
reference therefore dies at its region's end, not at function exit.

## Destruction — the `[disposal]` marker

A type opts into destructor code by marking an inherent member
`[disposal]` (see [Rc, dispose, and identity](rc-dispose-identity.md)
for the marker's surface — the name is free, the bracket designates):

```rut
import { DisposalContext } from "builtin";
import { Logger } from "ink";

struct Audit { public log: Logger; public n: i32;

    [disposal] function release(self, cx: DisposalContext) {
        let n2 = self.n; self.log.info(f"released {n2} octets");
    }
}


function work() {
    let log = Logger::new("work");
    let buf = Audit { log: log, n: 4 };
    log.info("working — 4 octets in flight");
}   // buf's count reaches zero here

offer function main() {
    work();   // the boundary drains: dispose runs after main's body
}
```

```text
working — 4 octets in flight
released 4 octets
```

Laws:

- The engine/runtime calls `dispose(self, cx: DisposalContext)` exactly
  once per cell death — when the strong count reaches zero. Types
  without a `[disposal]` member release straight to the field walk.
- `[disposal]` is the engine's cell-death hook, **not a callable method**:
  every source method-call spelling is refused at compile time with
  `` `{name}` is the engine's cell-death hook — a `[disposal]` member runs at refcount zero and cannot be called ``.
  `DisposalContext` is engine-minted; no user call target exists.
- The call runs **at a boundary**, not re-entrantly inside the release:
  death pins the cell, nulls its weak watchers, and queues it; the
  runtime drains the queue (`rut_runtime_drain`) at call/drive
  boundaries — the offer call's end for sync code, each drive turn's end
  for async work — passing the pinned cell as `self` with a freshly
  minted `cx`. The drain is LIFO and loops until the queue is empty.
- A dispose body may itself release references (a field walk that kills a
  child whose own `dispose` is next); the drain handles the newly queued
  cells.
- The context `cx` is engine-minted and empty today; it grows additively,
  never by touching the marker's signature.
- Cancellation drops locals at the suspension point through the same
  queue/drain ([launched futures](launched-futures.md)) — no special case.
- A catchable fault inside a dispose body escalates to a terminal reset
  preserving the full trap handle; a terminal trap reset skips guest
  disposal entirely.

Note the difference from finalizer-based runtimes: `dispose` always
runs, exactly once, at a knowable boundary. There is no "later or never".

## Destruction order

When a cell's strong count reaches zero:

1. Every `Weak` box watching the cell is nulled **before any user code
   runs** — a dispose body that calls `upgrade()` sees `nil`,
   deterministically ([weak references](weak-refs.md)).
2. The cell is pinned and queued; at the drain boundary the type's
   `[disposal]` body runs for cells whose type carries one.
3. Ref-typed children are released through an **explicit iterative
   worklist** (`RVec<i32, HeapAlloc>` over `state().alloc`), never
   recursive `release` calls on the wasm call stack: record fields in
   declaration order, sum payloads, array elements, `opaque` box inners,
   closure captures. The walk is driven by the descriptor's release plan
   from the static-data table and preserves the same observable release
   order. Allocation failure of the worklist is a direct terminal
   `OutOfMemory`; a deep linked list completes without a raw wasm
   `Invalid`/backtrace.
4. Provider opaque handles decrement the host `OpaqueTable` refcount; a
   last drop queues the provider `opaque_drop` release, flushed at the
   same boundary. Native provider resources live outside the guest and
   are released by their provider (and by `rut_host_reset_v1` on reset).
5. The cell slot returns to the runtime heap and is reused by the next
   allocation.

## Buffers, strings, and views

- **Primitive-element `[T]` buffers stay flat**: a `[T]` over numeric or
  `bool` element types stores raw values inline behind the header.
  Element copies in and out are plain moves — no counting. This is the
  one place the everything-is-a-cell law does not reach.
- **`[T]` grows in place**: the array cell carries a runtime length and
  a hidden capacity; `push` doubles the block when needed, so aliases
  follow the same cell. A shared block (a live slice) is copied first,
  and growth is charged against the heap limit before the write.
- **Composite-element buffers store handles**: `[Point]` holds one cell
  handle per element; the buffer itself is the counted unit. A `[?prim]`
  array stores the raw payload plus a one-byte nil tag, never a
  per-element cell; `pop`/index mint a proper optional.
- **A literal or repeat allocates a fresh cell where it is written** —
  including `bytes` and composite literals; nothing folds them into the
  static pool.
- **`str` is immutable**: literal strings live in the guest static data
  as immortal cells (rc sentinel; clone/drop no-ops; weak watching static
  yields `nil`). Runtime-built strings are ordinary heap cells whose
  blocks are shared by slices; the append fast path needs sole ownership
  of the block, so a sliced string copies its own text into a fresh
  block before its first append — a slice never observes the parent
  change.
- **No interior pointers exist anywhere**, which keeps every heap walk a
  simple typed walk.

## Internals

```text
Header:  rc: u32        // strong count; sentinel = immortal/static
         ty: u32        // descriptor index (static-data type table)
         bytes: u32     // accounted bytes, refunded on release
```

Weak lists and disposal-armed markers are runtime side tables, not
header words. Cell kinds: string, array, record (vtable-capable payload
slots), enum (tag + payload slots; dataless variants are immortal
singletons), opaque box, weak box, future cell, async state record.

## Heap accounting and teardown

- The runtime state pins one explicit `Heap` over the region starting
  at `align_up(static_end, 16)`, and every container receives its
  `HeapAlloc` handle explicitly. The backend grows the region only
  through engine-checked linear-memory growth, and every allocation
  checks the cap recorded by
  `rut_runtime_init(static_end, heap_limit_bytes)` before any write.
- Every allocation is charged to the runtime's byte counter; exceeding
  the cap or the engine's Memory maximum is a direct terminal
  `OutOfMemory` trap. There is no `Option`/null result, partial
  allocation, cleanup, or rollback path. `heap_used()`/`heap_peak()`
  report live/peak bytes; the engine's `Limits` mirrors the cap into
  the Memory maximum.
- A terminal reset (`OutOfMemory`, `OutOfFuel`, shadow overflow, wasm
  trap) drops and recreates the Store/Memory/Table and providers — the
  whole heap dies with the memory, no per-object sweep.
- Destruction is fully deterministic under the virtual clock, so a drop
  order reproduces exactly in tests. Identity and equality semantics for
  cell values are covered in [Rc, dispose, and identity](rc-dispose-identity.md).
