# The Rc heap

rut's heap is **reference-counted** and lives in the guest's shared
linear memory under the `rut-runtime` allocator. When an object's strong
count reaches zero its cell is torn down immediately, deterministically
— cells are queued nowhere. There is no collector: strong cycles leak
by design — [weak references](weak-refs.md) are the answer. One rut
program runs on one guest execution with one runtime heap and no
atomics, so the counters are plain cells.

## The cell model

Everything except primitives and `function` values is a heap cell:

| Inline (moved by plain copy) | Heap cells (refcounted handles) |
|---|---|
| `uint8..uint64`, `int8..int64`, `u`/`isize`, `float32`, `float64`, `boolean`, `nil` | `string`, `bytes`, `[T]`, enums, structs, interface objects, `opaque` boxes, `?T` boxes, future cells, async state records |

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
  sequences emit the paired inc/dec. A loop over a `[float64]` does no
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

## Destruction

When a cell's strong count reaches zero it is torn down immediately,
inline — there is no destructor hook and no deferred queue. The order:

1. Every `Weak` box watching the cell is nulled **before any user code
   or field teardown runs** — a later `upgrade()` sees `nil`,
   deterministically ([weak references](weak-refs.md)).
2. Ref-typed children are released through an **explicit iterative
   worklist** (`RVec<i32, HeapAlloc>` over `state().alloc`), never
   recursive `release` calls on the wasm call stack: record fields in
   declaration order, sum payloads, array and map elements,
   `opaque` box inners, closure captures. The walk is driven by the
   descriptor's release plan from the static-data table and preserves
   the same observable release order. Allocation failure of the worklist
   is a direct terminal `OutOfMemory`; a deep linked list completes
   without a raw wasm `Invalid`/backtrace.
3. Provider opaque handles decrement the host `OpaqueTable` refcount; a
   last drop queues the provider `opaque_drop` release, flushed at the
   next call/drive boundary. Host provider resources (`wasi` components,
   `web-wasm` modules, in-process Rust rows) live outside the guest and
   are released by their provider (and by `rut_host_reset_v1` or
   component cancel/recreate on reset).
4. The cell slot returns to the runtime heap and is reused by the next
   allocation.

## Buffers, strings, and views

- **Primitive-element `[T]` buffers stay flat**: a `[T]` over numeric or
  `boolean` element types stores raw values inline behind the header.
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
- **`string` is immutable**: literal strings live in the guest static data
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

Weak lists are runtime side tables, not header words. Cell kinds:
string, array, record (vtable-capable payload slots), enum (tag +
payload slots; dataless variants are immortal singletons), opaque box,
weak box, future cell, async state record.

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
  cell values are covered in [Rc and identity](rc-identity.md).
