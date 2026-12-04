# Interfaces and dispatch

An `interface` is a member set: signatures only, no bodies. A type
satisfies an interface by **having the members** — satisfaction is
**structural**, checked once at the positions that need it. There is
nothing to register, nothing to declare, and no second member home: a
type declares its member set in its own body, and `impl` is an ordinary
identifier, not a grammar word. Dispatch follows two positive rules,
fixed at compile time per call site.

## Interfaces

```rut
pub interface Shape {
    fn area(self) -> f64;         // bodiless signatures; async legal
}

pub interface Decoder<E> {
    fn decode(r: JsonReader) -> (Self, ?E);   // Self + generics legal
}
```

- **Signatures only, no bodies.** No fields, no properties, and **no
  default implementations, ever** — one member kind, one dispatch
  candidate per call. Anything that reads like a property is a method.
- **`Self` and generics are legal.** `Self` in a member's signatures
  accepts the satisfying concrete type (`-> Self` returns,
  `(?Self, ?E)` decodes into it); a generic interface gives each
  type-argument list its own member set (`Decoder<E>` ≠
  `Decoder<F>`). Interface generic parameters take **no bounds** — an
  interface is a flat requirement, not a constraint stack.
- Members carry **no `pub`** — they are as visible as the interface.
- **No `requires` list on the interface.** Bound-taking code spells
  `T requires Shape` at the use site; the interface itself stays a
  bare member set.
- **No embedding.** Interfaces are flat member sets — an interface
  cannot embed another. Compose by declaring the members: an interface
  that needs two capabilities spells both member sets.
- **No object-type keyword anywhere**: an interface name in *type
  position* is the bare name — `s: Shape`, `[Shape]`, generic
  arguments included.
- **No top interface.** The erased-storage type is the concrete
  primitive `opaque` (see [opaque — erasure and downcast](opaque.md)),
  reached by an explicit call, never by widening.
- **Intersection types (`A & B`) are never supported** — not deferred:
  heterogeneous needs compose an interface that declares both member
  sets.
- Interfaces may be declared in `.d.rut` declaration files —
  signatures-only fits the declaration surface; core carries none
  (the engine's contracts are the bracket
  markers and the classes below).

## Satisfaction — the member-set law

Satisfaction is **structural**: a type satisfies `I` exactly when its
**public inherent members** cover `I`'s member set. Any `pub` form
counts — a class method, a struct's body method, a newtype wrapper's
member. Checking, never searching: there is no registry, no
registration, and no interface-side body to write on the type.

- **The check runs at the boundary** — exactly the positions where a
  value of some type `T` is used *as* the interface:
  - **interface-typed parameters** — `dump(p)` against
    `fn dump(x: Serializable)` checks `Point`'s member set once;
  - **typed lets and assignments** — `let s: Shape = Point { .. };`
    is a satisfaction assertion;
  - **returns** — a function whose return type is the interface
    checks each returned concrete;
  - **boxing sites** — pushing into a `[Shape]` checks before the
    box is built.
  Everywhere else the compiler never asks the question.
- **Members must be the type's own.** The member set is the public
  *inherent* surface — the members the type declares in its own body.
  A third party cannot add a member; a used type's members live where
  the type was declared.
- **Signatures must match**: receiver presence (`self` vs none),
  parameter types, return type, and `async` spelling — exactly,
  wherever both sides are locally visible. `Self` in the interface's
  signatures accepts the satisfying concrete type.
- **Failure names all three**: passing a `Point` without `area` to a
  `Shape` parameter diagnoses
  "`Point` does not satisfy `Shape`: no member `area`".
- **Who can never satisfy**: primitives, the composites (`[T]`,
  tuples), and `?T` have no inherent members,
  so no member set — they satisfy nothing. Core's classes are ordinary
  classes: their public members count like any type's (their private
  fields and constructors only keep outsiders from minting one). The
  route in for the rest is the **wrapper** (below).
- **The empty member set is vacuously true**: an interface with no
  members is satisfied by every type — there is no marker idiom. If a
  declaration needs to mean something, it spells a member.
