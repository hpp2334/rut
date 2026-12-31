# Reified types and layout

Every value's type is available at runtime as a type descriptor. Cell
payloads are untagged 8-byte slots in the emitted statically typed
core wasm; hot paths carry no runtime tags. This page is the
language-facing contract; the descriptor itself is guest static data
([static data](engine.md#static-data)), not a script value.

## Where reification is language-facing

| Surface | Mechanism |
|---|---|
| `is_same_type::<T, U>()` — the static type question | the compile-time type-identity fold (see [builtin::ty](#builtinty-the-ungated-question)) |
| `opaque::downcast::<T>` recovery | the box's recorded runtime type (see [opaque — erasure and downcast](opaque.md)) |
| host boundary checks | every crossing is checked against the declared parameter type |
| diagnostics | stack traces and host tooling read the same descriptors |

## `builtin::ty`: the ungated question

```rut
import { is_same_type } from "builtin";
import { Logger } from "ink";

struct Point { public x: int32; public y: int32; }

offer function main() {
    let log = Logger::new("t");
    let v = is_same_type::<Point, Point>(); let v2 = is_same_type::<Point, string>(); log.info(f"same={v} other={v2}");
}
```

```text
same=true other=false
```

- `is_same_type::<T, U>() -> boolean` is the static type question's one
  public spelling. The answer is the **identity of the instantiated
  type**: unique per compiled program, stable across modules, comparable only.
  `[float32]` ≠ `[float64]`; `Point` = `Point` wherever declared. Every
  instantiation is its own identity: `is_same_type::<map<string, int32>,
  map<string, boolean>>()` is false.
- Both type arguments are type operands — a concrete type, a generic
  parameter, an interface instantiation, a shape (`map<string, int32>`,
  `[T]`), or an alias (expanded first).
- With both arguments concrete the call **folds at the call site**,
  and the if's dead-arm pruning takes over dispatch; a generic
  parameter argument rides the ordinary call into the body, whose
  comparison folds at each instantiation (the body compiles per
  member).
- The raw type ids live one level down: `__builtin_typeof T` is the
  compiler's internal spelling (a `u32`), spellable only inside
  `builtin` — user code asks the question
  (`is_same_type`), it never reads the raw id. There is no
  parenthesized call form on the word: the operand is the type
  grammar itself.
- The question is **not** accepted in a module-level `const`: those
  initializers are literals only, so `const SAME: boolean =
  is_same_type::<Point, Point>();` refuses like any other non-literal
  (see [Modules and visibility](modules-and-visibility.md)).
- Value size and alignment are implementation details, not a language
  surface.
- Constructing a value *from* raw bytes is deliberately not provided:
  it could forge private fields and struct invariants.

## Value representation — slot arrays

Every struct value lives in a heap **cell**:
header + (vtable, when the type fills interface slots) + the payload.

- The payload is a **slot array: one untagged 8-byte slot per field, in
  declaration order**. Primitive fields are widened into their slot
  (sign/zero-extended; a float is stored at the canonical 64-bit
  width); composite fields are cell-handle slots.
- Visibility, generic parameters, and body methods add **nothing** — the
  payload depends only on the field list. Field access is by index;
  heap accounting charges `fields × 8` bytes.
- Buffers of primitive elements (`[float32]`, `[int32]`) stay **flat**,
  packed to the element's machine width; composite elements are one
  handle slot each — `[Point]` stores one handle per element.
- Enums are tagged cells (a tag slot plus a payload slot); dataless
  enum variants are immortal singleton cells.
- Nullable `?prim` element storage inside sequence backings is the raw
  payload plus a one-byte nil tag — no per-element cell.
- `bytes` at the engine level is a `uint8` array cell; a `string` is an
  immutable, COW-shared UTF-8 block, and a slice of it is a small view
  cell (see [String slicing and views](string-views.md)).

## Cells and vtables

```text
RutCell := Header { rc, type id } VTable* Payload
VTable := { exact type id, interface member slots }
```

- The **exact runtime type** lives in the cell (via the vtable when
  present, the header otherwise). Every cell is minted at construction
  with its vtable already attached.
- Interface member ids are assigned **globally per interface
  instantiation** at compile time (`Box<Point>` ≠ `Box<string>`); a
  type's vtable fills every slot of every interface its declaration
  names. Fill ≡ declaration: the emitted `(type × interface)` pairs
  drive the fill, so a declared pair answers even when no site ever
  boxes the value as that interface — and the compiler refuses a
  declared pair whose row is unfilled, so dispatch and the declaration
  can never disagree.
- Widening a composite to an interface `I` **reuses the same cell and
  vtable**: the interface-typed value is the handle plus the vtable
  pointer — no allocation, no copy. The vtable reserves no
  base-prefix room: there is no inheritance.
- A call through an interface object loads the receiver's member-slot
  table index and does a wasm `call_indirect` through the shared funcref
  table. Interface members dispatch through the descriptor table;
  inherent calls bind directly as ordinary wasm calls:

```text
descriptor slot 3 -> funcref table index -> call_indirect   // s.area()
call $Circle_area                                            // c.area()
```

## The type question's three homes

rut answers "what is this value's type?" in exactly three places, each
with one spelling:

- **Static** — `is_same_type::<T, U>()`: the call folds to a constant
  per instantiation, and the if's dead-arm pruning takes over
  dispatch (a closed-union generic's per-member body is the shape —
  see [builtin::ty](#builtinty-the-ungated-question) above).
- **Erased** — `opaque::downcast::<T>(o) != nil`: the box's runtime type
  is checked, and the match hands the payload back (see
  [opaque — erasure and downcast](opaque.md)).
- **Reflective** — `builtin::reflect`'s `Value::get::<T>()` answers on a
  value: a concrete `T` recovers by effective type, an interface `T`
  widens by declaration (`builtin::reflect` is a manifest-declared
  gate); this page cites it rather than spelling it.

There is no fourth spelling: the old `is` type test is gone —
`is` was an ordinary identifier from its removal on.

`opaque` interacts with exactly one of these reads: `downcast` reads
the **box's** recorded runtime type — the payload's, on a rut box — so
the recovered `?T` is the typed view of what was erased; the one
legitimate see-through.

## Boxing

Storing a value into an erasure box widens by the slot discipline: an
integer box stores the 64-bit sign/zero-extended value, a float the
64-bit width. A kind check plus
`opaque::downcast::<int64>()` / `downcast::<float64>()` / `downcast::<boolean>()` /
`downcast::<string>()` is therefore total in-branch: within the successful
branch the value's type is the exact concrete type, and everything
downstream optimizes as if the value had never been erased.
