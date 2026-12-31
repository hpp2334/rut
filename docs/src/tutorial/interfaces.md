# Interfaces and dispatch

An interface declares a set of method signatures; a type **implements**
it by naming the interface on its own head — `struct Circle implement Shape {
.. }`. The compiler proves the contract once, at the declaration; every
boundary then reads that declaration. Members live in the type's own
body, so the clause names contracts and the body supplies the members.
The one-mechanism-per-job philosophy behind this is in
[interfaces and dispatch](../core-concepts/interfaces-and-dispatch.md);
the full story is in
[the reference on interfaces](../reference/interfaces.md).

## Declaring an interface

Interfaces declare method signatures — no bodies, no default
implementations, no fields:

```rut
export interface Shape {
    function area(self) -> float64;
    function name(self) -> string;
}
```

Methods spell their receiver `self` explicitly, like every rut method.
Anything that looks like a property is a method: declare `function
count(self) -> int32;`, not a field. `Self` and generics are legal in
signatures; interface members carry no dial — no `public`, no `export` — they are as visible as
the interface — and the interface itself takes no bounds and embeds
nothing: a flat member set, compose by declaring the members.

## Implementing an interface

Name the interface on the type's head, and give the type a `public` member
for every interface member in the type's own body. The compiler proves
the whole contract once, where the type is declared:

```rut
import { Logger } from "ink";

export interface Shape {
    function area(self) -> float64;
    function name(self) -> string;
}

struct Circle implement Shape { r: float64;

    public function area(self) -> float64 { return 3.14159 * self.r * self.r; }
    public function name(self) -> string { return "circle"; }
}


offer function main() {
    let log = Logger::new("interfaces");
    let c = Circle { r: 1.0 };
    let v = c.name(); let v2 = c.area(); log.info(f"{v}={v2}");
}
```

```text
circle=3.14159
```

Rules worth knowing:

- **The clause is the declaration** — after the head's generics and
  `requires` bounds: `struct Circle implement Shape`, `struct Flow<E>
  implement IntoFlow<E>`. Each entry is a type path; a foreign interface
  must be imported in the type's own module.
- **Signatures must match** — receiver presence (spelled or not),
  parameter types, return type, and `async` spelling, exactly.
  A member that is almost right is not right: the diagnostic names the
  first mismatching member.
- **Members must be public.** Any `public(..)` form counts, but the proof
  requires the member to be public; a private member fails it. A
  package-local (`public(pkg)`) member set backs a conformance
  that lives inside its own package.
- **Members live in the type's own body**, where the type is declared.
  `public function area(self) -> float64 { .. }` inside `struct Circle { .. }` is
  where the members come from; the clause is not a second member home.
- **Only the type's own members count.** A used package's type
  implements through the members its own module spells; you cannot add
  members to a foreign type, and nothing you write can register a
  conformance for a type that lacks them or that omits the clause.
- **The empty interface is a marker** — a type opts in by naming it
  (`struct Token implement Mark { .. }`). It is never vacuous truth.
- **Extra members are legal** — the body may carry more than the
  interface requires.

## The body is the member home

A type's own methods — struct methods like `new`, instance methods,
helpers — live in the type's body, after its fields. A generic type's
binders sit on the type head, so `struct Box<T> { .. }` gives every
body method its `T`; `requires` bounds ride the head too.

```rut
import { Logger } from "ink";

struct Circle {
    r: float64;


    public function new(r: float64) -> Self {
        return Self { r: r };
    }
}


offer function main() {
    let log = Logger::new("interfaces");
    let c = Circle::new(1.0);
    let r2 = c.r; log.info(f"r={r2}");
}
```

```text
r=1
```

Every member the declaration proof reads comes from here — the public
members of the type's body, and nothing else.

## Using interface values

An interface name in type position is the bare name. Four forms, one
law each — reading the declaration at the boundary, never a search:

**Interface-typed parameters accept any declared implementer** — write
the function once, call it with each concrete type:

