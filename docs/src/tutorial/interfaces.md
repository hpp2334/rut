# Interfaces and dispatch

An interface declares a set of method signatures; a type **implements**
it by naming the interface on its own head — `struct Circle impl Shape {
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
pub interface Shape {
    fn area(self) -> f64;
    fn name(self) -> str;
}
```

Methods spell their receiver `self` explicitly, like every rut method.
Anything that looks like a property is a method: declare `fn
count(self) -> i32;`, not a field. `Self` and generics are legal in
signatures; interface members carry no `pub` — they are as visible as
the interface — and the interface itself takes no bounds and embeds
nothing: a flat member set, compose by declaring the members.

## Implementing an interface

Name the interface on the type's head, and give the type a `pub` member
for every interface member in the type's own body. The compiler proves
the whole contract once, where the type is declared:

```rut
use ink::{ Logger };

pub interface Shape {
    fn area(self) -> f64;
    fn name(self) -> str;
}

struct Circle impl Shape { r: f64; 

    pub fn area(self) -> f64 { return 3.14159 * self.r * self.r; }
    pub fn name(self) -> str { return "circle"; }
}


entry fn main() {
    let log = Logger::new("interfaces");
    let c = Circle { r: 1.0 };
    log.info(f"{c.name()}={c.area()}");
}
```

```text
circle=3.14159
```

Rules worth knowing:

- **The clause is the declaration** — after the head's generics and
  `requires` bounds (and after the wrapped `(T)` of a newtype):
  `struct Circle impl Shape`, `struct Row impl JsonSerialize`,
  `struct JsonI64(i64) impl JsonSerialize`, `struct Flow<E> impl
  IntoFlow<E>`. Each entry is a type path; a foreign interface must be
  `use`d in the type's own module.
- **Signatures must match** — receiver presence (spelled or not),
  parameter types, return type, and `async` spelling, exactly.
  A member that is almost right is not right: the diagnostic names the
  first mismatching member.
- **Members must be public.** Any `pub(..)` form counts, but the proof
  requires the member to be public; a private member fails it. A
  package-local (`pub(pkg)`) member set backs a conformance
  that lives inside its own package.
- **Members live in the type's own body**, where the type is declared.
  `pub fn area(self) -> f64 { .. }` inside `struct Circle { .. }` is
  where the members come from; the clause is not a second member home.
- **Only the type's own members count.** A used package's type
  implements through the members its own module spells; you cannot add
  members to a foreign type, and nothing you write can register a
  conformance for a type that lacks them or that omits the clause.
- **The empty interface is a marker** — a type opts in by naming it
  (`struct Token impl Mark { .. }`). It is never vacuous truth.
- **Extra members are legal** — the body may carry more than the
  interface requires.

## The body is the member home

A type's own methods — struct methods like `new`, instance methods,
helpers — live in the type's body: after the fields of a braced type,
or in the optional body after the wrapped position of a newtype. A
generic type's binders sit on the type head, so `struct Box<T> { .. }`
gives every body method its `T`; `requires` bounds ride the head too.

```rut
use ink::{ Logger };

struct Circle {
    r: f64;


    pub fn new(r: f64) -> Self {
        return Self { r: r };
    }
}


entry fn main() {
    let log = Logger::new("interfaces");
    let c = Circle::new(1.0);
    log.info(f"r={c.r}");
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
use ink::{ Logger };

pub interface Shape {
    fn area(self) -> f64;
    fn name(self) -> str;
}

struct Circle impl Shape { r: f64; 

    pub fn area(self) -> f64 { return 3.14159 * self.r * self.r; }
    pub fn name(self) -> str { return "circle"; }
}
struct Square impl Shape { side: f64; 

    pub fn area(self) -> f64 { return self.side * self.side; }
    pub fn name(self) -> str { return "square"; }
}



fn describe(s: Shape) -> str {
    return f"{s.name()}={s.area()}";
}

entry fn main() {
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
pub interface Shape {
    fn area(self) -> f64;
}

struct Point { x: i32; y: i32; }

fn admit(p: Shape) -> nil { }
fn call_it() { admit(Point { x: 1, y: 2 }); }
```

```text
`Point` does not implement `Shape` — add `impl Shape` to `Point`'s head
```

**Typed lets are declared-conformance assertions** — the annotation asks
whether the declaration names the interface:

```rut
use ink::{ Logger };

pub interface Shape {
    fn area(self) -> f64;
}

struct Square impl Shape { side: f64; 

    pub fn area(self) -> f64 { return self.side * self.side; }
}


entry fn main() {
    let log = Logger::new("interfaces");
    let s: Shape = Square { side: 2.0 };   // admitted by the declaration
    log.info(f"area={s.area()}");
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
use ink::{ Logger };

pub interface Shape {
    fn area(self) -> f64;
}

struct Circle impl Shape { r: f64; 

    pub fn area(self) -> f64 { return 3.14159 * self.r * self.r; }
}
struct Square impl Shape { side: f64; 

    pub fn area(self) -> f64 { return self.side * self.side; }
}



entry fn main() {
    let log = Logger::new("interfaces");
    let shapes: [Shape] = [];   // each push reads the declaration
    shapes.push(Circle { r: 1.0 });
    shapes.push(Square { side: 3.0 });
    let total: f64 = 0.0;
    for (let s of shapes) {
        total += s.area();       // dispatches per element
    }
    log.info(f"total={total} n={shapes.len()}");
}
```

