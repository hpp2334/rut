# Rc, dispose, and identity

One memory regime: every non-primitive value is a shared, refcounted
heap cell; destruction is deterministic; `==` is identity for cells.

## Reference semantics

Every non-primitive value — struct records, `str`, `bytes`,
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

## Disposal — the cell-death contract (the `[disposal]` marker)

Destructors are implemented, not attached. A type opts in with one
`[disposal]`-marked member in its body (the name is free — the bracket
designates):

```rut
import { DisposalContext } from "builtin";
import { Logger } from "ink";

struct Conn { public log: Logger; public url: str;

    [disposal] function close(self, cx: DisposalContext) {
        let url2 = self.url; self.log.info(f"closed {url2}");
    }
}


offer function main() {
    let log = Logger::new("t");
    let c = Conn { log: log, url: "tcp://edge" };
    log.info("main is done");
}   // c's refcount reaches zero here; dispose runs at the call boundary
```

```text
main is done
closed tcp://edge
```

- A `[disposal]` member is queued when the cell's refcount reaches
  **zero** and runs at the next drain boundary — deterministic
  destruction, not a collector callback. The dying value arrives as
  `self`; the fields release after the body returns. The member's NAME
  IS FREE — the bracket designates, the spelling never does (one
  `[disposal]` member per struct).
- The hook is **engine-only** and not callable: every source method-call
  spelling is refused at compile time with
  `` `{name}` is the engine's cell-death hook — a `[disposal]` member runs at refcount zero and cannot be called ``.
- `cx: DisposalContext` is **engine-minted**, one per call. It is
  empty today — the parameter exists so the context can grow
  additively without ever touching the marker's signature.
- `DisposalContext` is the **import-gated** builtin `intrinsic struct`:
  `import { DisposalContext } from "builtin";` brings it in
  ([builtin and the packages](packages.md)). Using it without the
  import line diagnoses
  `` `DisposalContext` is not in scope — `import { DisposalContext } from "builtin"` ``.
  The marker stands alone — there is no `Disposal` interface behind it
  and no import for the bracket word itself.
- One marked member per struct, by the marker's own law — there is no
  per-value attach and nothing to attach twice.
- The body runs at a call boundary, not re-entrantly inside the
  release; the full sequence — weak boxes nulled first, then
  `dispose`, then the iterative field walk — is
  [the Rc heap](rc-heap.md)'s destruction order. The field walk drains
  children through an explicit runtime worklist, never recursive
  `release` calls on the wasm stack, so a deep linked list completes
  without a raw wasm trap.
- The host side of the same law: a host payload's finalizer runs at
  cell death, before the payload's own Rust `Drop`.

Because every shared value now has a single knowable death — its
refcount reaching zero — a struct can carry its own destructor: no
wrapper struct and no mint-site bookkeeping, just the body member.

## Weak references

`Weak<T>` (see [Built-in generic types](builtin-generic-types.md))
demotes any handle to a non-keeping reference:

```rut
import { Weak } from "builtin";
import { Logger } from "ink";

struct Tile { public v: i32; }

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
The referent's death nulls every weak box before any user code runs.
A weak edge closes no cycle: strong cycles (two records holding each
other, a container that holds its own observer) still leak to engine
shutdown — the memory law is the program's; break cycles with `Weak`.

## Identity — `==`

`a == b` is a built-in operator: no dispatch, no opting in, no
element-wise story. `a != b` is its negation.

| Operand type | `==` means | Lowering |
|---|---|---|
| numeric / `bool` primitives | value | compare, IEEE 754 for floats (`NaN != NaN`, `-0.0 == 0.0`) |
| `str` | content (codepoints) | content compare |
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
- `?T == ?T` compares as `T | nil`: two `nil`s are equal, a `nil` and a
  present value are not, two present values by `T`'s law; `p == nil`
  compares against the null slot — the guard.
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
