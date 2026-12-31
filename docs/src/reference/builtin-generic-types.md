# Built-in generic types

The built-in sequence and wrapper surfaces: the heap array `[T]`, the
nullable `?T`, `Weak<T>`, and the keyed collections.

## `[T]` — the heap array

`[T]` is the spelling of the heap array: **runtime length, growable in
place**. It is the one sequence type. The type is grammar, resolved
directly — no `import` names it.

```rut
import { Logger } from "ink";

struct Point { x: i32; y: i32; }

offer function main() {
    let log = Logger::new("t");
    let xs: [i32] = [1, 2, 3];   // the literal allocates the cell
    let ys: [?Point] = [nil; 4]; // the repeat: a VALUE and a count
    let v = xs.len(); let v2 = ys.len(); log.info(f"{v} {v2}");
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
  The repeat count must be non-negative: a negative count faults
  `Invalid` with `array repeat: negative count ({n})`; `0` is a legal
  empty array.
- `[T]` is a cell handle — shared like every non-primitive: assignment
  aliases, mutation is visible through every handle, and growth keeps
  those aliases valid.
- `a[i]`, `a[i] = x`, `.len()`, and `for (let x of a)` are
  compiler-lowered to the fused array ops — never a per-element call.
  Out-of-bounds traps. Element reads and writes are plain `T`: there is
  no nullable backing, so no `!` is needed (`[?T]` remains the
  nullable-element array).
- `for (let x of a)` reads the length **once at loop entry** (the
  snapshot law). Pushes in the body do not extend the walk; shrinking
  below the walk traps on the out-of-bounds read. The same loop law
  governs `str` and `bytes`.

| Member | Meaning |
|---|---|
| `push(v: T) -> nil` | append; amortized O(1) growth in place |
| `pop() -> T` | remove and return the last element; **traps on empty** |
| `a[i]`, `a[i] = x` | element access; out-of-bounds traps |
| `len() -> i32` | the live element count |
| `for (let x of a)` | snapshot iteration; `x` is the shared element |
| `slice(from, to) -> [T]` | a copy paid on first write; see [String slicing and views](string-views.md) |

- A slice is another value of its type: it shares the block and copies on
  first write. See [String slicing and views](string-views.md).
- `[T]` has **no declared members**, so it can never satisfy an
  interface. Membership is the sink adapter's job: `ArrFlow<T>` (in
  the `flow` package) is the array sink adapter (see
  [the packages](packages.md)). `bytes::from(a: [u8])` is the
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
- Uses demand the assert: `p!.x`, `p!.m(..)`, `p![i]`, `for (let x of p!)`,
  arithmetic on the payload.
- `p == nil` / `p != nil` compare against the null slot; `?T == ?T`
  compares as `T | nil` — `nil` equals only `nil`, two present values
  by `T`'s own `==` (see [Rc, dispose, and identity](rc-dispose-identity.md)).
- A `?T` binding IS the cell reference — writes through it hit the
  shared cell (gated only by the `const` opt-out, see
  [Modules and visibility](modules-and-visibility.md)).
- When the cell's refcount reaches zero, the engine queues the type's
  `[disposal]` member (`<free>(self, cx)`) — the cell-death hook, not a
  per-value attach ([the Rc heap](rc-heap.md)). The hook is engine-only:
  a source method call to it is refused at compile time with
  `` `{name}` is the engine's cell-death hook — a `[disposal]` member runs at refcount zero and cannot be called ``;
  `DisposalContext` is engine-minted, so no user call target exists.
- Across the host boundary a crossing `?T` carries an explicit present
  tag (`present:u8 + payload`), so a present nil is distinct from
  absence (`Option<Option<T>>` is representable on the wire).

## `Weak<T>` — the weak reference

`Weak<T>` is a builtin `intrinsic struct` whose hidden `opaque` slot
(field 0, synthesized by the compiler) holds an
*unretained* word to a
referent — a weak never keeps anything alive. The name is
**import-gated**: spell `import { Weak } from "builtin";` or the bare `Weak`
diagnoses `` `Weak` is not in scope — `import { Weak } from "builtin"` ``.

```rut
import { Weak } from "builtin";
import { Logger } from "ink";

struct Tile { v: i32; }

offer function main() {
    let log = Logger::new("t");
    let tile = Tile { v: 7 };
    let w = Weak::new(tile);        // the struct-method construction
    let got: ?Tile = w.upgrade();  // the live referent, or nil once dead
    let v2 = got!.v; log.info(f"{v2}");
}
```

```text
7
```

- There is no type bound: `T` may be any type, so `Weak<i32>` compiles.
  Construction validates the descriptor before the handle: a
  non-reference descriptor (a primitive, a `function` value, a non-cell
  type — even for value `0`) traps `Invalid` with
  ``Weak::new needs a reference type — `T` is not one`` (naming the
  type); a nil value traps `Weak::new: nil has no cell to watch`; a
  bogus positive handle traps `Weak::new: invalid value handle`.
  `Weak<?U>` is legal and `upgrade()` answers `??U`.
- The referent's death nulls every weak box before any user code runs;
  a temporary's reference is released at the end of its evaluation
  region, and `upgrade()` answers `nil` deterministically once the last
  strong reference is released.
- A weak edge closes no cycle: strong cycles still leak — see
  [Rc, dispose, and identity](rc-dispose-identity.md).

## Keyed collections

`map<K, V>` is the one keyed collection, and it is a **builtin primitive**,
not a package struct — its literal/index/compound/pair forms, the closed
key set, the `?V` aliasing law, and the unit map ("a set is
`map<K, nil>`") live on
[Primitive types](primitive-types.md#keyed-tables--mapk-v). Iteration
order is unordered (hash/table order).

```rut
import { Logger } from "ink";

struct Sum { total: i32 = 0; }

offer function main() {
    let log = Logger::new("ages");
    let ages = map::<str, i32>{ "ada": 36, "grace": 45 };
    let ada = "ada";
    ages[ada] += 1;                        // compound: read, assert, store
    // scalars copy in, so the accumulator is a shared record cell
    let acc: ?Sum = Sum { };
    for (const (name, age) of ages) {      // destructured pair: name, age
        acc!.total += age;
    }
    let v = ages[ada]!; let v2 = acc!.total; let v3 = ages.len(); log.info(f"ada={v} total={v2} count={v3}");
}
```

```text
ada=37 total=82 count=2
```

## Absence and errors

- **Absence** is `nil` on a nullable: a lookup returns `?V`, and `nil`
  means "not found".
- **Errors** are the answer channel: `(?T, err)` — see
  [Primitive types](primitive-types.md).
- **Type-erased recovery** is `opaque::downcast::<T>(o) -> ?T` — the
  checked lane, `nil` on a miss; `unopaque::<T>(o) -> T` is the inverse,
  the `BadUnbox` lane naming both the requested and the erased actual
  type — see [opaque — erasure and downcast](opaque.md).

`?T == ?T` compares as `T | nil` — `nil` equals only `nil`, two present
values by `T`'s own `==`; enum members compare by identity. Test absence
with a `nil`/`!= nil` guard or the payload, and enum values with `when`
(see [Rc, dispose, and identity](rc-dispose-identity.md)).