- **Shape-equal is satisfied.** Two types whose public members have
  the same shapes both satisfy — including types whose author never
  thought of the interface. Accidental satisfaction is real and
  accepted: the mitigation is convention (distinct member shapes,
  spelled receivers), not machinery. No registration exists that
  could gate it.

## The type body — the one member home

A `struct` or `class` declares its members in its own body: fields
first, then methods. There is no `impl` form — the word is an ordinary
identifier, not a grammar word. The body's shape:

| | a struct / class body |
|---|---|
| Lives in | `.rut`; a `.d.rut` struct body carries signatures only (classes are source) |
| Declares | fields first, then methods — a field after a method diagnoses |
| Newtype body | methods only (the wrapped position is the sole field); a bare `class X(T);` stays legal |
| Methods' `pub(..)` | the ordinary visibility dial; struct fields stay all-public |
| `async` methods | legal |
| no-`self` methods | legal (class methods) |
| empty body | legal |

```rut
pub interface Serializable {
    fn encode(self, w: JsonWriter) -> nil;
}

class Point impl Serializable {
    x: i32;
    y: i32;

    pub fn encode(self, w: JsonWriter) -> nil {
        w.key("x"); w.number(f"{self.x}");
        w.key("y"); w.number(f"{self.y}");
    }
}

```

- The old orphan rule and per-pair link law are **gone** —
  there is nothing to register, so there is nothing to duplicate and
  no placement rule beyond the type's own body.
- **Generic binders ride the type head** — `class Box<T> { .. }`;
  the body's methods see the head's binders, and `requires` bounds sit
  there too (`struct Box<K requires Hash> { .. }`). A bare parameter
  name in the body is a use that must resolve against the head.
- **`Self` in a body method** names the type in its own substitution:
  `-> Self` returns, `Self { .. }` constructs.
- A type body may not carry an interface's name anywhere — there is no
  `for` clause to spell.

## The wrapper route — manufacturing a member set

Primitives and composites can never satisfy (no inherent members, no
way to add one — a primitive has no body to declare them in). The
route in is a **newtype class**: a one-field wrapper whose optional
body declares the members, manufactured **explicitly at every call
site**:

```rut
pub interface Encodable {
    fn encode(self) -> str;
}

class JsonI64(i64) impl Encodable {
    pub fn encode(self) -> str { return str(self.inner); }
}

fn dump(x: Encodable) -> str { return x.encode(); }

entry fn main() {
    let s: str = dump(JsonI64(64));   // spelled manufacture
}
```

- `dump(JsonI64(64))` — ✓ spelled, sound, per-call. The standard
  library's json package spells exactly this shape for real
  (`encode_json(JsonI64(64))` — see
  [core and the swappable packages](stdlib.md)).
- `dump(64)` — ✗ **forever**. No auto-insertion exists at any layer:
  the constructor call IS the manufacture, and its spelling is the
  audit trail.
- Wrappers compose: a generic wrapper's bound checks at instantiation —
  `class SWrap<T requires Encodable> { v: T; }` admits only
  instantiations whose argument satisfies, and the wrapper's own
  members let `SWrap` satisfy in turn (recursive wrappers are legal).
- The standard library's wrapper families (`JsonI64`/`JsonF64`/…,
  `ArrFlow`/`JsonArr`/…) are exactly this shape — see
  [core and the swappable packages](stdlib.md).

## Using an interface — the four forms

```rut
use ink::{ Logger };

pub interface Shape { fn area(self) -> f64; }

class Circle impl Shape { r: f64; 
 pub fn area(self) -> f64 { return 3.14159 * self.r * self.r; } }
class Square impl Shape { side: f64; 
 pub fn area(self) -> f64 { return self.side * self.side; } }


fn dump(x: Shape) -> f64 {            // 1. interface-typed parameter
    return x.area();
}

entry fn main() {
    let log = Logger("shapes");

    dump(Circle { r: 1.0 });          // 2. the boundary checks the member set

    let s: Shape = Square { side: 2.0 };   // 3. satisfaction assertion

    let shapes: [Shape] = [];  // 4. heterogeneous: itable boxes
    shapes.push(Circle { r: 1.0 });
    shapes.push(Square { side: 3.0 });
    let total: f64 = 0.0;
    for (let sh of shapes) { total += sh.area(); }
    log.info(f"total={total}");
}
```

