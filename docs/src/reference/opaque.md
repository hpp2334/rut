# opaque — erasure and downcast

`opaque` is the erasure-box engine primitive: a concrete type whose
values box any value — **forgetting the static type and keeping the
runtime type for downcast only**. Erasure is a call you write; the
static type system never loosens, and rut has no cast syntax for it
(`as` is the numeric cast only).

## The surface

`opaque` is a declared engine primitive, **ambient** — no `import` gates
it. Its entire API:

| Member | Meaning |
|---|---|
| `opaque(v)` | erasure: box any value, interface objects included, by its exact static spelling; answers the `opaque` box |
| `opaque::downcast::<T>(o) -> ?T` | checked recovery: the box's inner cell when the exact spelling matches, `nil` on a mismatch |
| `unopaque::<T>(o) -> T` | the erasure inverse: the typed value on an exact match, the `BadUnbox` trap on a mismatch |

```rut
import { Logger } from "ink";

struct Point { public x: int32; public y: int32; }
enum Flavor { Sour, Sweet }

offer function main() {
    let log = Logger::new("t");
    let box1 = opaque(Point { x: 1, y: 2 });   // erasure = call of the type name
    let p = opaque::downcast::<Point>(box1);      // ?Point — the nullable
    when (p != nil) {
        true -> { let v = p!.x; let v2 = p!.y; log.info(f"point {v} {v2}"); },
        else  -> { log.info("point: nil"); },
    }
    let wrong = opaque::downcast::<int32>(opaque(Flavor::Sour));  // nil, no trap
    let v3 = wrong == nil; log.info(f"wrong == nil: {v3}");
}
```

```text
point 1 2
wrong == nil: true
```

## The laws

- **Construction is erasure.** Every value can become `opaque` —
  interface objects included — and the box records the value's **exact
  static spelling** at the seal site. Under the all-cells regime, boxing
  is **zero-copy**: the box stores the payload's cell handle, so
  mutations through the original name are visible through the box (the
  alias law, see
  [By-reference and nullable](by-reference-and-nullable.md)). A
  primitive payload copies the bits — value semantics where aliasing is
  unobservable:

  ```rut
  import { Logger } from "ink";

  offer function main() {
      let log = Logger::new("t");
      let n = 5;
      let b = opaque(n);    // a prim payload COPIES the bits
      n = 9;                // ...so the source moving stays out
      let v = opaque::downcast::<int32>(b)!; log.info(f"{v} vs {n}");
  }
  ```

  ```text
  5 vs 9
  ```

- **A match is the box's own inner cell.** The recovered `?T` shares the
  box: writes through the recovery are the source's, in both directions,
  through every holder. A primitive payload reads the copied value.
- **A mismatch is `nil`.** There is no flag and no zero value — the miss
  is the nullable's null; an unguarded dereference traps `NilDeref`,
  never a silent zero.