```text
total=12.14159 n=2
```

## Primitives ride in wrappers

Primitives, arrays, tuples, and `?T` have no inherent members — and no
way to carry an `impl` clause. The route in is a **newtype struct**: a
one-field wrapper whose optional body declares the members and whose
head names the interface, spelled at every call site:

```rut
use ink::{ Logger };

pub interface Show {
    fn show(self) -> str;
}

struct NumI64(i64) impl Show {

    pub fn show(self) -> str { return str(self.inner); }

}


fn print_it(x: Show) -> str { return x.show(); }

entry fn main() {
    let log = Logger::new("interfaces");
    log.info(print_it(NumI64(64)));    // spelled manufacture
}
```

```text
64
```

`print_it(NumI64(64))` — ✓ spelled, sound, per-call.
`print_it(64)` — ✗ forever: no auto-insertion exists. Wrappers
compose — a generic wrapper `struct Box<T requires Show> { v: T; }`
checks its bound at instantiation, and its own clause lets `Box`
implement in turn. The standard library's json and flow packages are
built exactly this way (see
[the standard library](stdlib.md)).

## Type tests: `is`

`expr is Type` answers with a `bool` and never traps:

- **Concrete RHS** — `p is Circle`: an exact-type test.
- **Interface RHS** — `p is Shape`: a declared-capability probe — true
  when the value's concrete type's declaration names `Shape`. The
  linked program carries the `type_impls` table; the probe reads it, so
  a declared conformance answers even if the value was never boxed as
  `Shape`.

```rut
use ink::{ Logger };

pub interface Shape {
    fn area(self) -> f64;
}

struct Circle impl Shape { r: f64; 

    pub fn area(self) -> f64 { return 3.14159 * self.r * self.r; }
}
struct Square impl Shape { side: f64; 

    pub fn area(self) -> f64 { return self.side * self.side; }
}



entry fn main() {
    let log = Logger::new("interfaces");
    let shapes: [Shape] = [];
    shapes.push(Circle { r: 1.0 });
    shapes.push(Square { side: 2.0 });
    let sq = Square { side: 2.0 };
    log.info(f"shape: {sq is Shape} circle: {sq is Circle}");
}
```

```text
shape: true circle: false
```

`is` answers the question; it changes nothing — there is no narrowing
and no downcast through an interface. An interface-typed value is used
through its interface's members; if you need the erased-storage
version — a value whose type is *forgotten* until recovered — that is
`opaque`, covered in [errors and optionality](errors.md) and
[the reference on opaque](../reference/opaque.md).

## Bounds connect interfaces to generics

`fn name<T requires Labeled>(x: T)` admits exactly the instantiations
whose concrete type's head names `Labeled` — the declaration is read
where `T` is chosen. A non-conformer diagnoses
"`X` does not implement `Labeled`". See
[functions, closures, and generics](functions.md). The bound is what
makes interface use legal inside the body: `let w: Labeled = x;`.

## Driving your type's iteration

`for..of` takes a sequence only (`[T]`, `map`, `str`, `bytes`); your
type drives its own walk by exposing a member that takes an `emit`
closure — `emit` returning `false` stops, and the element type is the
`emit` parameter's own:

```rut
use ink::{ Logger };

struct CountUp { n: i32; 

    pub fn iterate(self, emit: fn(i32) -> bool) {
        for (let i = 1; i <= self.n; i += 1) {
            if (!emit(i)) { return; }   // false = stop
        }
    }
}


entry fn main() {
    let log = Logger::new("iter");
    let ups = CountUp { n: 4 };
    let got: [i32] = [];   // shared: survives the closure's captures
    ups.iterate(fn(v: i32) -> bool {
        got.push(v);
        return true;
    });
    log.info(f"n={got.len()} first={got[0]} last={got[got.len()-1]}");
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
The std's `Flow<E>` packages exactly this shape with the adapters
chained on — `pipe.filter(..).for_each(..)`, `pipe.fold(0, ..)` (see
[the std tour](stdlib.md)).

The built-in sequences (`[T]`, `map`, `str`, `bytes`) iterate without
any of this — their loops are fused, never a per-element call.

## Put it together

```rut
use ink::{ Logger };

pub interface Shape {
    fn area(self) -> f64;
    fn name(self) -> str;
}

struct Circle impl Shape { r: f64; 

    pub fn area(self) -> f64 { return 3.14159 * self.r * self.r; }
    pub fn name(self) -> str { return "circle"; }
}
struct Square impl Shape { side: f64; 

    pub fn area(self) -> f64 { return self.side * self.side; }
    pub fn name(self) -> str { return "square"; }
}



fn describe(s: Shape) -> str {
    return f"{s.name()}={s.area()}";
}

entry fn main() {
    let log = Logger::new("interfaces");

    let c: Shape = Circle { r: 1.0 };        // declared-conformance assertion
    log.info(describe(c));                    // single origin: static call

    let sq = Square { side: 2.0 };
    log.info(f"is shape: {sq is Shape}");

    let shapes: [Shape] = [];   // heterogeneous storage
    shapes.push(Circle { r: 1.0 });
    shapes.push(Square { side: 3.0 });
    let total: f64 = 0.0;
    for (let s of shapes) {
        total += s.area();                     // itable per element
    }
    log.info(f"total={total} n={shapes.len()}");
}
```

```text
circle=3.14159
is shape: true
total=12.14159 n=2
```

Next: [errors and optionality](errors.md).
