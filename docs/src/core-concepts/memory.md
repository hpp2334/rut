# Memory: the Rc heap, weak refs, and cycles

rut's memory management is **reference counting with deterministic
destructors and no collector**. An object is destroyed the moment its
last strong reference goes away — at a knowable statement, not "at some
future GC". An owned non-persistent reference temporary is released at
the end of the evaluation region that consumed it (a statement,
condition/header, scrutinee, block tail, or return expression; early
branches drop active regions first), while persistent bindings,
parameters, captures and async state slots live on their own terms. The
cost is honesty about cycles: a strong cycle never reaches zero, so it
lives until the engine session is torn down. rut makes that a stated
rule and ships `Weak<T>` as the first-struct answer, instead of hiding
it behind a collector.

## Everything is a cell

Every non-primitive value — strings, byte buffers, arrays, records,
enums, interface objects, erasure boxes, nullable boxes, future cells
and async state records — is a heap cell. The heap lives in the guest's
shared linear memory under the `rut-runtime` allocator: each cell starts
with a header (a refcount, a type descriptor reference, flags). One rut
program runs on one guest execution with one runtime heap and no
atomics, so the counts are plain integers.

Because assignments and passes copy *handles*, not payloads, the
refcount traffic is exactly the aliasing the program performs:

```rut
import { Logger } from "ink";

struct Node { public next: ?Node }

offer function main() {
    let log = Logger::new("cells");
    let a: ?Node = Node { next: nil };
    let b = a;              // one retain
    let v = a == b; log.info(f"a == b: {v}");   // one cell — it dies when the LAST of a, b goes away
}
```

```text
a == b: true
```

The compiler knows every binding's static type, so it emits ref-aware
moves only where references flow; scalar code pays nothing. Function
boundaries do the paired inc/dec; a flat primitive buffer's element
traffic is plain slot moves.

## Deterministic destruction — queued disposal

When a count reaches zero, destruction runs in a fixed order:

1. **Weak boxes null first, then the cell is pinned and queued.** A type
   carrying a `[disposal]` member gets it called — the signature is
   `(self, cx: DisposalContext)`, the engine minting the cx. Cell death
   does not re-enter user code inline: the dying cell is pinned, every
   weak watching it is nulled *before any user code runs*, and the cell
   is queued. The runtime drains the disposal queue at call and drive
   boundaries (`rut_runtime_drain`), LIFO, looping until it is empty; the
   dispose body runs with the pinned cell, then fields release in
   declaration / sum / array / opaque / closure order. The hook is
   engine-only — source method calls to a `[disposal]` member are refused
   at compile time naming the cell-death hook.
2. **Fields release**, through an explicit iterative runtime worklist
   (`RVec<i32, HeapAlloc>` over `state().alloc`), never recursive
   `release` calls on the wasm stack — a dying record's strings, arrays,
   and boxes release their own references, so nothing is pinned until
   session teardown just because its owner died, and a deep linked list
   completes without a raw wasm `Invalid`/backtrace. Worklist allocation
   failure is a direct terminal `OutOfMemory`; a genuine resource limit
   is a clean terminal trap with source metadata.
3. **Provider opaque handles are host-table handles.** A provider
   handle's translation/refcount table lives in `rut-host`
   (`OpaqueTable`); the last guest drop decrements the global refcount,
   and a queued normal last-drop release is flushed at the same ordered
   boundary (or by the terminal reset transaction). Provider-local
   handles are dropped through the provider contract (core ABI
   `opaque_drop` or component `opaque-drop`); provider resources
   release deterministically at reset/drop.

```rut
import { DisposalContext } from "builtin";
import { Logger } from "ink";

struct Connection {
    url: str;
    log: Logger;

    function open(url: str, log: Logger) -> Connection {
        return Connection { url: url, log: log };
    }

    [disposal] function close(self, cx: DisposalContext) {
        let url2 = self.url; self.log.info(f"closed {url2}");
    }
}

offer function main() {
    let log = Logger::new("rc");
    let conn = Connection::open("tcp://edge", log);
    log.info("main is done — the count hits zero at the boundary");
}
```

```text
main is done — the count hits zero at the boundary
closed tcp://edge
```

Compare this with finalizer-based designs: there is no finalizer that
"may run later or never", no flush phase, and no resource whose release
time you cannot point at in your own code.

Two edge rules worth knowing:

- **Refcount overflow pins.** If a counter would exceed its maximum,
  the object is deliberately immortalized rather than wrapping.
- **Static data is immortal.** The static pool holds only immutable
  language data — `str` literal cells/buffers — plus metadata,
  descriptors, vtables, trace/release/disposal table indices. Static
  addresses carry the rc sentinel: clone and drop are no-ops, a weak
  watching static yields `nil`, and static data is never written or
  freed. `bytes` and composites allocate fresh heap cells at their
  literal sites.

