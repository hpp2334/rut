# Rc and identity

One memory regime: every non-primitive value is a shared, refcounted
heap cell; destruction is deterministic; `==` is identity for cells.

## Reference semantics

Every non-primitive value — struct records, `string`, `bytes`,
`[T]`, enums, `opaque` boxes, interface-typed values, `?T` boxes,
closures' captured cells — is a **heap cell handle**:

- assignment, argument passing, and returning copy the handle
  (retain/release), an O(1) move;
- **mutation is visible through every alias**;
- writing is gated by the const-binding law (see
  [Modules and visibility](modules-and-visibility.md)), never by the
  sharing.

Every owned non-persistent reference temporary is released at the end of
the evaluation region that consumed it — a statement body, an
`if`/`while`/`for` condition or header, a `when` scrutinee, a block tail,
a return expression — and early `break`/`continue`/`return` drops the
active regions first. Persistent bindings, parameters, captures and async
state slots are not temporaries. A read-only consumer retains the
reference it reads without claiming container ownership; a transfer
(`pop`, move) transfers exactly once.

There is no eager copy of any composite — bindings share by reference.
**`bytes::concat(a, b)` is the one copy escape hatch**: the fresh owned
join — both operands' octets copy out (`bytes::from(a)` shares the
array's live window; the array's first write copies). Every other type
shares on binding; a
divergent value of any other type is unreachable — build a new one
instead.

Recursive shapes (`next: ?Node`, trees, lists) are legal: composite
fields and elements are pointer-sized handle slots, and the refcount
walk sees every handle field via the compile-time field table (see
[Reified types and layout](reified-types.md)).

## Weak references

`Weak<T>` (see [Built-in generic types](builtin-generic-types.md))
demotes any handle to a non-keeping reference:

```rut
import { Weak } from "builtin";
import { Logger } from "ink";

struct Tile { public v: int32; }

offer function main() {
    let log = Logger::new("t");
    let tile = Tile { v: 7 };
    let w = Weak::new(tile);        // does NOT keep the cell alive
    let got: ?Tile = w.upgrade();  // the live referent, or nil once dead
    let v2 = got!.v; log.info(f"{v2}");
}
```

```text
7
```

A weak only watches a cell: `Weak::new` over a non-reference descriptor
traps `Invalid` with
``Weak::new needs a reference type — `T` is not one`` (naming the
type), and a nil value traps `Weak::new: nil has no cell to watch`.
The referent's death nulls every weak box before its fields are
released, so `upgrade()` sees `nil` immediately and deterministically.
A weak edge closes no cycle: strong cycles (two records holding each
other, a container that holds its own observer) still leak to engine
shutdown — the memory law is the program's; break cycles with `Weak`.

## Identity — `==`

`a == b` is a built-in operator: no dispatch, no opting in, no
element-wise story. `a != b` is its negation.

| Operand type | `==` means | Lowering |
|---|---|---|
| numeric / `boolean` primitives | value | compare, IEEE 754 for floats (`NaN != NaN`, `-0.0 == 0.0`) |
| `string` | content (codepoints) | content compare |
| `bytes` | content (octets) | content compare |
| records, tuples, arrays, enums, closures, interface objects, `opaque` | **cell identity** | the raw slot compare |
| `?T` | **exactly `T \| nil`** — `nil` equals only `nil`; two present values by `T`'s own row | the optional compare |

- Identity is the only `==` sharing can defend: with aliasing
  everywhere, structural equality of two independently built cells is
  ambiguous, and identity is O(1) with no deep walk.
  `[1, 2] == [1, 2]` is **false** — two cells, and so are two records
  built from equal fields.
- Enum members are immortal singletons, so `Flavor::Sour == Flavor::Sour`
  is `true` — the one place identity quietly behaves as value.
- Closure objects compare by identity. A **named** function (or member)
  value is one canonical closure object per function and per type
  instantiation — so `add == add`, `let f = add; f == add`, `f() == f()`
  (where `f` returns `z`), `Tally::plus == Tally::plus`, and
  `id::<int32> == id::<int32>` are `true`; distinct instantiations of the
  same function type are distinct objects, so `tag::<int32> != tag::<string>`
  (for a `function tag<T>() -> int32`). Instantiations with different
  function types are not `==`-comparable at all (`id::<int32>` and
  `id::<int64>` have different function types, and equality requires equal
  types). A **closure expression** evaluates to a new object each time, so
  `g() != g()` (where `g` returns `z()`) and `mk() != mk()` are `true`.
  Matching code or captures do not make two closure objects equal, and a
  named function's object never equals a closure expression's object of
  the same type.
- `?T == ?T` compares as `T | nil`: two `nil`s are equal, a `nil` and a
  present value are not, two present values by `T`'s law; `p == nil`
  compares against the null slot — the guard. `?function(..)` follows
  `?T`: two optionals wrapping the same canonical named function object
  are equal, two present closure objects compare by identity, and `nil`
  equals only `nil`.
- Field-wise comparison is a library interface contract (`hash` + `eq`
  spelled per type) — the mechanism value-keyed maps ride. It is
  not connected to `==`.
- Incompatible equality is a compile error:
  ``cannot compare `A` with `B` — operands must have the same type``; a
  comparison with `nil` against a non-nullable diagnoses
  `` `nil` compares only with a nullable — `A` is not `?T` ``; a mixed
  optional/required compare diagnoses
  ``mixed optional compare — spell `p! == t` or compare the optional with `nil` ``.
  The `operands must have equal width` wording belongs only to arithmetic
  and bitwise operators whose operands are mismatched numbers/ints.
- `when` literal patterns are unaffected: arms match compile-time
  values, never runtime `==`.