```text
total=12.14159
```

An interface-typed value is a reference to a real cell that still
carries its exact class. Passing a concrete value at an
interface-typed position is implicit and allocates nothing; the
compiler checks the member set at that boundary and moves on — there
is no widening relation to maintain and no registry row to consult.
An interface-typed value **cannot be downcast**: use it through the
interface, or erase explicitly through `opaque`.

## Dispatch — the two-rule law

Every method call compiles under exactly one of two rules; the rule is
a property of the call site, fixed at compile time.

- **Static** — the call site names exactly one concrete type; the call
  binds directly to the member, no table hop:
  - a concrete receiver — `c.area()` on `c: Circle`;
  - an interface-typed local of **single concrete origin** —
    `let s: Shape = Point { .. }; s.area()` binds straight to
    `Point`'s member;
  - an interface-typed **parameter** — the callee specializes per
    concrete argument type (one clone per argument type — finite,
    terminating), so an interface parameter *is* an implicit generic
    bound;
  - a monomorphized generic — inside `fn first<T>(..)`, `T`'s members
    are static per instantiation.
- **Itable** — the receiver is interface-typed with multiple possible
  concrete origins; the call consults the value's itable — the
  per-(concrete type × interface) method table:
  - heterogeneous container elements — `for (s of shapes)` over a
    `[Shape]`;
  - interface-typed field/element loads;
  - branch-merged origins — `let s = if (c) { a } else { b };` where
    the arms carry different concretes into one interface-typed
    binding.

The itable rows are synthesized **at the boxing sites where
satisfaction was proved** — the same boundary check that admitted the
value fills the row. Origin counting is conservative: any merge,
indirection load, or cross-function flow counts as multiple.
Mis-analysis cannot produce wrong code — an uncertain origin costs an
itable hop, never a wrong static bind.

**The use-both gate**: `x.iface_member()` requires **both** names at
the call site's module — the type (by declaration or `use`) *and* the
interface (`use`). A call through an interface no `use` names is an
error — "use `I` to call its methods on `T`" — so a foreign interface
can never silently change what a call site means.

## Type tests — `is`

`expr is Type` → `bool`, at relational precedence, non-associative.
The right-hand side is a naming position: a concrete type or a bare
interface name/instantiation.

- **Concrete RHS — exact-type test**: true when the value's exact
  class or struct *is* `T`. With no inheritance this is a single
  descriptor lookup.
- **Interface RHS — capability probe**: true when the value's
  concrete type has itable fills for that interface — which is exactly
  when the value was satisfaction-boxed somewhere (`k is Serializable`).
- **No flow sensitivity**: `if (x is Shape) { .. }` grants nothing —
  no narrowing, no widening. The keyword answers; it does not admit.
- **Static folds**: when the receiver's static type already answers,
  the result is a compile-time constant, with an always-true/false
  lint. On an exact receiver the member set decides at compile time.
- `is` is total: never traps, yields only `bool`. The same descriptor
  that answers the itable answers the probe — one runtime truth per
  value.

## The iteration protocol — the `[iterable]` marker

A type is iterable when its body marks a member `[iterable]`:

```rut
use ink::{ Logger };

class CountUp {
    n: i32;


    pub fn new(n: i32) -> Self { return Self { n: n }; }

    [iterable] pub fn iterate(self, emit: fn(i32) -> bool) {
        for (let i = 1; i <= self.n; i += 1) {
            if (!emit(i)) { return; }
        }
    }
}


entry fn main() {
    let log = Logger("t");
    for (let v of CountUp::new(3)) {
        log.info(f"tick {v}");
    }
}
```

```text
tick 1
tick 2
tick 3
```

The contract's shape: `fn <free>(self, emit: fn(E) -> bool)` — the
member's NAME IS FREE (the bracket designates, never the spelling),
and the element type `E` falls out of the marked member's own emit
parameter. `for (v of it) { body }` calls that ONE designated member —
`it.<member>(emit)` — with a synthetic closure: the body runs, then
`emit` returns `true`; `break` returns `false` (stopping the
iteration); `continue` returns `true` immediately; a `return` inside
the body stops the iteration (not the enclosing function). The loop
variable is the closure's parameter — a fresh binding per iteration;
captured enclosing locals are copied by value at the desugar, so
accumulate through a shared cell or a method. The built-in sequences
(`[T]`, `str`, `bytes`) keep their fused index loops and
never reach the marker. An enum itself never carries one; a class or
struct body's marked member makes `for (let v of c)` walk whatever it
emits, enums included (see [Enums](enums.md)).

