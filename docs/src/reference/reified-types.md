# Reified types and layout

Every value's type is available at runtime as a type descriptor. Slots
are untagged 8-byte values; bytecode is typed, so hot paths carry no
tags. This page is the language-facing contract; the descriptor itself
is VM data, not a script value.

## Where reification is language-facing

| Surface | Mechanism |
|---|---|
| `typeid T == typeid U` — the static type question | the compile-time type-identity constant |
| `opaque::downcast<T>` recovery | the box's recorded runtime type (see [opaque — erasure and downcast](opaque.md)) |
| host boundary checks | every crossing is checked against the declared parameter type |
| diagnostics | stack traces and host tooling read the same descriptors |

## `typeid T`

```rut
use ink::{ Logger };

struct Point { pub x: i32; pub y: i32; }

entry fn main() {
    let log = Logger::new("t");
    let TID_POINT: u32 = typeid Point;
    log.info(f"{TID_POINT} eq={typeid Point == TID_POINT}");
}
```

```text
30 eq=true
```

- `typeid T -> u32` — the identity of the **instantiated** type:
  unique per VM run, stable across modules, comparable only.
  `[f32]` ≠ `[f64]`; `Point` = `Point` wherever declared.
- `T` is a type operand — a concrete type, a generic parameter, an
  interface instantiation, a shape (`map<str, i32>`, `[T]`), or an
  alias (expanded first). There is no parenthesized call form: the
  operand is the type grammar itself. Every instantiation is its own
  identity: `typeid map<str, i32>` ≠ `typeid map<str, bool>`.
- It is a **compile-time constant** — folded from the type table at
  compile time, never executed; inside a generic body it folds at each
  instantiation (`T = i32` folds to i32's id) — but it is **not
  accepted in a module-level `const`**: those initializers are literals
  only, so `const TID: u32 = typeid Point;` refuses like any other
  non-literal (see [Modules and visibility](modules-and-visibility.md)).
- The static type question is a `typeid` comparison: `typeid T ==
  typeid U` folds to a constant per instantiation, and the if's
  dead-arm pruning takes over dispatch.
- `typeof e` is the type-position twin: spelled where a type is
  written, it names the operand expression's own type — checked, but
  never run.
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
- Buffers of primitive elements (`[f32]`, `[i32]`) stay **flat**,
  packed to the element's machine width; composite elements are one
  handle slot each — `[Point]` stores one handle per element.
- Enums are tagged cells (a tag slot plus a payload slot); dataless
  enum variants are immortal singleton cells.
- Nullable `?prim` element storage inside sequence backings is the raw
  payload plus a one-byte nil tag — no per-element cell.
- `bytes` at the engine level is a `u8` array cell; a `str` is an
  immutable, COW-shared UTF-8 block, and a slice of it is a small view
  cell (see [String slicing and views](string-views.md)).

## Cells and vtables

```text
RutCell := Header { rc, type id } VTable* Payload
VTable := { exact type id, dispose trampoline, interface member slots }
```

- The **exact runtime type** lives in the cell (via the vtable when
  present, the header otherwise). Every cell is minted at construction
  with its vtable already attached.
- Interface member ids are assigned **globally per interface
  instantiation** at compile time (`Box<Point>` ≠ `Box<str>`); a
  type's vtable fills every slot of every interface its declaration
  names. Fill ≡ declaration: the emitted `(type × interface)` pairs
  drive the fill, so a declared pair answers even when no site ever
  boxes the value as that interface — and the linker refuses a
  declared pair whose row is unfilled, so dispatch and the declaration
  can never disagree.
- Widening a composite to an interface `I` **reuses the same cell and
  vtable**: the interface-typed value is the handle plus the vtable
  pointer — no allocation, no copy. The vtable reserves no
  base-prefix room: there is no inheritance.
- A call through an interface object is two loads and an indirect jump
  (the receiver's vtable, the member slot). Interface members never
  devirtualize; inherent calls bind directly:

```text
Op::CallI { recv, slot: 3, args }   // s.area() — itable slot 3
Op::Call     { func: "Circle$area", recv, args }   // c.area() — inherent
```

## The type question's three homes

rut answers "what is this value's type?" in exactly three places, each
with one spelling:

- **Static** — `typeid T == typeid U`: the comparison folds to a
  constant per instantiation, and the if's dead-arm pruning takes over
  dispatch (a closed-union generic's per-member body is the shape —
  see the `typeid T` section above).
- **Erased** — `opaque::downcast<T>(o) != nil`: the box's runtime type
  is checked, and the match hands the payload back (see
  [opaque — erasure and downcast](opaque.md)).
- **Reflective** — the dynamic probe on an interface-sealed value
  (does the sealed value's concrete type declare this interface?) is
  the reflection plan's `get_implements<T>` door, not a language
  keyword; this page cites it rather than spelling it.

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
`opaque::downcast<i64>()` / `downcast<f64>()` / `downcast<bool>()` /
`downcast<str>()` is therefore total in-branch: within the successful
branch the value's type is the exact concrete type, and everything
downstream optimizes as if the value had never been erased.