## Weak references

`Weak::new(v)` mints a `Weak<T>` over `v`'s cell that **never keeps
anything alive**; `w.upgrade()` answers `?T` — the retained referent, or
`nil` once it died. Construction is the struct-method form, with no type
bound — `Weak<i32>` compiles — and validates the descriptor before the
handle: a non-reference descriptor (including a primitive or `function`
value, even for value `0`) traps `Invalid` with
``Weak::new needs a reference type — `i32` is not one`` (naming the
type); a nil value traps `Weak::new: nil has no cell to watch`; a bogus
positive handle traps `Weak::new: invalid value handle`. The name is
**import-gated** — spell `import { Weak } from "builtin";`, or the bare
`Weak` diagnoses
`` `Weak` is not in scope — `import { Weak } from "builtin"` ``.

```rut
import { Weak } from "builtin";
import { Logger } from "ink";

struct Model {
    name: str;
}

struct View {
    model: ?Model;
    observer: ?Weak<Model>;      // a back-pointer that closes no cycle
}

offer function main() {
    let log = Logger::new("rc");
    let m = Model { name: "doc" };
    let v = View { model: nil, observer: Weak::new(m) };   // observe without owning
    let name2 = m.name; log.info(f"holding {name2}; the view holds only a weak edge");
    m = Model { name: "next" };   // the old cell's last strong reference dies here
    let v2 = v.observer!.upgrade() == nil; log.info(f"upgrade() answers nil: {v2}");
}
```

```text
holding doc; the view holds only a weak edge
upgrade() answers nil: true
```

The two shapes that cause accidental cycles — **back-pointers**
(child → parent) and **caches** (a table that should not extend
lifetimes) — are exactly what `Weak` is for. A path through a `Weak`
does not close a strong cycle.

## The cycle policy

**A strong cycle is a leak — deterministically.** Its members live
until the engine session is dropped; no collector ever runs, no pass
interrupts execution, and destructor ordering never surprises you.
Guidance is lint-level, not runtime:

- resource-holding types (types with `[disposal]` members or provider
  handles) must not participate in strong cycles;
- parent/child and observer shapes take `Weak` back-pointers;
- pure-data cycles are harmless — they cost only memory.

## The self-managed heap

Every byte backing a rut value is allocated through the runtime's one
explicit pinned heap inside the guest's shared linear memory. The
runtime state owns a single pinned `Heap` and passes its `HeapAlloc`
handle explicitly to every runtime container (vectors, strings, maps,
queues, boxes, state tables) — there is no ambient/global allocator.
The heap owns the region starting at `align_up(static_end, 16)`; its
backend may grow the region only through engine-checked linear-memory
growth, and every allocation checks the recorded byte limit before any
write. The discipline is the point, not the allocator:

- **Cell allocation** draws from the runtime heap and clears new state
  records; freed slots are reused.
- **Variable-size payloads** (string octets, array element runs) live
  in refcounted blocks; a slice shares the block (O(1)), and a write
  requires sole ownership — a shared block is copied before the first
  append.
- **Static data** lives between `STATIC_BASE` and `static_end` in the
  linear memory and is immutable/immortal as above.
- **The heap limit** is a recorded byte cap (`rut_runtime_init`), not
  the OS: allocations check it before any write, and exceeding it (or
  the engine's memory maximum) is a direct terminal `OutOfMemory` trap
  → ordered hard reset. There is no `Option`/null result, partial
  allocation, cleanup, or rollback path — any allocation failure is
  terminal `OutOfMemory`. `sizeof` is not a C-ABI surface; the
  runtime's live/peak counters (`heap_used`/`heap_peak`) report exact
  accounted bytes.

Why self-manage instead of using the host's allocator?

1. **Budgets.** An embedder can say "this session gets N bytes" and get
   a loud terminal `OutOfMemory` reset instead of an OS abort.
   `heap_used()` is exact because every allocation is accounted.
2. **Teardown.** A terminal reset drops and recreates the Store, memory,
   and table (and resets providers) — nothing per-object leaks past the
   session — important for wasm pages and plugin hosts that spawn and
   kill scripts.
3. **Static/weak/disposal discipline** needs the runtime's own headers
   everywhere.

See the reference on [resource limits](../reference/resource-limits.md)
for the full knob set and [the execution engine](the-engine.md) for the
runtime/layout contract.

## What this buys you

- **Deterministic resource release** — the property the whole design
  is organized around. If your script opened something, the closing
  statement is knowable.
- **No pauses.** There is no collection pass; destruction happens
  through a boundary drain, so nothing ever interrupts a frame.
- **A small, honest mental model.** Sharing is by reference, copies are
  built explicitly (see [everything is a value](everything-is-a-value.md)),
  lifetimes are refcounts, and the one thing refcounts cannot do —
  cycles — is a documented rule with a first-struct tool.
