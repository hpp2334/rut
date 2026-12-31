# By-reference and nullable

The sharing regime, the nullable `?T`, identity `==`, and the one copy
escape hatch. These laws landed together and they are not optional:
every other page assumes them.

## The sharing regime

- **Primitives and `function` values copy** (immediate slots): `u8..u64`,
  `i8..i64`, `f32`/`f64`, `bool`, and closures' function values.
- **Every cell type shares its cell**: `str`, `bytes`, struct
  records, `[T]` arrays, enums, interface objects, `opaque` boxes, closures'
  captured cells, and `?T` boxes.
- `let b = a` — any cell type — is an O(1) handle move (retain new,
  release old). Mutation through any alias is visible through all of
  them.

```rut
import { Logger } from "ink";

struct Point { public x: i32; public y: i32; }

offer function main() {
    let log = Logger::new("t");
    let p = Point { x: 1, y: 2 };
    let q = p;              // SHARE: one cell, two names — no copy
    p.x = 4;                // q.x is 4 now
    let x2 = q.x; log.info(f"{x2}");
}
```

```text
4
```

- Writing is gated by the **const-binding law**, never by the sharing:
  a `let` binding is mutable by default, and `const` opts out — it
  refuses only the binding's own reassignment, while writes through the
  value stay legal (see
  [Modules and visibility](modules-and-visibility.md)). The const law
  owns bindings and members alike: a `const` field refuses its own
  reassignment the same shallow way, never the writes through it (see
  [Const fields — the write gate](structs.md#const-fields--the-write-gate)).
  Parameters are
  mutable like any `let`: `function step(p: Point)` writes the caller's
  point; a callee that promises not to write simply doesn't.
- A `T` stored into a `?T` slot boxes once — the box **aliases** the
  payload's cell (a share); primitives and `nil` copy the bits. There
  is no deref-on-load/box-on-store special case anywhere.
- Primitive elements in a `[T]` stay flat slots; composite elements are
  handle slots. `for (let x of xs)` yields the **shared** element, not
  a per-element copy — a cell element writes through to the sequence,
  and writes through it are gated by the header exactly like any
  binding (`const` there refuses the loop variable's reassignment).
- The repeat `[v; n]` retains the handle `n` times: every slot aliases
  the one cell. The repeat never copies.

Copy-by-value is unobservable except through the two legal effects:
**aliasing** (writes visible through every binding) and `==` (below).

## `?T` — the nullable type

`?T` is a nil-able cell — a one-slot box. `nil` is the null literal;
dereferencing it traps `NilDeref` — never a silent read.

### Grammar — prefix only, binds tightest

| Spelling | Type | Reading |
|---|---|---|
| `?T` | `T \| nil` | the nullable |
| `[?T]` | `[T \| nil]` | array of nullables |
| `?[T]` | `[T] \| nil` | nullable array |
| `??T` | chained | the same runtime box — one `!` per layer |

There is no postfix `T?` and no `*T` — each falls to the ordinary
error ladder (in type position, "expected a type name"); the nullable
spells `?T`. In expression position, `*x`/`&x` are the ordinary
expression error ("expected an expression") — bindings share by
reference; pass the value itself (binary `*`/`&` operators are
untouched).

### Coercions and uses

**`T → ?T` boxes — implicit, cannot fail. `?T → T` happens ONLY
through the postfix assert `e!`** — one `?` layer per `!`, and a `nil`
operand traps `NilDeref` at the `!`'s own site. `f! = v` is not an
assignable target (an assert is not a place). There is no implicit
deref anywhere: `p.x`, `p.m(..)`, `p[i]`, `for (let x of p)`, arithmetic
on `p`'s payload — every use of a nullable demands the assert first,
spelled `p!.x`, `p!.m(..)`, `p![i]`, `for (let x of p!)`.

```rut
import { panic } from "builtin";

struct Foo {

    public function mk() -> Self { return Foo {}; }
    public function x(self) -> i32 { return 42; }
}


function maybe(v: i32) -> ?Foo {
    if (v > 0) { return Foo::mk(); }
    return nil;
}

offer function main() -> nil {
    let _t: ?Foo = maybe(1);    // T -> ?T boxes — implicit, cannot fail
    let t = _t!;                // ?Foo -> Foo — the assert; traps HERE if nil
    let v = t.x();              // plain receiver — no deref anywhere in sight
    if (v != 42) { panic("wrong"); }
}
```

- `p == nil` / `p != nil` compare against the null slot — the guard;
  `?T == ?T` compares as `T | nil` (see
  [Rc, dispose, and identity](rc-dispose-identity.md)); a MIXED
  `?T`/`T` compare is a compile error —
  ``mixed optional compare — spell `p! == t` or compare the optional with `nil` ``.
- The guard idiom: `if (f != nil) { let t = f!; t.x(); }` — inside a
  true guard the assert cannot trap, but the compiler does not prove
  it (no flow typing). The `!` is the author's mark: `grep '!'` over a
  program is the complete list of its nil-trap sites.
- A `?T` binding IS the cell reference: writes through it hit the
  shared cell (a `nudge(pt: ?Point)` moves the caller's point).
- `nil` typing: a context-free `nil` has type `nil`; in an
  expected-`?T` position it types as that `?T` — so
  `let p: ?Node = nil` and a `left: nil` field in a literal just work.
  Absence reads plainly: a lookup returns `?V`, and `nil` means "not
  found".
- When the cell's refcount reaches zero, the engine queues the type's
  `[disposal]` member — the cell-death hook — to run at the next drain
  boundary (weak boxes null first; see
  [Rc, dispose, and identity](rc-dispose-identity.md)).
- Across the host boundary a crossing `?T` carries an explicit present
  tag (`present:u8 + payload`) — an `offer function -> (?T, err)` is a
  first-struct host answer whose `err` crosses as a `RutStrHandle`.

## `==` — identity for cells, content for text

| Operand type | `==` means | Lowering |
|---|---|---|
| numeric / `bool` primitives | value | IEEE 754 for floats (`NaN != NaN`, `-0.0 == 0.0`) |
| `str` | content (codepoints) | content compare |
| `bytes` | content (octets) | content compare |
| records, tuples, arrays, enums, closures, interface objects, `opaque` | **cell identity** | the raw slot compare |
| `?T` | **exactly `T \| nil`** — `nil` equals only `nil`; two present values by `T`'s own row | the optional compare |

`[1, 2] == [1, 2]` is **false** — two cells. Identity is O(1) with no
deep walk; compare content where content is the contract (a loop, or a
hash/eq interface contract for keys). `?T == ?T` compares as `T | nil`:
two `nil`s are equal, a `nil` and a present value are not, and two
present values compare exactly as their `T` does. See
[Rc, dispose, and identity](rc-dispose-identity.md) for the full law.

## `bytes` is immutable — no copy member

`bytes` bindings share the cell like every other value, and `bytes`
is immutable in the language: there is no `clone` member, no copy
escape hatch. `bytes::concat(a, b)` is the ONE materializing op (by
design, disclosed): the fresh owned join, both operands' window bytes
copying out. `bytes::from(a)` shares the array's live window; the
array's first write copies. Every other type shares on binding, and a
divergent value of any other type is unreachable — build a new one
instead.

```rut
import { Logger } from "ink";

offer function main() {
    let log = Logger::new("t");
    let header = bytes::from([1, 2, 3]);
    let alias = header;                                     // shares: one buffer, two names
    let diverged = bytes::concat(header, bytes::zeroed(0)); // a fresh buffer, same octets
    let v = alias == header; let v2 = diverged == header; log.info(f"{v} {v2}");
}
```

```text
true true
```

## Containers under sharing

- `[T]` stores `T` slots — never a nullable backing. `push` grows the
  array in place, `pop` removes and returns the last element, and `a[i]`
  yields a plain `T` (no assert). `[?T]` is the nullable-element array,
  not a sequence backing. See
  [Built-in generic types](builtin-generic-types.md).
- Keyed collections: `get(k) -> ?V` — `nil` = absent, a hit answers the
  **stored cell** (the aliasing law: two gets of one key name one cell
  until a replace re-stores).
- A slice (`v.slice(a, b) -> [T]`) is an ordinary `[T]` sharing the
  receiver's block: the first write on either side copies that side's
  window out, and a reference-element slice retains its window's
  elements (see [String slicing and views](string-views.md)).
- Erasure rides the same laws: `opaque(v)` aliases the payload's cell,
  and `opaque::downcast::<T>(o)`'s match is the box's own inner cell (see
  [opaque — erasure and downcast](opaque.md)).

## The answer channel

**`(?T, err)` — concretely `(value, ok)` / `(T, str)` — is THE answer
channel.** The convention is law: empty err + a value = success; empty
err + `nil` = "not found"; non-empty err = "failed". The err channel
disambiguates a legitimately-absent value from a failure. The
exactly-one-non-nil invariant is the caller's convention — the engine
types the components and decodes them; it does not police the
combination. A return-position destructure (`let (v, ok) = f();`) is
optimized so the pair mints no cell where it is used as a pair.