```rut
import { Logger } from "ink";

export interface Shape {
    function area(self) -> float64;
    function name(self) -> string;
}

struct Circle implement Shape { r: float64;

    public function area(self) -> float64 { return 3.14159 * self.r * self.r; }
    public function name(self) -> string { return "circle"; }
}
struct Square implement Shape { side: float64;

    public function area(self) -> float64 { return self.side * self.side; }
    public function name(self) -> string { return "square"; }
}



function describe(s: Shape) -> string {
    let v = s.name(); let v2 = s.area(); return f"{v}={v2}";
}

offer function main() {
    let log = Logger::new("interfaces");
    log.info(describe(Circle { r: 1.0 }));    // Circle declares Shape
    log.info(describe(Square { side: 3.0 })); // and so does Square
}
```

```text
circle=3.14159
square=9
```

The boundary reads the value's declaration — each call above admits the
argument because its type's head names `Shape`. A type whose head does
not name it is refused at the same spot, and the diagnostic says how to
fix the declaration:

```rut
export interface Shape {
    function area(self) -> float64;
}

struct Point { x: int32; y: int32; }

function admit(p: Shape) -> nil { }
function call_it() { admit(Point { x: 1, y: 2 }); }
```

```text
`Point` does not implement `Shape` — add `implement Shape` to `Point`'s head
```

**Typed lets are declared-conformance assertions** — the annotation asks
whether the declaration names the interface:

```rut
import { Logger } from "ink";

export interface Shape {
    function area(self) -> float64;
}

struct Square implement Shape { side: float64;

    public function area(self) -> float64 { return self.side * self.side; }
}


offer function main() {
    let log = Logger::new("interfaces");
    let s: Shape = Square { side: 2.0 };   // admitted by the declaration
    let v = s.area(); log.info(f"area={v}");
}
```

```text
area=4
```

**Heterogeneous containers** hold mixed implementers behind the
interface name. Inside a single-typed context calls bind directly;
iterating a collection of `Shape` consults each value's itable — the
compiler picks, and mis-guessing costs one hop, never wrong behavior:

```rut
import { Logger } from "ink";

export interface Shape {
    function area(self) -> float64;
}

struct Circle implement Shape { r: float64;

    public function area(self) -> float64 { return 3.14159 * self.r * self.r; }
}
struct Square implement Shape { side: float64;

    public function area(self) -> float64 { return self.side * self.side; }
}



offer function main() {
    let log = Logger::new("interfaces");
    let shapes: [Shape] = [];   // each push reads the declaration
    shapes.push(Circle { r: 1.0 });
    shapes.push(Square { side: 3.0 });
    let total: float64 = 0.0;
    for (let s of shapes) {
        total += s.area();       // dispatches per element
    }
    let v = shapes.length(); log.info(f"total={total} n={v}");
}
```

```text
total=12.14159 n=2
```

## Primitives ride in wrappers

Primitives, arrays, tuples, and `?T` have no inherent members — and no
way to carry an `implement` clause. The route in is a **one-field wrapper
struct**: field `inner`, a body declaring the members, and a head that
names the interface — constructed at every call site through its
constructor method:

```rut
import { Logger } from "ink";

export interface Show {
    function show(self) -> string;
}

struct NumI64 implement Show {
    inner: int64;

    public function new(v: int64) -> Self { return Self { inner: v }; }
    public function show(self) -> string { return string(self.inner); }
}


function print_it(x: Show) -> string { return x.show(); }

offer function main() {
    let log = Logger::new("interfaces");
    log.info(print_it(NumI64::new(64)));    // spelled manufacture
}
```

```text
64
```

`print_it(NumI64::new(64))` — ✓ spelled, sound, per-call.
`print_it(64)` — ✗ forever: no auto-insertion exists. Wrappers
compose — a generic wrapper `struct Box<T requires Show> { v: T; }`
checks its bound at instantiation, and its own clause lets `Box`
implement in turn. The `flow` package's `ArrFlow<T>` sink is this
shape; `json` does not use wrappers — bare values ride its reflection
walker and a custom wire shape names `OverriddenJsonCodec` on its head
(see [the packages](packages.md)).

## Asking types questions

