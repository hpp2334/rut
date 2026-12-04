# Built-in generic types

The built-in sequence and wrapper surfaces: the heap array `[T]`, the
nullable `?T`, `Weak<T>`, and the keyed collections.

## `[T]` — the heap array

`[T]` is the spelling of the heap array: **runtime length, growable in
place**. It is the one sequence type. The type is grammar, resolved
directly — no `use` names it.

```rut
use ink::{ Logger };

struct Point { x: i32; y: i32; }

entry fn main() {
    let log = Logger("t");
    let xs: [i32] = [1, 2, 3];   // the literal allocates the cell
    let ys: [?Point] = [nil; 4]; // the repeat: a VALUE and a count
    log.info(f"{xs.len()} {ys.len()}");
}
```

```text
3 4
```

- Construction has three forms: the **literal** `[a, b, c]`, the
  **repeat** `[v; n]` (a value and a count), and the **empty literal**
  `let xs: [T] = [];` followed by `push`. A scalar/`nil` fill is the
  memset-class op; a ref fill retains the cell handle `n` times — every
  slot aliases the one cell (the sharing law: the repeat never copies).
- `[T]` is a cell handle — shared like every non-primitive: assignment
  aliases, mutation is visible through every handle, and growth keeps
  those aliases valid.
- `a[i]`, `a[i] = x`, `.len()`, and `for (x of a)` are
  compiler-lowered to the fused array ops — never a per-element call.
  Out-of-bounds traps. Element reads and writes are plain `T`: there is
  no nullable backing, so no `!` is needed (`[?T]` remains the
  nullable-element array).
- `for (x of a)` reads the length **once at loop entry** (the snapshot
  law). Pushes in the body do not extend the walk; shrinking below the
  walk traps on the out-of-bounds read. The same loop law governs `str`
  and `bytes`.

| Member | Meaning |
|---|---|
| `push(v: T) -> nil` | append; amortized O(1) growth in place |
| `pop() -> T` | remove and return the last element; **traps on empty** |
| `a[i]`, `a[i] = x` | element access; out-of-bounds traps |
| `len() -> i32` | the live element count |
| `for (x of a)` | snapshot iteration; `x` is the shared element |
| `slice(from, to) -> ?[T]` | a fixed-length window; see [String slicing and views](string-views.md) |

- A window is a shared cell: reads and writes go through to the parent,
  parent growth keeps the window attached to the same cell, and the
  window's own length stays fixed. `push`/`pop` through a window trap —
  copy the elements out to grow or shrink. See
  [String slicing and views](string-views.md).
- `[T]` has **no declared members**, so it can never satisfy an
  interface. Membership is the wrapper's job: `ArrFlow<T>` and
  `JsonArr<T>` wrap `[T]` directly and carry the flow/json members (see
  [the standard library](stdlib.md)). `bytes::from(a: [u8])` is the
  binary freeze.

## `?T` — the nullable

`?T` is a nil-able cell: a one-slot box whose payload is a `T` or the
null slot. `nil` is its null literal — and the empty type's one value: a
context-free `nil` has type `nil`, while nullable positions
(`let p: ?T = nil`, `p == nil`, `left: nil` in a literal) type it as
`?T`. Dereferencing `nil` is the `NilDeref` trap — never a silent read.

The spelling is **prefix-only and binds tightest** — `?` applies to the
type term that follows:

| Spelling | Type | Reading |
|---|---|---|
| `?T` | `T \| nil` | the nullable |
| `[?T]` | `[T \| nil]` | array of nullables |
| `?[T]` | `[T] \| nil` | nullable array |
| `??T` | chained | the same runtime box — one `!` per layer |

