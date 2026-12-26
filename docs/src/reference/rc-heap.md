# The Rc heap and destructors

rut's heap is **reference-counted**. When an object's strong count reaches
zero it is destroyed **immediately**, at a deterministic point in the
program. There is no collector: strong cycles leak by design —
[weak references](weak-refs.md) are the answer. Every VM owns one heap on
one thread, so the counters are plain cells with no atomics and no
locks.

## The cell model

Everything except primitives and `function` values is a heap cell:

| Inline (moved by plain copy) | Heap cells (refcounted handles) |
|---|---|
| `u8..u64`, `i8..i64`, `u`/`isize`, `f32`, `f64`, `bool`, `nil` | `str`, `bytes`, `[T]`, enums, structs, interface objects, `opaque` boxes, host boxes, `?T` boxes, future cells |

Assignment, argument passing, and returning copy the **handle** (retain),
never the bytes. Mutation through one alias is visible through every
alias — reference semantics is the one default regime; there is no eager
copy anywhere. `bytes.concat(a, b)` is the **only** materializer on
`bytes`.

There is no borrow syntax and no lifetimes: a handle simply keeps its
referent alive, so nothing dangles.

## Refcounting rules

The compiler knows the static type of every register, so ref-aware ops
are emitted only where a reference can flow:

- Primitives and `function` values move with a plain move — no counting.
- References move with a ref move — retain the new, release the old;
  both steps are exact.
- Function boundaries pass references in registers; call/return
  sequences emit the paired inc/dec. A loop over a `[f64]` does no
  per-element counting.
- **Overflow**: an increment past `u32::MAX` *immortalizes* the object —
  the count is pinned to the `0` sentinel (the same value interned
  literals use) — a deliberate, logged leak instead of unsoundness.
- Debug builds assert the full counter discipline: retain/release
  pairing, no underflow, no double destruction.

## Destruction — the `[disposal]` marker

A type opts into destructor code by marking an inherent member
`[disposal]` (see [Rc, dispose, and identity](rc-dispose-identity.md)
for the marker's surface — the name is free, the bracket designates):

```rut
import { DisposalContext } from "builtin";
import { Logger } from "ink";

struct Audit { public log: Logger; public n: i32;

    [disposal] function release(self, cx: DisposalContext) {
        self.log.info(f"released {self.n} octets");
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

- The engine calls `dispose(self, cx: DisposalContext)` exactly
  once per cell death — when the strong count reaches zero. Types
  without a `[disposal]` member release straight to the field walk.
- The call runs **at a call boundary**, not re-entrantly inside the
  release: death pins the cell and queues it, and the interpreter
  drains the queue at its call boundaries — the root call's end for
  sync code, each drive step's end for the async tasks — passing the
  pinned cell as `self` with a freshly minted `cx`.
- A dispose body may itself release references (a field walk that
  kills a child whose own `dispose` is next): the drain loops until
  the queue stays empty.
- The context `cx` is engine-minted and empty today; it grows
  additively, never by touching the marker's signature.
- Cancellation drops locals at the suspension point through the same
  machinery ([launched futures](launched-futures.md)) — no special case.

Note the difference from finalizer-based runtimes: `dispose` always
runs, exactly once, at a knowable point. There is no "later or never".

## Destruction order

When a cell's strong count reaches zero:

1. Every `Weak` box watching the cell is nulled **before any user code
   runs** — a dispose body that calls `upgrade()` sees `nil`,
   deterministically ([weak references](weak-refs.md)).
2. The type's queued `dispose` body runs for cells whose type
   carries a `[disposal]` member (pinned cell, then released).
3. Ref-typed children are released **recursively**: record fields in
   declaration order, sum payloads, array elements, `opaque` box inners,
   closure captures. The walk is driven by a per-type release plan built
   once from the type table.
4. Host box payloads run their Rust `Drop` at the same point — sockets,
   files, and textures die with the last handle, not "sometime later". An
   opt-in `finalize` hook (no-op default) runs *before* the payload's
   `Drop`; a rut value the payload held releases through the same walk.
5. The block store frees the cell's variable-size payload; the slot
   returns to the arena free list and is reused by the next mint
   ([the VM heap](vm-heap.md)).

## Buffers, strings, and views

- **Primitive-element `[T]` buffers stay flat**: a `[T]` over numeric or
  `bool` element types stores raw values inline behind the header.
  Element copies in and out are plain moves — no counting. This is the
  one place the everything-is-a-cell law does not reach.
- **`[T]` grows in place**: the array cell carries a runtime length and
  a hidden capacity; `push` doubles the block when needed, so aliases
  follow the same cell. A shared block (a live slice) is copied first,
  and growth is charged against the heap budget before the write.
- **Composite-element buffers store handles**: `[Point]` holds one cell
  pointer per element; the buffer itself is the counted unit. A
  `[?prim]` array stores the raw payload plus a one-byte nil tag, never a
  per-element cell; `pop`/index mint a proper optional.
- A literal or repeat allocates a fresh cell where it is written;
  nothing folds it into the constant pool.
- **`str` is immutable**: interned literals live in the module's constant
  pool (immortal); runtime-built strings are ordinary cells whose
  buffers live in refcounted blocks shared by slices. The engine's append
  fast path needs sole ownership of the block, so a string someone has
  sliced copies its own text into a fresh block before its first append —
  a slice never observes the parent change.
- **No interior pointers exist anywhere**, which is what keeps every
  heap walk a simple typed walk.

## Internals

```text
Header:  rc: u32        // strong count; u32::MAX = immortal sentinel
         ty: u32        // index into the type table
         bytes: u32     // accounted bytes, refunded on release
```

The weak lists (referent slot word → its `WeakBox` cells) and the
disposal-armed markers (cells whose `dispose` is queued or has run)
are arena side tables, not header words.

Cell kinds: string, array (growable), record
(every user struct — vtable + payload slots), enum (tag + payload
slots; dataless variants are immortal singletons), opaque box, weak box,
and the future cell (`Future<T>` — the async lane's one mint: a body
and its arguments while cold, its settled answer, its listener list).
A parked **task stack** is charged against the heap budget while it
parks and refunded when the task runs, dies, or is destroyed. Reified
layouts are covered in [reified types and layout](reified-types.md).

The engine's two counting ops are exact and total:

```rust
fn retain(&self, p: Slot) { /* rc += 1 */ }

fn release(&self, p: Slot) {
    let n = rc(p) - 1;                 // underflow is a bug: assert
    set_rc(p, n);
    if n == 0 { destroy(p); }          // order above; no suspect list
}
```

Destruction is fully deterministic under the virtual clock, so a drop
order reproduces exactly in tests. Identity and equality semantics for
cell values are covered in [Rc, dispose, and identity](rc-dispose-identity.md).
