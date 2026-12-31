# Type aliases and union bounds

`type X = A;` — the transparent alias. `type X = A | B;` — the
bound-only union. `function f<T requires A | B>(..)` — the inline
admission-only bound. All three are compile-time gates: no IR, no
runtime representation.

## Type aliases

```text
typealias := 'export'? '(' 'pkg' ')'? 'type' Ident '=' Type ';'
```

```rut
import { Logger } from "ink";

type Meters = int64;
type Km = Meters;             // chains expand: Km is Meters is int64
type Row = [int32];

const trip: Km = 1500;          // Km is Meters is int64 — all one type

offer function main() {
    let log = Logger::new("t");
    let plain: Meters = trip;     // no conversion: the alias IS the target
    log.info(f"{trip} {plain}");
}
```

```text
1500 1500
```

- **Transparency by construction**: `X` resolves to the target's type
  identity everywhere — params, fields, returns, lets, bounds. A value
  of the alias and a value of the target are the same type; there is no
  conversion and no wrapper.
- Chains expand through resolution; `type A = B; type B = A;` is a
  "recursive type alias" error. Forward references are legal.
- The alias **target validates at declaration**: `type Foo = NotAType;`
  is an error whether or not `Foo` is used.
- **Non-generic**: the head admits no members. `type Box2<T> = Box<T>;`
  is not expressible — a generic alias would be a type constructor, not
  a transparent name.
- **One name = one type**: an alias may not share its name with any
  other module-scope binding of the same file — alias, enum, struct,
  struct, interface, function, module `const`, or import leaf (the
  one-name law). The check is symmetric: the second spelling errors,
  whichever order they spell, citing the first's kind.
- Visibility: `export` / `export(pkg)` parse on
  `type` (see [Modules and visibility](modules-and-visibility.md)).
  Like every name, the alias is usable in a consumer only when the
  consumer's `import` names it.

## Union aliases — bound-only

```text
unionalias := typealias   // with Type spelled `A | B`
bound      := Type ('|' Type)*
```

```rut
type Num = int32 | string;    // legal — here and in requires bounds ONLY
```

- The union exists only in the type **grammar**; the compiler never
  interns a union runtime kind. There is no runtime union value, no
  subtyping, and no type-question/`when` support over unions (heterogeneous
  data goes through interfaces — see
  [Interfaces and dispatch](interfaces.md) — or
  enums, see [Enums](enums.md)).
- **Value positions reject unions**: a union (or a union-alias name) in
  a param/field/return/let position is diagnosed as *bound-only*.
- `|` continues a completed type as a union only where unions are legal
  — the alias target and `requires` bounds — so `x as uint32 | y` keeps
  spelling the binary operator.
- Union aliases are **module-local**: never exported; a cross-module
  use fails as an unknown type.

## Inline `requires` — the admission-only bound

```text
gparam := Ident ('requires' bound)?
```

```rut
import { Logger } from "ink";

interface Labeled { function label(self) -> string; }
struct Ridge implement Labeled { depth: int32;
 public function label(self) -> string { return "ridge"; } }
struct Trench { depth: int32;
 public function label(self) -> string { return "trench"; } }


function name<T requires Labeled>(x: T) -> string {
    let w: Labeled = x;      // the widening compiles BECAUSE the bound holds
    return w.label();
}

function kind<T requires Ridge | Trench>(x: T) -> string { return "geo"; }

offer function main() {
    let log = Logger::new("t");
    let v = name(Ridge { depth: 3 }); let v2 = kind(Trench { depth: 1 }); log.info(f"{v} {v2}");
}
```

```text
ridge geo
```

- Members may be concrete type names (satisfied by exact type identity
  at instantiation), aliases (expanded before detection), or a **type
  union** of those. **Type names only in a union**: an interface member
  inside a union spelling parses but diagnoses at admission — an
  interface bound must stand alone.
- **Enforcement at every substitution-completing site**: free-function calls,
  direct and instance method instantiation, and method enqueue. A
  failing union instantiation diagnoses with the bound spelled out:
  "`boolean` does not satisfy `T` requires `int32 | string` — no matching type
  in the bound". A single interface bound fails at the declaration:
  "`X` does not implement `Labeled`".
- **Interface-typed values satisfy nothing**: instantiating `T` at an
  interface type fails any bound — only a concrete type whose head
  names the interface admits.
- **Bounds may reference the item's other generics**:
  `function hold<T, U requires [T]>(x: U)` — members resolve under the
  call-site substitution.
- **Admission-only — except the union's whole-bound contract.** A
  non-union bound grants NO method calls on bare `T`; what it proves is
  the widening into a bound-member-typed slot. A **union bound**
  carries the whole-bound method contract: a method call on a
  union-bounded value is checked against the WHOLE bound — every member
  must provide the method through its own body — even when the
  offending member is never instantiated. Dispatch is untouched: each
  instantiation still binds the concrete member's own body.
- **Provenance** — a value is known to carry a union-bounded type when
  it is: a generic parameter, a `let` whose annotation spells the
  generic, a copy of either, or a direct `self.f` field whose declared
  type spells the generic. Provenance rides inlining and is cleared
  when the name rebinds. Documented holes (the gate under-fires, never
  over-fires): closure bodies compile with fresh provenance;
  destructuring carries none; a shadowing rebind resets it.
- **Struct generics take bounds; struct/interface/surface generics do not**:

  ```rut
  export struct Slot<K requires int8 | int16 | int32 | int64 | uint8 | uint16 | uint32 | uint64> { .. }
  ```

  The bound records on the struct descriptor and admits every
  instantiation: a type outside the set fails **at the instantiation
  site**. Inside the struct's method bodies the union contract applies
  through the struct's own `requires`.

See also [Functions, closures, and generics](functions-closures-generics.md)
for the bound grammar in context.