## Engine contracts — markers and closed classes

The engine's own contracts stand alone — they are neither interfaces
nor user-visible polymorphism, and they share no machinery with the
member-set law. Two mechanisms, one job each:

**The bracket markers** — `[disposal]`, `[iterable]`, and
`[constructor]` designate a body method. The parser accepts
any contextual word in the brackets; the checker validates the
engine's CLOSED set, at most one member per contract per class,
inherent-members-only, and each contract's signature. The descriptor
ABI is a designated slot per class — the engine's release path and
the for-of weave read their slot directly, never an itable lookup;
`[constructor]`'s slot is bound at the call site — the call form
`Type(..)` resolves to the designated member:

```rut
class Db {
    [disposal] fn dispose_db(self, cx: DisposalContext) {  // name FREE —
        self.file.close();                                      // the bracket
    }                                                           // designates
}

class Rows {
    [iterable] fn iterate(self, emit: fn(Row) -> bool) { .. }   // for-of reads
}                                                               // this slot

class Point impl Serializable {
    [constructor] fn from_xy(x: f32, y: f32) -> Self { .. }     // Point(..)
}                                                               // binds this slot
```

`[disposal]`'s contract: `fn <free>(self, cx: DisposalContext)` —
the engine calls it when a value of the type reaches refcount zero
([the Rc heap](rc-heap.md)); the target must be a CONCRETE struct or
class (the row keys the cell's type id). `[iterable]`'s contract is
the iteration protocol above. `[constructor]`'s contract:
`fn <free>(..) -> Self` (or `?Self`) on a class's body — the
one user-invoked surface: `Type(..)` lowers byte-identically to the
designated member call, the seal rides the method's `pub`, and
newtypes are refused (their positional mint already IS `Name(v)`) —
see [Classes and constructors](classes.md).

**The closed async classes** — `Future<T>` and `RunContext` are ordinary
source classes in `core` that carry
the async protocol. Both are **closed to users**: their private fields
(the engine's `opaque` frame/token) and private constructors live in
`core`, whose module locality makes the inherent-impl law do the wall —
a user type cannot BE a
future or a cx. The compiler is core's implementer: the weave mints the
frame-bearing `Future<T>` and the cx per async call. The ENGINE weaves
without them — async frames,
the minted cx, and the fused `for..of` loops never consult user
scope; source that SPELLS a name resolves it only through
`use core::{ .. }` (a launcher's `f: Future<T>`,
`downcast<Future<..>>`, a `cx` probe in an async body — see
[Async and await](async.md), [host fns and declaration
files](host-fns.md), and [the Rc heap](rc-heap.md)).

## Accepted debts

The model trades two guarantees for its one mechanism, on purpose:

- **Shape-equal satisfaction.** Two types with public members of the
  same shapes both satisfy an interface, whether or not either author
  intended it. There is no opt-in to fence this — the mitigation is
  convention (distinct member shapes, spelled receivers), documented
  here as accepted debt.
- **Wrappers at every primitive boundary.** Because primitives never
  satisfy, every polymorphic hand-off of a primitive spells a wrapper
  construction — `dump(JsonI64(64))`, per call site. The spelling is
  the price of having no auto-insertion; the payback is that a
  wrapper's presence is greppable and its cost is visible.
- **Bare containers never derive.** A `[T]`, a tuple, or a `?T` will
  never grow members; container polymorphism always goes through an
  explicit wrapper family (`JsonArr<T>`, `ArrFlow<T>`, …), never a
  compiler-derived instance.

## Equality

`==` is a built-in operator with no dynamic dispatch: primitives by
value, `str`/`bytes` by content, everything else by cell identity —
see [Rc, dispose, and identity](rc-dispose-identity.md). Field-wise
comparison is an interface-shaped contract implemented per type; it
is not connected to `==`.
