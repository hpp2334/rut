# Reified types and layouts

Types in rut are not a compile-time fiction. Every value's exact type is
available at runtime — generics included: a `Cache<int32>` and a
`Cache<string>` are *different types* to the runtime, with distinct identities
and distinct method sets. This chapter explains where that reified
reality lives, what it is used for, and how values are actually laid
out.

## The mental model

The guest module carries a **static type-descriptor table** (`rut-abi::
static_data`): one descriptor per instantiated type — its kind, its field
list, its interface-member fills, its reference-field mask, and its
release thunk index (the descriptor is 60 bytes, release at offset 56,
with no disposal slot). Every heap cell's header names one descriptor. A
value never "forgets" its type, because its type is one descriptor read
away.

Types themselves are not first-struct script values — you cannot put a
type in a variable or write a function over types. What you get is the
language-facing *surfaces* of reification:

- **`is_same_type::<T, U>()`** — the static type question, folded at
  compile time (the identity of the instantiated type; every
  instantiation is its own).
- **Checked erasure** — `opaque::downcast::<T>(o)` reads the box's runtime
  type and recovers the payload, or `nil` on a mismatch.
- **Host-boundary checks** — host rows declare parameter/return shapes
  once; every crossing decodes and validates against them.
- **Debugging and traces** — error messages, backtraces, and debugger
  output name real runtime types.

## Why reification is load-bearing

The reason rut can check everything cheaply is that the runtime type is
always reachable:

1. **The host boundary needs no coercion code.** A host row declares
   `(opaque, string, string) -> nil` once; the provider driver validates the
   packed args packet's shapes at the crossing. There is no bridge-side
   "re-parse-and-pray" layer, because a wrong-shaped call fails loudly
   at the boundary.
2. **Erasure is checked, not blind.** `opaque(v)` stamps the box;
   `opaque::downcast::<T>` consults the stamp. A box is an `opaque`,
   always — the only way back to the payload is the checked recovery.
   Erasure without reification would be `any`; with reification it is a
   sealed box.
3. **Two distinct instantiations are distinct types.** `[float32]` and
   `[float64]` are different types everywhere — in the type table, in method
   resolution, at the host boundary. Nothing about a generic's type
   argument is erased.

## Cells: untagged payload slots

The runtime heap is in the guest's shared linear memory. A heap cell has
a header (refcount + descriptor reference) followed by payload slots.
The generated wasm code is statically typed, so field access is a known
slot offset with no runtime tag:

- **Primitive fields** occupy one untagged 8-byte slot, widened
  (sign/zero-extended; floats canonical 64-bit width).
- **Composite fields** hold a cell handle (a `u32` index into the runtime
  heap).
- **Primitive-element buffers** (`[float32]`, `[int32]`) are flat packed runs
  at machine width; composite-element buffers (`[Point]`) hold one handle
  per element; `[?prim]` stores the raw payload plus a one-byte nil tag.

The tagged world — `HostValue`, packets, `HostOpaque`, and the shared
`RutStringHandle`/`RutBytesHandle`/`RutArrayHandle`/`RutMapHandle` handles —
exists only at the host boundary and in the provider/tooling codecs,
where Rust receives checked values.

## Record layout: one slot per field

Every struct value lives in a cell: a header plus the payload — **one
untagged slot per field, in declaration order**.

- Visibility, generic parameters, and body methods add *nothing* — the
  payload depends only on the field list.
- Field access is by index; there are no hidden members and no
  inheritance, so there is no base-class prefix and nothing to walk.
- Arrays of primitives (`[float32]`) keep their elements **flat and
  packed** at machine width — the one place values live inline. The
  array grows in place; its length is runtime state.

Consequences:

- `size_of`/`align_of` do not exist, deliberately. Layout is an
  implementation detail, not an API — rut has no C-ABI record surface
  for hosts to mirror. Hosts see records only through the checked
  boundary or the JSON-shaped codec.
- Widening a value to an interface type allocates nothing: the
  interface-typed value *is* the same cell, and its descriptor is already
  there.

## Interface dispatch: descriptor member slots

A type's descriptor for each interface instantiation it declares names
one entry per interface member of that interface (keyed by the global
`(interface instantiation, member)` slot). The fill is declaration-driven:
each declared `(type × interface)` pair fills its row, and the compiler
refuses a declared pair whose row is unfilled.

A call through an interface object is a table-index load plus a wasm
`call_indirect` through the shared funcref table:

```text
d.draw(g)          ; d: Drawable, draw has global slot 3
  obj  <- d.handle
  fn   <- descriptor.member_slot(3)   ; a funcref-table index
  call_indirect fn(d, g)
```

An inherent method call — `c.area()` on a concrete `c` — compiles to a
direct wasm call with no table involved. The dispatch rules that choose
between the two are the subject of the next chapter,
[interfaces and dispatch](interfaces-and-dispatch.md).

## Type questions, lowered

Every type question is a small, pure read, and each has its one home:

- **Static** (`is_same_type::<T, U>()`): the call folds to a constant —
  the compare is compile-time, and an if's dead arm prunes.
- **Erased** (`opaque::downcast::<T>(o)`): the descriptor compare, followed
  by the guarded payload extract.
- **Reflective** (`builtin::reflect`): the runtime descriptor/static-data
  walker answers kind/name/field/method queries.

There is no runtime layout introspection beyond that — the descriptors
serve the runtime, the checks, and tooling, not userland metaprogramming.

## What this buys you

- Type errors are **runtime facts, not conventions**: a host call, a
  downcast, or an erased recovery is checked against the same table the
  dispatch uses.
- **One runtime truth per value** — the descriptor that answers dispatch
  is the same table the recovery reads.
- The statically typed generated code keeps arithmetic and field traffic
  at raw slot speed while reification costs only what the program's
  dynamic features actually use.
