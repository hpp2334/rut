# Interfaces and dispatch

An `interface` is a member set: signatures only, no bodies. A type
**implements** an interface by naming it on its own head —
`struct Point implement Shape { .. }` — and the compiler proves the whole
contract once, at the declaration. Every use site reads that
declaration; no boundary re-discovers a member set. Members live in
the type's body (fields first, then methods), and the `implement` clause is
a declaration of contract, never a second member home. Dispatch
follows two positive rules, fixed at compile time per call site.

## Interfaces

```rut
export interface Shape {
    function area(self) -> f64;         // bodiless signatures; async legal
}

export interface Decoder<E> {
    function decode(r: JsonReader) -> (Self, ?E);   // Self + generics legal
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
- **Names are unique per declaration.** Interface method names are unique
  per interface — a duplicate diagnoses `` duplicate method `f` on `I` ``
  whether the signatures are identical or conflicting — and the
  interface's generic parameters and each method's parameters are unique
  too (`` duplicate generic parameter `T` on `I` ``,
  `` duplicate parameter `a` on `I.m` ``). A duplicate is rejected at the
  declaration, before any implementer is checked, so conflicting method
  rows never surface as implementer signature-mismatch errors.
- Members carry **no dial** — no `public`, no `export` — they are as visible as the interface.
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
- Interfaces are ordinary declarations — any module of any package may
  declare one; builtin carries none
  (the engine's contracts are the `[disposal]` marker and the closed
  intrinsic structs below).

## The `implement` clause — the declaration

A `struct` or `struct` head names the interfaces it implements, in one
comma-separated clause after the generic/`requires` head:

```rut
struct Point implement Shape, Serializable {
    x: f64;
    y: f64;

    public function area(self) -> f64 { return self.x * self.y; }
    public function encode(self, w: JsonWriter) -> nil { .. }
}
```

The clause is a naming position, nothing more:

- **Placement.** After the head's generics and every `requires` bound:
  `struct Flow<E> implement IntoFlow<E>`, `struct Point implement Shape { .. }`.
- **Each entry is a type path** — module-qualified and generic
  instantiations are legal (`implement flow::IntoFlow<E>`).
- **It resolves in the type's own module** under the ordinary
  import/visibility gate. A foreign interface must be imported there.
- **Interfaces only.** A listed name that is not an interface
  diagnoses — `Shape` is a contract, `Point` is not.
- **No duplicates.** Naming the same interface instantiation twice is
  an error.
- **The list is non-empty**, entries are comma-separated, and there is
  no trailing body, no `for`, and no per-interface block. There is no
  `implement I for T` form, no third-party implementation, no conditional
  or blanket impls.
- **An empty interface is a marker.** A type opts in with `implement Mark`;
  the empty member set is not vacuously true.

## Proof once, at the head

The checker proves the whole contract against the type's own body when
it sees the declaration:

- **Every member is present.** A missing member diagnoses at the
  clause: `` `Point` implements `Shape` but has no member `area` ``.
- **Every member is public.** Any `public(..)` form counts. A private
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
export struct Flow<E> implement IntoFlow<E> {
    .. // the declaration names IntoFlow<E> once; Flow<i32> implements
       // IntoFlow<i32>, Flow<str> implements IntoFlow<str>
}
```

`Self` in the body is the **applied** head (`Flow<E>`, not the bare
declaration). The clause itself spells the type's name; `Self` is not
an interface.

## Visibility — what crosses

Visibility is the member's:

- A `public(pkg)` member set backs a **package-local** conformance. The
  owner's own program admits it, but another package cannot see the
  members' signatures, so the conformance does not cross the package
  boundary.
- A fully `public` member set behind an `export` interface crosses the
  package boundary. A consumer sees a used type's declared conformance
  only where the exporter could export its members.

This is the visibility law, not a bug: a package-local conformance is
not observable at a cross-package boundary, even though the owner's
own program admits it.

## Using an interface — the four forms

```rut
import { Logger } from "ink";

export interface Shape { function area(self) -> f64; }

struct Circle implement Shape { r: f64; 
 public function area(self) -> f64 { return 3.14159 * self.r * self.r; } }
struct Square implement Shape { side: f64; 
 public function area(self) -> f64 { return self.side * self.side; } }


function dump(x: Shape) -> f64 {            // 1. interface-typed parameter
    return x.area();
}

offer function main() {
    let log = Logger::new("shapes");

    dump(Circle { r: 1.0 });          // 2. the boundary reads the declaration

    let s: Shape = Square { side: 2.0 };   // 3. declared conformance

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
carries its exact struct. Passing a concrete value at an
interface-typed position is implicit and allocates nothing; the
compiler reads the type's declaration, admits the value only when the
declaration names that exact interface instantiation, and moves on.

A missing declaration is the diagnostic — never a missing-member search
at the use site:

```rut
export interface Shape {
    function area(self) -> f64;
}

