# Interfaces and dispatch

An interface in rut is a **declared capability**: a list of method
signatures that a type adopts by *naming the interface on its own
head* — `struct Point impl Shape { .. }`. The declaration is proved
once, at the type, and every boundary reads it: there is no
re-discovery of a member set at a use site. The body still carries the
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
- **newtype = manufacture** — a wrapper struct manufactures a member
  home for a type that cannot carry one (a primitive, a composite);
  the call site spells the manufacture, every time.
- **marker = designation** — the bracket markers (`[disposal]`,
  `[iterable]`, `[constructor]`) are designated surfaces, not
  polymorphism (`[disposal]` and `[iterable]` are engine hooks;
  `[constructor]` binds the user's `Type(..)` call form). An empty
  interface is the other kind of marker: a type designates itself by
  naming it.
- **closed struct = engine value** — `Future<T>` and `RunContext` are
  closed source structs in `core`: engine-minted, with private fields
  and constructors, so no user spelling can become one.

And the corollaries that keep the model honest:

- **Scope changes spelling, never meaning.** What a module imports
  changes which names resolve, never what a type implements.
- **One job per mechanism.** The declared pair admits; the itable
  dispatches; the marker designates. No mechanism does two jobs.
- **No mechanism may make a type's capability depend on imports.** A
  type's members and its `impl` list are where the type is declared;
  no `use` anywhere can add or remove them.
- **Wrappers are explicit manufacture at the call site.** A primitive
  crosses into polymorphism inside a spelled wrapper construction —
  never auto-inserted.
- **Conformance is declaration reading, never resolution search.** The
  compiler proves the head's clause once; boundaries, generic bounds,
  and `is` read the declaration. It never scans the program for "who
  might implement this".

## The shape of an interface

```rut
use ink::{ Logger };

pub interface Area {
    fn area(self) -> f64;
}

struct Point impl Area {
    x: f64;
    y: f64;

    pub fn area(self) -> f64 { return self.x * self.y; }
}

entry fn main() {
    let log = Logger("areas");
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
- **No `pub` on members, no `requires` on the interface, no
  embedding.** A flat member set; compose by declaring the members.
- **One member home.** A `struct` or `struct` declares its members in
  its own body — fields first, then methods — and names the contracts
  it implements on its head (`struct Point impl Area { .. }`). The
  clause declares conformance; the body supplies the members.

An enum is variants only; its helpers are free functions. A newtype
struct's optional body declares methods only (the wrapped position is
its sole field).

## Interface-typed values

An interface name in type position is the bare name — there is no
object-type keyword:

```rut
use ink::{ Logger };

pub interface Area {
    fn area(self) -> f64;
}

struct Circle impl Area {
    r: f64;

    pub fn area(self) -> f64 { return 3.14159265358979 * self.r * self.r; }
}

struct UnitSquare impl Area {
    side: f64;

    pub fn area(self) -> f64 { return self.side * self.side; }
}

struct Canvas {
    log: Logger;

    pub fn render(self, a: f64) { self.log.info(f"blitted a shape of area {a}"); }
}

fn blit(g: Canvas, s: Area) { g.render(s.area()); }   // a parameter over any Area

entry fn main() {
    let log = Logger("shapes");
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

The itable rows are synthesized at the boxing sites — the boundaries
where the declaration admitted the value. The origin
analysis is conservative: any merge, indirection, or cross-function
flow counts as multiple. Mis-analysis cannot produce wrong code — an
uncertain origin costs one itable hop, never a wrong static bind. And
the same declaration table answers `is` probes: one runtime truth per
value.

## Type tests

`expr is Type` yields a `bool` and is total — it never traps. Two
probes, one keyword:

- **Concrete RHS**: is the value's exact type `T`? (No inheritance — a
  single id compare.)
- **Interface RHS**: does the value's concrete type's declaration name
  the interface — is the pair in the linked `type_impls` table? A
  declared-capability probe, usable on any value (`k is Encodable`).

`is` has no flow-sensitive effects: a true probe does not narrow `x`.
On an exact receiver whose declaration this unit can see, the declared
pair answers at compile time and the probe folds to a constant. A used
type's declaration is not visible here, so its row defers to the linked
runtime table instead of folding.
Interface-typed values cannot be downcast to a concrete type at all —
if you need `Circle`-specific behavior behind an `Area`, put that
member on the interface. The one recovery path for erased values is
the explicit `opaque` box (see the reference on
[`opaque`](../reference/opaque.md)).

## Visibility: the use-both gate

Spelling an interface's name requires the `use`: a type annotation, a
generic bound, an `is` test — every naming position resolves only
what the module imported (the diagnostic names the missing head).
Calls need less: a concrete receiver binds the type's own inherent
member, and an interface-typed value dispatches through the
descriptor its signature carried — the value's proof travels with
it, so the call site need not re-import the interface to call one
member. The gate is diagnostic-level: it governs which names a
module may spell, never what a type can do (scope changes spelling,
never meaning).

## The iteration protocol

A type is iterable when its body marks a member `[iterable]`
(the bracket marker — the contract's shape is `fn <free>(self,
emit: fn(E) -> bool)`, the element falling out of the marked member's
own signature):

```rut
use ink::{ Logger };

struct CountUp {
    n: i32;

    [iterable] pub fn iterate(self, emit: fn(i32) -> bool) {
        for (let i = 1; i <= self.n; i += 1) {
            if (!emit(i)) { return; }
        }
    }
}

entry fn main() {
    let log = Logger("iter");
    for (let v of CountUp { n: 3 }) {
        log.info(f"tick {v}");
    }
    log.info("done");
}
```

```text
tick 1
tick 2
tick 3
done
```

`for (let v of it) { body }` desugars to `it.<member>(emit)` with a
synthetic closure: the body runs, then `emit` returns `true`; `break`
returns `false`. The loop variable is ONE variable reassigned per
iteration — the same law the fused index loops follow (the capture
law treats the two forms identically; see
[functions, closures, and generics](../reference/functions-closures-generics.md)).
The built-in sequences (`[T]`, `str`, `bytes`) keep fused index loops
instead; they never pay a per-element call.

## Engine contracts are not interfaces

The engine's own contracts stand alone — no polymorphism machinery,
no member-set checks: the bracket markers `[disposal]`, `[iterable]`,
and `[constructor]` designate body methods (one per contract
per struct, the signature checked against the contract — `[disposal]`
and `[iterable]` dispatched through a designated slot, never an
itable lookup; `[constructor]` bound at the call form `Type(..)`,
byte-identical to the member call), and the async protocol
lives on two closed source structs in `core`, `Future<T>` and
`RunContext`. Module locality IS the wall: their private fields and
constructors live in `core`, so a user type cannot BE one — the
compiler is core's implementer, and it alone mints the frame-bearing
future and the cx. See
[the async model](async-model.md),
[interfaces](../reference/interfaces.md),
and [the Rc heap](../reference/rc-heap.md).

## Equality is not an interface

`==` is built-in and cannot be opted into or out of: primitives compare
by value, `str`/`bytes` by content, everything else by cell identity.
Field-wise comparison is a loop you write, or the map packages' own key
rules. See [everything is a value](everything-is-a-value.md).

## What this buys you

- **Declared conformance keeps the surface small**: one mechanism (the
  head's `impl` list), one proving moment (the declaration), no registry
  to reason about — a type's capability is readable off its own head.
- **The two-rule law** makes dispatch predictable: you can tell, per
  call site, whether you are paying a hop.
- **Declaration reading** keeps costs local: the contract is proved
  once at the type, the itable row is filled at the boundary, and
  nothing anywhere else in the program can change either.
