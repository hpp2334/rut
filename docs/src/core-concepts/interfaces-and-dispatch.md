# Interfaces and dispatch

An interface in rut is a **declared capability**: a list of method
signatures that a type adopts by *naming the interface on its own
head* — `struct Point implement Shape { .. }`. The declaration is proved
once, at the type, and every boundary reads it: there is no
re-discovery of a member set at a call site. The body still carries the
members; the clause names the contracts.

## The philosophy

Every polymorphism mechanism in rut answers to one table of equations;
they are worth internalizing before any syntax:

- **inherent = contract** — a type's own body is its member contract:
  the members it actually declares, visible to whoever can name the
  type.
- **interface = declared capability** — a type opts in by naming the
  interface on its head; the clause is a declaration, not a second
  member home.
- **wrapper = manufacture** — a one-field wrapper struct manufactures
  a member home for a type that cannot carry one (a primitive, a
  composite); the call site spells the manufacture through the
  wrapper's own constructor method (`JsonI64::new(..)`), every time.
- **marker = designation** — the one bracket marker, `[disposal]`, is
  an engine hook (the cell-death call), not polymorphism; no marker
  arms a call form (v31 retired `[constructor]`/`[iterable]`). An empty
  interface is the other kind of marker: a type designates itself by
  naming it.
- **engine type = engine value** — `Future<T>` is the engine's own
  type kind in `builtin`: no source field, no source constructor, and
  the engine mints every cell, so no user
  spelling can become one.

And the corollaries that keep the model honest:

- **Scope changes spelling, never meaning.** What a module imports
  changes which names resolve, never what a type implements.
- **One job per mechanism.** The declared pair admits; the itable
  dispatches; the marker designates. No mechanism does two jobs.
- **No mechanism may make a type's capability depend on imports.** A
  type's members and its `implement` list are where the type is declared;
  no `use` anywhere can add or remove them.
- **Wrappers are explicit manufacture at the call site.** A primitive
  crosses into polymorphism inside a spelled wrapper construction —
  never auto-inserted.
- **Conformance is declaration reading, never resolution search.** The
  compiler proves the head's clause once; boundaries and generic
  bounds read the declaration. It never scans the program for "who
  might implement this".

## The shape of an interface

```rut
import { Logger } from "ink";

export interface Area {
    function area(self) -> f64;
}

struct Point implement Area {
    x: f64;
    y: f64;

    public function area(self) -> f64 { return self.x * self.y; }
}

offer function main() {
    let log = Logger::new("areas");
    let p = Point { x: 3, y: 4 };
    log.info(f"area = {p.area()}");     // a concrete receiver: static
}
```

```text
area = 12
```

- **Signatures only, no bodies.** An interface declares members — no
  fields, no properties, and no default implementations, ever. One
  member kind means one dispatch candidate per call; a default body
  would be a second candidate with a resolution law of its own.
- **`Self` and generics are legal** in signatures; interface generic
  parameters take no bounds. Each type-argument list gives the
  interface its own member set.
- **No member dial on interface members — no `public`, no `export` — and no `requires` on the interface, no
  embedding.** A flat member set; compose by declaring the members.
- **One member home.** A `struct` or `struct` declares its members in
  its own body — fields first, then methods — and names the contracts
  it implements on its head (`struct Point implement Area { .. }`). The
  clause declares conformance; the body supplies the members.

An enum is variants only; its helpers are free functions.

## Interface-typed values

An interface name in type position is the bare name — there is no
object-type keyword:

```rut
import { Logger } from "ink";

export interface Area {
    function area(self) -> f64;
}

struct Circle implement Area {
    r: f64;

    public function area(self) -> f64 { return 3.14159265358979 * self.r * self.r; }
}

struct UnitSquare implement Area {
    side: f64;

    public function area(self) -> f64 { return self.side * self.side; }
}

struct Canvas {
    log: Logger;

    public function render(self, a: f64) { self.log.info(f"blitted a shape of area {a}"); }
}

function blit(g: Canvas, s: Area) { g.render(s.area()); }   // a parameter over any Area

offer function main() {
    let log = Logger::new("shapes");
    let g = Canvas { log: log };
    let mixed: [Area] = [];   // heterogeneous storage
    mixed.push(Circle { r: 1.0 });
    mixed.push(UnitSquare { side: 2.0 });
    for (let s of mixed) { blit(g, s); }
}
```

```text
blitted a shape of area 3.14159265358979
blitted a shape of area 4
```

An interface-typed value is a reference to a real cell that still
carries its exact struct. Passing a concrete value at an
interface-typed position is implicit on assignment, argument passing,
and returns, allocates nothing, and is gated by exactly one question:
does the value's declaration name this interface instantiation? There
is no top interface to widen to, and intersection types (`A & B`) are
ruled out by design — when you need both capabilities, declare an
interface that spells both member sets.

## Dispatch: the two-rule law

Every method call compiles under one of exactly two rules, fixed at
compile time as a property of the *call site*:

1. **Static** — the call site names exactly one concrete type. The
   call binds directly to that type's member, no table involved:
   - a concrete receiver (`c.area()` on `c: Circle`);
   - an interface-typed local whose single concrete origin the
     compiler tracked (`let s: Area = Point { .. }; s.area()`);
   - an interface-typed *parameter* — the function specializes per
     concrete argument at monomorphization, so an interface parameter
     is effectively an implicit generic bound;
   - inside monomorphized generics.
2. **Itable** — the receiver is interface-typed with multiple possible
   concrete origins; the call consults the value's itable — the
   per-(concrete type × interface) method table:
   - elements of a heterogeneous container (`[Area]`);
   - interface-typed field and element loads (the cell may hold any
     implementer);
   - branch-merged bindings (`if` arms carrying different concretes
     into one interface-typed variable).

The itable rows are synthesized from the declarations — every declared
`(type × interface)` pair fills its row, whether or not a site ever
boxes the value as that interface. The origin
analysis is conservative: any merge, indirection, or cross-function
flow counts as multiple. Mis-analysis cannot produce wrong code — an
uncertain origin costs one itable hop, never a wrong static bind.

## Type questions

The static identity question is `core::ty::is_same_type`'s —
`is_same_type<Circle, Square>()` folds to a constant, spelled on
types. What interfaces add is the erased side: an interface-typed value carries a real cell
that still names its exact struct, and the erasure lane
(`opaque::downcast<T>`) is the one recovery that reads it.

Interface-typed values cannot be downcast to a concrete type at all —
if you need `Circle`-specific behavior behind an `Area`, put that
member on the interface. The one recovery path for erased values is
the explicit `opaque` box (see the reference on
[`opaque`](../reference/opaque.md)).

## Visibility: the import-both gate

Spelling an interface's name requires the import: a type annotation, a
generic bound — every naming position resolves only what the
file imported (the diagnostic names the missing name).
Calls need less: a concrete receiver binds the type's own inherent
member, and an interface-typed value dispatches through the
descriptor its signature carried — the value's proof travels with
it, so the call site need not re-import the interface to call one
member. The gate is diagnostic-level: it governs which names a
module may spell, never what a type can do (scope changes spelling,
never meaning).

## Iteration: sequences, then members

`for..of` takes a **sequence** only — `[T]`, `map<K, V>` (the entry
pair), `str`, `bytes` — and those four loops are fused. Anything else
refuses; a user type drives its own walk through a member it exposes:

```rut
import { Logger } from "ink";

struct CountUp {
    n: i32;

    public function iterate(self, emit: function(i32) -> bool) {
        for (let i = 1; i <= self.n; i += 1) {
            if (!emit(i)) { return; }
        }
    }
}

offer function main() {
    let log = Logger::new("iter");
    let ups = CountUp { n: 3 };
    ups.iterate(function(v: i32) -> bool {
        log.info(f"tick {v}");
        return true;
    });
    log.info("done");
}
```

```text
tick 1
tick 2
tick 3
done
```

The closure is an ordinary closure — the capture law covers it like
every other: scalars copy, ref-headed bindings share their slot (see
[functions, closures, and generics](../reference/functions-closures-generics.md)).
The `flow` package's `Flow<E>` packages the shape with the adapters chained on —
`pipe.filter(..).for_each(..)`,
`ArrFlow::from_flow(pipe).collected()` — see
[builtin and the packages](../reference/packages.md).

## Engine contracts are not interfaces

The engine's own contracts stand alone — no polymorphism machinery,
no member-set checks: the one bracket marker `[disposal]` designates a
body method (one per struct, the signature checked against the
contract — dispatched through a designated slot, never an itable
lookup), and the async protocol
lives on the engine's own type in `builtin`, `Future<T>` — one cell
the engine mints (`Op::MakeFuture` in the body that spells the async
block — a spelled `async { }` or an `async function`'s desugared body —
and the launcher natives) and `Op::Await` consumes. Its source declares no field and no
constructor, so a user type cannot BE one. See
[the async model](async-model.md),
[interfaces](../reference/interfaces.md),
and [the Rc heap](../reference/rc-heap.md).

## Equality is not an interface

`==` is built-in and cannot be opted into or out of: primitives compare
by value, `str`/`bytes` by content, everything else — records included
— by cell identity, and an optional `?T` is exactly `T | nil`. The
field-wise contract is an interface-shaped story of your own — a member
you spell, or the map packages' own key rules. See
[everything is a value](everything-is-a-value.md).

## What this buys you

- **Declared conformance keeps the surface small**: one mechanism (the
  head's `implement` list), one proving moment (the declaration), no registry
  to reason about — a type's capability is readable off its own head.
- **The two-rule law** makes dispatch predictable: you can tell, per
  call site, whether you are paying a hop.
- **Declaration reading** keeps costs local: the contract is proved
  once at the type, the itable row is filled at the boundary, and
  nothing anywhere else in the program can change either.