struct Point { x: i32; y: i32; }

function admit(p: Shape) -> nil { }
function call_it() { admit(Point { x: 1, y: 2 }); }
```

```text
`Point` does not implement `Shape` — add `implement Shape` to `Point`'s head
```

- **Interface-typed parameters** admit only declared conformers.
- **`T requires I`** admits only declared conformers.
- **Typed lets and assignments** assert the declaration names the
  interface.
- **Returns and boxing sites** read the same declaration before the
  box is built.

An interface-typed value **cannot be downcast directly**: use it through
the interface, or erase explicitly through `opaque` — an interface object
seals under its exact static spelling, and `opaque::downcast::<I>` /
`unopaque::<I>` recover it at that interface spelling.

## The wrapper route — manufacturing a conformance

Primitives and composites cannot carry members, so they cannot carry an
`implement` clause. A **one-field wrapper struct** carries the members,
names the interface on its own head, and is manufactured **explicitly
at every call site**:

```rut
export interface Encodable {
    function encode(self) -> str;
}

struct NumI64 implement Encodable {
    inner: i64;

    public function new(v: i64) -> Self { return Self { inner: v }; }
    public function encode(self) -> str { return str(self.inner); }
}

function dump(x: Encodable) -> str { return x.encode(); }

offer function main() {
    let s: str = dump(NumI64::new(64));   // spelled manufacture
}
```

- `dump(NumI64::new(64))` — ✓ spelled, sound, per-call.
- `dump(64)` — ✗ **forever**. No auto-insertion exists at any layer:
  the wrapper's constructor method IS the manufacture
  (`NumI64::new(64)`), and its spelling is the audit trail.
- Wrappers compose: a generic wrapper's bound checks at instantiation —
  `struct SWrap<T requires Encodable> { v: T; }` admits only
  instantiations whose argument implements the bound, and the
  wrapper's own clause lets `SWrap` implement in turn (recursive
  wrappers are legal).
- The real package surfaces use this shape where a wrapper is needed
  (`ArrFlow<T>` carries the `FromFlow<E>` sink) and avoid wrappers
  where the language already offers reflection or an interface opt-in:
  `json`'s `encode_json`/`decode_json` take bare values through the
  reflection walker with no bound, and a custom wire shape opts in by
  naming `OverriddenJsonCodec` on the type's head — see
  [builtin and the packages](packages.md).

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
  - a monomorphized generic — inside `function first<T>(..)`, `T`'s members
    are static per instantiation.
- **Itable** — the receiver is interface-typed with multiple possible
  concrete origins; the call consults the value's itable — the
  per-(concrete type × interface) method table:
  - heterogeneous container elements — `for (let s of shapes)` over a
    `[Shape]`;
  - interface-typed field/element loads;
  - branch-merged origins — `let s = if (c) { a } else { b };` where
    the arms carry different concretes into one interface-typed
    binding.

The itable rows are synthesized **from the declarations** — every
declared `(type × interface)` pair fills its row, whether or not a
site boxes the value as that interface (the compiler refuses a declared
pair whose row is unfilled). Origin counting
is conservative: any merge, indirection load, or cross-function flow
counts as multiple. Mis-analysis cannot produce wrong code — an
uncertain origin costs an itable hop, never a wrong static bind.

**The import-both gate**: spelling an interface's name — a type
annotation, a generic bound — requires the interface's
`import` at the calling module (the diagnostic names the missing head).
Calls need less: a concrete receiver binds the type's own inherent
member, and an interface-typed value dispatches through the
descriptor its signature carried — the value's proof travels with
it. The gate is a naming position, not a dispatch condition, so a
foreign interface can never silently change what a call site means
(scope changes spelling, never meaning).

## Type questions

rut has no type-test keyword: the static identity question is
`is_same_type::<T, U>()`'s, and the erased value's question is
`opaque::downcast`'s.

- **Static — `is_same_type::<T, U>()`**: the call folds to a constant
  per instantiation (see
  [Reified types and layout](reified-types.md)). An interface
  instantiation is its own identity row, so `is_same_type::<Shape,
  Shape>()` is true while `is_same_type::<Circle, Shape>()` is false —
  widening does not rename the value's row.
- **Erased — `opaque::downcast::<T>(o) != nil`**: the check and the
  recovery in one spelling (see
  [opaque — erasure and downcast](opaque.md)). Interface type arguments
  are legal: an interface object seals like any cell under its exact
  static spelling, and an interface spelling recovers a box sealed **as
  that interface** (only the exact spelling matches).
- The declared `type_impls` table remains the conformance truth —
  the reflection plan's `get_implements::<T>` door (not yet in the
  language) reads it; no keyword probes it.

## `for..of` — the sequence law

`for..of` iterates a **sequence**, and the sequence set is closed:
`[T]` (the array), `map<K, V>` (yielding the `(K, V)` entry pair),
`str` (one-codepoint `str`s per step), and `bytes` (`u8` per step).
Anything else refuses:

```text
`for (let .. of ..)` needs a sequence — `CountUp` is not one
```

A user type drives its own iteration through its members — a
push-shaped member the type exposes, or the flow pipeline over one:

```rut
import { Logger } from "ink";