rut has no type-test keyword. Two doors answer the questions that
come up:

- **`is_same_type::<T, U>()`** — the static identity question, folded at
  compile time: every type (including an interface instantiation) is
  its own identity row, so `is_same_type::<Circle, Square>()` is `false`
  and comparing a type to itself is `true`.
- **`opaque::downcast::<T>(o) != nil`** — the erased-storage question:
  the check and the recovery in one spelling (covered in
  [errors and optionality](errors.md)).

An interface-typed value is used through its interface's members;
there is no probe that narrows it and no downcast through an
interface — if you need the erased-storage version — a value whose
type is *forgotten* until recovered — that is
`opaque`, covered in [errors and optionality](errors.md) and
[the reference on opaque](../reference/opaque.md).

## Bounds connect interfaces to generics

`function name<T requires Labeled>(x: T)` admits exactly the instantiations
whose concrete type's head names `Labeled` — the declaration is read
where `T` is chosen. A non-conformer diagnoses
"`X` does not implement `Labeled`". See
[functions, closures, and generics](functions.md). The bound is what
makes interface use legal inside the body: `let w: Labeled = x;`.

## Driving your type's iteration

`for..of` takes a sequence only (`[T]`, `map`, `string`, `bytes`); your
type drives its own walk by exposing a member that takes an `emit`
closure — `emit` returning `false` stops, and the element type is the
`emit` parameter's own:

```rut
import { Logger } from "ink";

struct CountUp { n: int32;

    public function iterate(self, emit: function(int32) -> boolean) {
        for (let i = 1; i <= self.n; i += 1) {
            if (!emit(i)) { return; }   // false = stop
        }
    }
}


offer function main() {
    let log = Logger::new("iter");
    let ups = CountUp { n: 4 };
    let got: [int32] = [];   // shared: survives the closure's captures
    ups.iterate(function(v: int32) -> boolean {
        got.push(v);
        return true;
    });
    let v2 = got.length(); let v3 = got[0]; let v4 = got[got.length()-1]; log.info(f"n={v2} first={v3} last={v4}");
}
```

```text
n=4 first=1 last=4
```

The member call is an ordinary call with an ordinary closure, and the
capture law covers it like every closure: scalars
copy (a rebind inside the closure stays local), ref-headed bindings share
their slot — reassigning one inside the closure moves the original
(see
[functions, closures, and generics](functions.md)). Accumulating
through a shared `got.push(v)` works, and so does plain reassignment.
The `flow` package's `Flow<E>` packages exactly this shape with the adapters
chained on — `pipe.filter(..).for_each(..)`, `pipe.fold(0, ..)` (see
[the packages tour](packages.md)).

The built-in sequences (`[T]`, `map`, `string`, `bytes`) iterate without
any of this — their loops are fused, never a per-element call.

## Put it together

```rut
import { Logger } from "ink";

export interface Shape {
    function area(self) -> float64;
    function name(self) -> string;
}

struct Circle implement Shape { r: float64;

    public function area(self) -> float64 { return 3.14159 * self.r * self.r; }
    public function name(self) -> string { return "circle"; }
}
struct Square implement Shape { side: float64;

    public function area(self) -> float64 { return self.side * self.side; }
    public function name(self) -> string { return "square"; }
}



function describe(s: Shape) -> string {
    let v = s.name(); let v2 = s.area(); return f"{v}={v2}";
}

offer function main() {
    let log = Logger::new("interfaces");

    let c: Shape = Circle { r: 1.0 };        // declared-conformance assertion
    log.info(describe(c));                    // single origin: static call

    let sq = Square { side: 2.0 };

    let shapes: [Shape] = [];   // heterogeneous storage
    shapes.push(Circle { r: 1.0 });
    shapes.push(Square { side: 3.0 });
    let total: float64 = 0.0;
    for (let s of shapes) {
        total += s.area();                     // itable per element
    }
    let v3 = shapes.length(); log.info(f"total={total} n={v3}");
}
```

```text
circle=3.14159
total=12.14159 n=2
```

Next: [errors and optionality](errors.md).
