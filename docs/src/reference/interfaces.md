# Interfaces and dispatch

An `interface` is a member set: signatures only, no bodies. A type
**implements** an interface by naming it on its own head —
`class Point impl Shape { .. }` — and the compiler proves the whole
contract once, at the declaration. Every use site reads that
declaration; no boundary re-discovers a member set. Members live in
the type's body (fields first, then methods), and the `impl` clause is
a declaration of contract, never a second member home. Dispatch
follows two positive rules, fixed at compile time per call site.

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
  is the implementing type (`-> Self` returns, `(?Self, ?E)` decodes
  into it); a generic interface gives each type-argument list its own
  member set (`Decoder<E>` ≠ `Decoder<F>`). Interface generic
  parameters take **no bounds** — an interface is a flat requirement,
  not a constraint stack.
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
  (the engine's contracts are the bracket markers and the classes
  below).

## The `impl` clause — the declaration

A `struct` or `class` head names the interfaces it implements, in one
comma-separated clause after the generic/`requires` head:

```rut
class Point impl Shape, Serializable {
    x: f64;
    y: f64;

    pub fn area(self) -> f64 { return self.x * self.y; }
    pub fn encode(self, w: JsonWriter) -> nil { .. }
}
```

The clause is a naming position, nothing more:

- **Placement.** After the head's generics and every `requires` bound;
  a newtype spells it after the wrapped `(T)`: `class JsonI64(i64) impl
  JsonSerialize { .. }`.
- **Each entry is a type path** — module-qualified and generic
  instantiations are legal (`impl flow::IntoFlow<E>`).
- **It resolves in the type's own module** under the ordinary
  use/visibility gate. A foreign interface must be `use`d there.
- **Interfaces only.** A listed name that is not an interface
  diagnoses — `Shape` is a contract, `Point` is not.
- **No duplicates.** Naming the same interface instantiation twice is
  an error.
- **The list is non-empty**, entries are comma-separated, and there is
  no trailing body, no `for`, and no per-interface block. There is no
  `impl I for T` form, no third-party implementation, no conditional
  or blanket impls.
- **An empty interface is a marker.** A type opts in with `impl Mark`;
  the empty member set is not vacuously true.

## Proof once, at the head

The checker proves the whole contract against the type's own body when
it sees the declaration:

- **Every member is present.** A missing member diagnoses at the
  clause: `` `Point` implements `Shape` but has no member `area` ``.
- **Every member is public.** Any `pub(..)` form counts. A private
  member diagnoses: `` `Point` implements `Shape` but member `area` is
  not public ``.
- **The receiver matches.** `self` presence must match the interface's
  signature — no receiver where the interface spells one (or the
  reverse) diagnoses.
- **`async` matches.** A sync member cannot back an async signature,
  or vice versa.
- **The signature matches.** Parameter and return types match exactly,
  with `Self` standing for the implementing type. A near miss diagnoses
  `` `Point` implements `Shape` but member `area`'s signature differs
  from the interface's ``.
- **A failed target is dropped; a failed member proof is recorded.** A
  clause entry that is not an interface, or a duplicate entry, never
  becomes a declaration row. A member-proof failure still records the
  pair — deliberately — so the head diagnostic is the only failure and
  use sites do not cascade; the bodies still compile and every
  diagnostic points at the clause.
- **Extra body members are legal.** The body is the type's own; the
  clause names contracts, and a type may carry more than the contract
  requires.

## Generic types

The clause resolves with the head's generic parameters in scope and is
fixed for every instantiation. Each instantiation substitutes the
interface arguments:

```rut
pub class Flow<E> impl IntoFlow<E> {
    .. // the declaration names IntoFlow<E> once; Flow<i32> implements
       // IntoFlow<i32>, Flow<str> implements IntoFlow<str>
}
```

`Self` in the body is the **applied** head (`Flow<E>`, not the bare
template row). The clause itself spells the type's name; `Self` is not
an interface.

## Visibility — what crosses

Visibility is the member's:

- A `pub(..)` member set backs a **package-local** conformance. The
  owner's own program admits it, but another package cannot see the
  members' signatures, so the conformance does not cross the package
  surface.
- A fully `pub` interface with fully `pub` members crosses the package
  surface. A consumer sees a used type's declared conformance only
  where the exporter could export its members.

This is the visibility law, not a bug: a package-local conformance is
not observable at a cross-package boundary, even though the owner's
own program admits it.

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

    dump(Circle { r: 1.0 });          // 2. the boundary reads the declaration

    let s: Shape = Square { side: 2.0 };   // 3. declared conformance

    let shapes: [Shape] = [];  // 4. heterogeneous: itable boxes
    shapes.push(Circle { r: 1.0 });
    shapes.push(Square { side: 3.0 });
    let total: f64 = 0.0;
    for (let sh of shapes) { total += sh!.area(); }
    log.info(f"total={total}");
}
```

```text
total=12.14159
```

An interface-typed value is a reference to a real cell that still
carries its exact class. Passing a concrete value at an
interface-typed position is implicit and allocates nothing; the
compiler reads the type's declaration, admits the value only when the
declaration names that exact interface instantiation, and moves on.

A missing declaration is the diagnostic — never a missing-member search
at the use site:

```rut
pub interface Shape {
    fn area(self) -> f64;
}