struct CountUp {
    n: i32;

    public function new(n: i32) -> Self { return Self { n: n }; }

    public function iterate(self, emit: function(i32) -> bool) {
        for (let i = 1; i <= self.n; i += 1) {
            if (!emit(i)) { return; }
        }
    }
}

offer function main() {
    let log = Logger::new("t");
    CountUp::new(3).iterate(function(v: i32) -> bool {
        log.info(f"tick {v}");
        return true;
    });
}
```

```text
tick 1
tick 2
tick 3
```

The member's shape is its own law: `emit` returning `false` stops the
walk, the element type is the `emit` parameter's own, and the closure
is an ordinary closure — the capture law covers it like every other
([functions, closures, and generics](functions-closures-generics.md)).
The `flow` package's `Flow<E>` is this shape industrialized:
`pipe.filter(..).take(3).for_each(function (x: i32) -> nil { .. })`,
`pipe.fold(0, function (acc, x) -> i32 { .. })`, or
`ArrFlow::from_flow(pipe).collected()` to materialize the `[T]` and
loop it fused ([builtin and the packages](packages.md)). The four
sequences' loops are fused index walks — never a per-element call.

## Engine contracts — the marker and closed structs

The engine's own contracts stand alone — they are neither interfaces
nor user-visible polymorphism, and they share no machinery with the
declared-conformance law. Two mechanisms, one job each:

**The bracket marker** — `[disposal]` designates a body method. The
parser accepts any contextual word in the brackets; the checker
validates the engine's CLOSED set — one marker, `[disposal]` — so
every other word refuses:

```text
`[fragile]` is not a designated surface — the only marker is `[disposal]`
```

At most one `[disposal]` member per struct, inherent-members-only,
the signature checked against the contract. The descriptor ABI is a
designated slot per struct — the engine's release path reads its slot
directly, never an itable lookup:

```rut
struct Db {
    [disposal] function dispose_db(self, cx: DisposalContext) {  // name FREE —
        self.file.close();                                      // the bracket
    }                                                           // designates
}
```

`[disposal]`'s contract: `function <free>(self, cx: DisposalContext)` —
the engine calls it when a value of the type reaches refcount zero
([the Rc heap](rc-heap.md)); the target must be a CONCRETE struct (the row keys the cell's type id).
The hook is **engine-only**: every source method-call spelling is refused
at compile time with
`` `{name}` is the engine's cell-death hook — a `[disposal]` member runs at refcount zero and cannot be called ``,
and `DisposalContext` is engine-minted, so no user call target exists.

**The engine's async type** — `Future<T>` is the one engine type kind
in `builtin` that carries
the async protocol, and it is **closed to users**: the source declares
no field and no constructor. It is one runtime heap cell — a source
(guest poll function/state record, host future, timer, race, completer),
its settled answer or trap, and its waiter registrations — minted by
the compiler/runtime's async intrinsics (`StateAlloc`/`FutureMint`,
launchers) when an async body runs; a user type cannot BE a future. The
ENGINE runs without it — async tasks and the fused `for..of` loops never
consult user scope; source that SPELLS the name resolves it only
through `import { Future } from "builtin"` (the typed async surface's
`f: Future<T>` — see
[Async and await](async.md), [host
functions](host-fns.md), and [the Rc heap](rc-heap.md)).

## Accepted debts

The model trades three guarantees for its one mechanism, on purpose:

- **Package-local conformances do not cross.** A type whose required
  members are `public(pkg)` is admitted inside its own package, but a
  consumer's boundary refuses it — the consumer cannot see the member
  signatures. The declared row is the owner's truth wherever it is
  reachable from (an admission is not the declaration).
- **Wrappers at every primitive boundary.** Because primitives cannot
  carry an `implement` clause, every polymorphic hand-off of a primitive
  spells a wrapper construction — `dump(NumI64::new(64))`, per call site.
  The spelling is the price of having no auto-insertion; the payback
  is that a wrapper's presence is greppable and its cost is visible.
- **Bare containers never derive.** A `[T]`, a tuple, or a `?T` will
  never grow members; container polymorphism always goes through an
  explicit sink adapter (`ArrFlow<T>` for the flow sink), never a
  compiler-derived instance.

## Equality

`==` is a built-in operator with no dynamic dispatch: primitives by
value, `str`/`bytes` by content, everything else — records included —
by cell identity, and an optional `?T` is exactly `T | nil` — see
[Rc, dispose, and identity](rc-dispose-identity.md). Field-wise
comparison is an interface-shaped contract implemented per type; it
is not connected to `==`.