- Coercions are asymmetric: **`T → ?T` boxes** (the box *aliases* the
  payload's cell — a share; primitives copy bits), implicit, cannot
  fail; **`?T → T` happens ONLY through the postfix assert `e!`** (a
  field-0 read plus nil check) — one `?` layer per `!`, and a `nil`
  operand traps `NilDeref` at the `!`'s own site.
- Uses demand the assert: `p!.x`, `p!.m(..)`, `p![i]`, `for (x of p!)`,
  arithmetic on the payload.
- `p == nil` / `p != nil` compare against the null slot; `?T == ?T` is
  slot identity (see [Rc, dispose, and identity](rc-dispose-identity.md)).
- A `?T` binding IS the cell reference — writes through it hit the
  shared cell (gated only by the `const` opt-out, see
  [Modules and visibility](modules-and-visibility.md)).
- When the cell's refcount reaches zero, the engine runs the type's
  `[disposal]` member (`<free>(self, cx)`) — the cell-death hook, not a
  per-value attach ([the Rc heap](rc-heap.md)).
- Across the host boundary `?T` crosses nil-flattened when its element
  crosses.

## `Weak<T>` — the weak reference

`Weak<T>` is a core source class whose private `opaque` field holds an
*unretained* word to a
referent — a weak never keeps anything alive. The name is
**import-gated**: spell `use core::{ Weak };` or the bare `Weak`
diagnoses `` `Weak` is not in scope — `use core::{ Weak }` ``.

```rut
use core::{ Weak };
use ink::{ Logger };

struct Tile { v: i32; }

entry fn main() {
    let log = Logger("t");
    let tile = Tile { v: 7 };
    let w = Weak::new(tile);        // the class-method construction
    let got: ?Tile = w.upgrade();  // the live referent, or nil once dead
    log.info(f"{got!.v}");
}
```

```text
7
```

- `Weak::new(v)` traps on a `nil` `v`. There is no type bound: `T` may
  be any type, so `Weak<i32>` compiles and `Weak::new(3)` traps at
  runtime (*"weak needs a reference type"*). `Weak<?U>` is
  legal and `upgrade()` answers `??U`.
- The referent's death nulls every weak box before any user code runs;
  `upgrade()` answers `nil` deterministically from then on.
- A weak edge closes no cycle: strong cycles still leak — see
  [Rc, dispose, and identity](rc-dispose-identity.md).

## Keyed collections

`HashMap<K, V>` and `HashSet<T>` (package `nmapset`) wrap a native key
table. Admission is the compile-time **union bound**
`K requires i8 | i16 | i32 | i64 | u8 | u16 | u32 | u64 | bool | str | bytes`
— a key type outside the set fails at the instantiation (escape hatch:
encode it canonically to `bytes`). Float keys are absent by design:
floats have no stable equality contract. The API is
`new`/`with_capacity`/`put`/`get`/`has`/`remove`/`len`; `get` answers
`?V` — `nil` is absent, and a hit returns the **stored cell**, not a
copy (the aliasing law).

**Iteration.** Both classes mark the engine's `[iterable]` contract:
`for (let k of m)` walks a map's **keys** and `for (let x of s)` a
set's **elements** — the value rides the law it always has,
`m.get(k)` answers the stored cell. The walk is the **snapshot** taken
when the loop starts (puts/removes inside the body never touch it), in
**birth order** — insertion order of live entries; a
remove-then-reinsert moves the key to the end. A yielded key is a
**fresh cell** of equal content, never the map's own (there is no
stored key cell to hand out) — `get` stays the way to a stored cell.
The loop body is the emit closure: scalars copy in, so accumulators are
shared record cells (see [Control flow](control-flow.md)).

```rut
use nmapset::{ HashMap };
use ink::{ Logger };

struct Sum { total: i32 = 0; }

entry fn main() {
    let log = Logger("ages");
    let ages = HashMap<str, i32>::new();
    ages.put("ada", 36);
    ages.put("grace", 45);
    // the loop body IS the emit closure — scalars copy in, so the
    // accumulator is a shared record cell
    let acc: ?Sum = Sum { };
    for (let name of ages) {
        acc!.total += ages.get(name)!;   // the assert peels each nullable use
    }
    log.info(f"total={acc!.total} count={ages.len()}");
}
```

```text
total=81 count=2
```

## Absence and errors

- **Absence** is `nil` on a nullable: a lookup returns `?V`, and `nil`
  means "not found".
- **Errors** are the answer channel: `(?T, err)` — see
  [Primitive types](primitive-types.md).
- **Type-erased recovery** is `opaque::downcast<T>(o) -> ?T` — the
  checked lane, `nil` on a miss; `unopaque<T>(o) -> T` is the inverse,
  the bad-cast lane — see [opaque — erasure and downcast](opaque.md).

A nullable/enum value is not compared structurally with `==` — test it
with `when`, a `nil`/`!= nil` guard, or the payload.