- **`unopaque::<T>` is the inverse — the bad-cast lane.** Where
  `downcast::<T>` reports a miss as `nil`, `unopaque::<T>(b) -> T` demands
  the sealed type: a match moves the payload out (the same inner-cell
  alias law — a record's recovery writes through to the source), a
  mismatch is the `BadUnbox` trap naming **both** the requested type and
  the erased actual type: ``BadUnbox: cannot recover `{want}` from erased box holding `{actual}` ``
  (for example ``BadUnbox: cannot recover `string` from erased box holding `int32` ``):

  ```rut
  import { Logger } from "ink";

  offer function main() {
      let log = Logger::new("t");
      let b = opaque(7);
      let n: int32 = unopaque::<int32>(b);
      log.info(f"{n}");
  }
  ```

  ```text
  7
  ```

  The split is the language's cast discipline: the box matches only its
  exact static spelling, so any mismatch — interface spelling included —
  is a runtime fact of the erased content and traps, never a silent
  zero. Reach for `downcast::<T>` when `nil` is a meaningful miss; reach
  for `unopaque::<T>` when only the exact type will do.
- **Interface type arguments are legal.** `opaque::downcast::<Drawable>`
  and `unopaque::<Drawable>` compile; an interface spelling recovers a box
  sealed **as that interface**, and only that exact spelling matches (a
  box sealed as a concrete implementer does not match the interface
  spelling). Visibility stays a compile-time/static rule — no runtime
  visibility guard is involved.
- **A box's type question is the recovery**: a statically-`opaque`
  value is an `opaque`, always — asking what the box "really is" is
  the recovery's job. `opaque::downcast::<T>(o) != nil` is the check and
  the recovery in one spelling (the miss is the null; see the laws
  above); the static identity question is `is_same_type::<T, U>()`'s,
  spelled on types, never on boxes.

  ```rut
  import { Logger } from "ink";

  offer function main() {
      let log = Logger::new("t");
      let b = opaque("hello");
      let v = opaque::downcast::<string>(b) != nil; let v2 = opaque::downcast::<int64>(b) == nil; log.info(f"{v} {v2}");
  }
  ```

  ```text
  true true
  ```

- **Boxes are never equal unless identical**: `opaque(v) == opaque(v)`
  is `false` — two boxes, two cells. Box once, compare boxes.
- **Interface values box too**: an interface object seals like any cell
  under its exact static spelling, and `opaque::downcast::<I>` /
  `unopaque::<I>` recover it at that interface spelling. Fixed arrays box
  fine; their identity covers the element type.

## Composition and costs

`opaque` is a concrete primitive, not a lattice node: it composes in
every type position trivially — `[opaque]`, fields,
returns, parameters.

```rut
import { Logger } from "ink";

struct Point { public x: int32; public y: int32; }

offer function main() {
    let log = Logger::new("t");
    let boxes: [opaque] = [opaque(Point { x: 3, y: 4 }), opaque("two")];
    let vec: [opaque] = [opaque(5)];
    let v = boxes.length(); let v2 = vec.length(); log.info(f"{v} {v2}");
}
```

```text
2 1
```

- The rut-side box is one small cell: the erased value rides inline in
  the box, and cell churn is recycled by the runtime heap. Heap
  accounting charges the box's cell, as always (see [Reified types and
  layout](reified-types.md)).
- The host side of the same surface is separate — **provider handles
  and in-process Rust payloads** over the one shared `OpaqueTable`
  (`HostOpaque` with a generation fence). An external provider row
  takes/returns `opaque` as a provider-local `u32` handle (0 = null) —
  a core result-block local handle or a component `outcome.refs` entry;
  the table maps it to a global refcounted handle, deduping
  `(provider, local)` and queueing releases. The provider releases a
  dropped handle through `opaque_drop` (component `opaque-drop`); the SDK
  hook `on_opaque_drop(fn(u32))` fires exactly once when that handle's
  last reference drops (unknown or 0 ids call nothing), and reset invokes
  the hooks for every still-live id before clearing the handle set.
  An in-process `kind: "rust"`
  row takes/returns `HostOpaque` directly:
  `HostOpaque::new<T: Send + Sync + 'static>(v)` mints an
  `Arc<dyn Any + Send + Sync>` payload entry in the same table,
  `HostOpaque::nil()` is the nil token (handle 0, `is_nil()`),
  `HostOpaque::clone` retains and the last drop releases the entry, and
  `downcast<T>(&self) -> Result<Arc<T>, Trap>` reads the concrete payload
  (`TrapKind::Invalid` on nil, a non-payload/provider-local/foreign
  handle, a stale token after reset, or a wrong-type downcast). A rut
  erasure box that holds a provider handle or Rust payload round-trips
  identity/dedupe; `opaque(nil)` is null handle 0; a non-nil rut erasure
  box without a Rust-hosted payload (and a provider-local handle) crossing
  a rust row faults `Invalid`; async row arguments keep their opaque
  payload pins alive for the future's lifetime. A terminal reset bumps the
  table generation and drops every remaining payload entry once, making
  old tokens stale (`Invalid`). A box's proper `downcast` on the rut side
  checks the stored rut value's type. See [providers — opaque
  handoff](providers.md), [host functions](host-fns.md#in-process-rust-host-providers),
  and [the value boundary](value-boundary.md).
- An `opaque` box can do nothing until it is recovered — no methods, no
  fields, no format-string rendering. That is the difference from
  gradual typing: the erased-storage type for a hot loop is a smell;
  lints flag downcasts inside loop bodies and `opaque`
  parameters/returns on non-storage functions.