class Point { x: i32; y: i32; }

fn admit(p: Shape) -> nil { }
fn call_it() { admit(Point { x: 1, y: 2 }); }
```

```text
`Point` does not implement `Shape` — add `impl Shape` to `Point`'s head
```

- **Interface-typed parameters** admit only declared conformers.
- **`T requires I`** admits only declared conformers.
- **Typed lets and assignments** assert the declaration names the
  interface.
- **Returns and boxing sites** read the same declaration before the
  box is built.

An interface-typed value **cannot be downcast**: use it through the
interface, or erase explicitly through `opaque`.

## The wrapper route — manufacturing a conformance

Primitives and composites cannot carry members, so they cannot carry an
`impl` clause. A **newtype class** carries the members, names the
interface on its own head, and is manufactured **explicitly at every
call site**:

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
  instantiations whose argument implements the bound, and the
  wrapper's own clause lets `SWrap` implement in turn (recursive
  wrappers are legal).
- The standard library's wrapper families (`JsonI64`/`JsonF64`/…,
  `ArrFlow`/`JsonArr`/…) are exactly this shape — see
  [core and the swappable packages](stdlib.md).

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

The itable rows are synthesized **at the boxing sites the declaration
admitted** — the boundary that read the pair fills the row. The fill
is not the truth of conformance; the declaration is. Origin counting
is conservative: any merge, indirection load, or cross-function flow
counts as multiple. Mis-analysis cannot produce wrong code — an
uncertain origin costs an itable hop, never a wrong static bind.

**The use-both gate**: spelling an interface's name — a type
annotation, a generic bound, an `is` test — requires the interface's
`use` at the calling module (the diagnostic names the missing head).
Calls need less: a concrete receiver binds the type's own inherent
member, and an interface-typed value dispatches through the
descriptor its signature carried — the value's proof travels with
it. The gate is a naming position, not a dispatch condition, so a
foreign interface can never silently change what a call site means
(scope changes spelling, never meaning).

## Type tests — `is`

`expr is Type` → `bool`, at relational precedence, non-associative.
The right-hand side is a naming position: a concrete type or a bare
interface name/instantiation.

- **Concrete RHS — exact-type test**: true when the value's exact
  class or struct *is* `T`. With no inheritance this is a single
  descriptor lookup.
- **Interface RHS — declared-capability probe**: true when the value's
  concrete type's declaration names that interface instantiation. The
  linked program carries a `type_impls` table — the declared
  (type, interface) pairs — and the probe reads it. A type that
  implements `I` answers `is I` whether or not a value of it was ever
  boxed as `I`.
- **No flow sensitivity**: `if (x is Shape) { .. }` grants nothing —
  no narrowing, no widening. The keyword answers; it does not admit.
- **Static folds**: when the receiver's static type already answers,
  the result is a compile-time constant, with an always-true/false
  lint. On an exact receiver whose declaration this unit can see, the
  declared pair decides at compile time; a used type's row defers to
  the linked runtime table.
- `is` is total: never traps, yields only `bool`.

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
declared-conformance law. Two mechanisms, one job each:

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

class Point {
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
`core`, whose module locality makes the inherent-member law do the wall —
a user type cannot BE a future or a cx. The compiler is core's
implementer: the weave mints the
frame-bearing `Future<T>` and the cx per async call. The ENGINE weaves
without them — async frames,
the minted cx, and the fused `for..of` loops never consult user
scope; source that SPELLS a name resolves it only through
`use core::{ .. }` (a launcher's `f: Future<T>`,
`downcast<Future<..>>`, a `cx` probe in an async body — see
[Async and await](async.md), [host fns and declaration
files](host-fns.md), and [the Rc heap](rc-heap.md)).

## Accepted debts

The model trades three guarantees for its one mechanism, on purpose:

- **Package-local conformances do not cross.** A type whose required
  members are `pub(pkg)` is admitted inside its own package, but a
  consumer's boundary refuses it — the consumer cannot see the member
  signatures. The linked runtime `is` probe still answers from the
  owner's declaration row (a probe is not an admission).
- **Wrappers at every primitive boundary.** Because primitives cannot
  carry an `impl` clause, every polymorphic hand-off of a primitive
  spells a wrapper construction — `dump(JsonI64(64))`, per call site.
  The spelling is the price of having no auto-insertion; the payback
  is that a wrapper's presence is greppable and its cost is visible.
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
