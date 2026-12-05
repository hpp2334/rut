# Structs and records

`struct` is rut's one user-defined record: fields and methods in one body,
visibility on every member, reference semantics, no inheritance. It is
the only record declaration.

## Declaration

A struct body declares its **fields first, then its methods**; a field
after a method diagnoses. There is no `impl` block: `impl` is an ordinary
identifier, not a grammar word (see
[Interfaces and dispatch](interfaces.md)).

```rut
use ink::{ Logger };

struct Rect {
    pub w: f32;
    pub h: f32;

    pub fn area(self) -> f32 { return self.w * self.h; }
}

entry fn main() {
    let log = Logger("t");
    let r = Rect { w: 3, h: 4 };
    log.info(f"area={r.area()}");
}
```

```text
area=12
```

`Self` names the struct inside its body, in signatures (`-> Self`) and in
the record literal (`Self { .. }`) alike.

## Field visibility is the seal

Fields carry the ordinary visibility dial (see
[Modules and visibility](modules-and-visibility.md)):

| Form | Meaning |
|---|---|
| *(unannotated)* | module-private — visible in this module and its descendants; **the default** |
| `pub` | public — visible anywhere the struct is |
| `pub(pkg)` | visible everywhere inside this package |
| `pub(super)` | visible to the parent module's subtree |

A record is **open** when all its fields are visible at the site that
builds a literal, and **sealed** there otherwise. The seal is field
visibility — there is no second record kind and no type-kind flag:

- Inside the declaring module every private field is visible, so
  `Self { .. }` and module-internal construction keep working.
- Another module of the same package sees `pub(pkg)` fields, not private
  ones.
- Across packages only `pub` fields are visible.

A sealed struct constructs through its struct methods (or its
`[constructor]`); an open struct offers both the literal and any
construction methods it declares. `[constructor]` is orthogonal to
openness — an open struct may carry it too.

## The record literal

`Name { field: expr, .. }` builds a record:

- Fields may be given in any order, by name.
- **The every-field-covered law**: a literal must cover **every** field
  — spelled in the literal, or covered by the field's declared
  initializer (`tag: str = "..."`). Omitting a field that has no
  initializer is a compile error — ``missing field `b` in the `P`
  literal (the every-field-covered law)``. There is no silent zero-fill.
- A field spelled twice is a compile error — ``duplicate field `a` in
  the `P` literal`` — there is no last-wins.
- An omitted field with an initializer takes it; `{}` with
  all-initialized fields is legal.
- **Field-init shorthand**: a bare field name takes its value from the
  like-named binding in scope — `Name { x, y }` is exactly
  `Name { x: x, y: y }`.

```rut
use ink::{ Logger };

struct Point { pub x: i32; pub y: i32; }
struct Style { pub color: u32 = 0xff00ff; pub width: f32 = 1; }
struct Rect { pub min: Point; pub max: Point; }

entry fn main() {
    let log = Logger("t");
    let q = Point { x: 9, y: 9 };
    let s = Style {};                     // the declared initializers fill the fields
    let r = Rect { min: Point { x: 0, y: 0 }, max: q };  // max shares q's cell
    log.info(f"{s.color} {r.max.x}");
}
```

```text
16711935 9
```

### The literal law — the whole shape must be visible

A literal `C { .. }` is legal at a site **iff every field of `C` is
visible at that site**. One invisible field seals the literal there,
whether or not that field has an initializer: the caller cannot see the
whole shape, so it cannot spell a complete literal. Inside the declaring
module every field is visible; outside, the literal is available exactly
when the field dial leaves nothing hidden.

A struct with **no fields** is vacuously open — `C {}` is legal wherever
`C` is visible. A private field with an initializer still seals the
literal outside its visibility scope: the initializer is struct code, not
a caller-visible hole in the shape.

Spelling a literal the site cannot see diagnoses, naming the first
invisible field in declaration order:

```text
struct `Point` is sealed here — field `_sealed` is not visible; a record literal needs every field visible (construct through `Point`'s struct methods)
```

Inside the struct's own module the same literal is clean. That privacy is
the seal: outside code builds a sealed value only by calling a struct
method (or `[constructor]`) that chooses to build one.

## Every-field-covered and initializers

Field initializers run for omitted fields. A struct is **sealed at a
site** exactly when not every field is visible there — never because of
which methods it declares. A struct whose fields are all visible at the
site is open and needs no constructor at all.

```rut
use ink::{ Logger };

struct Task { pub id: i32; pub title: str; pub done: bool }

entry fn main() {
    let log = Logger("sh");
    let id = 7;
    let t = Task { id, title: "Eat an apple", done: false };  // `id` is `id: id`
    log.info(f"{t.id} {t.title} {t.done}");
}
```

```text
7 Eat an apple false
```

The surface carries field visibility, never a default: a cross-package
literal names every field, because a carried row has no initializer to
fall back on.

## Methods

- **The receiver is explicit.** An instance method spells its receiver
  as the first parameter — `fn add(self, x: i32)` — and the body reads
  fields through `self`. A method that mutates just writes through
  `self`: mutation is the default, gated only by the caller's `const`
  opt-out (a `const` binding refuses its own reassignment, never the
  write-through — see [Modules and visibility](modules-and-visibility.md)).
- A method **without** a `self` parameter is a **struct method** —
  invoked on the struct itself (`Rect::new(..)`; inside the body spell
  the struct name too — `Rect::new(..)`, not `Self.new(..)`). Presence
  or absence of `self` is the whole distinction.
  Struct methods are ordinary functions: they validate, default, cache,
  register, or hand out singletons.
- **A computed property is a method** (`c.count()`), and a settable one
  takes an argument (`c.set_count(n)`). One member kind, one call
  convention.
- A member is also a value at `Type::member`; see
  [Functions, closures, and generics](functions-closures-generics.md#member-values).

Methods take real visibility — `pub fn` exports cross-module, plain `fn`
is module-private:

```rut
use ink::{ Logger };

struct Counter {
    pub n: i32;

    pub fn new() -> Self { return Self { n: 0 }; }
    fn bump(self) -> Self { self.n += 1; return self; }
    pub fn value(self) -> i32 { return self.n; }
}

entry fn main() {
    let log = Logger("t");
    let c = Counter::new().bump().bump();
    log.info(f"{c.value()}");
}
```

```text
2
```

Append-only methods are unannotated, so a record's private state stays
private while its public surface stays minimal. Free functions over data
remain the default idiom; body methods are for tight helpers and for the
members other code observes.

## Construction through struct methods

A struct method returning `Self` is the conventional constructor —
`new`, `from`, `parse`, `open`, `default` are all ordinary names, never
syntax. A struct method can validate and refuse:

```rut
use core::{ panic };
use ink::{ Logger };

struct Rect {
    w: f32;
    h: f32;

    pub fn new(w: f32, h: f32) -> Self {   // construction VALIDATES — it is
        if (w <= 0 || h <= 0) {            // just a function
            panic("Rect: negative extents");
        }
        return Self { w: w, h: h };
    }

    pub fn from_square(s: f32) -> Self {   // named constructors are siblings
        return Rect::new(s, s);
    }

    pub fn area(self) -> f32 { return self.w * self.h; }
}

entry fn main() {
    let log = Logger("t");
    let r = Rect::from_square(3);
    log.info(f"area={r.area()}");
}
```

```text
area=9
```

- **`Self { field: expr, .. }` is the struct's own literal** — legal
  anywhere inside the struct body (struct methods and instance methods
  alike); the struct name spells it inside the body too
  (`Rect { .. }`). It follows the same every-field-covered law, and a
  field spelled twice is an error; field initializers run for omitted
  fields.
- **Sealed structs need a construction method; open records do not.**
  A struct with a field invisible at the site needs an explicit
  construction method that spells its fields — e.g.
  `fn new(..) -> Self { return Self { field: value }; }` (or a
  `[constructor]`) for outsiders to build it. An open record needs
  nothing: its literal is the construction surface, so `Style {}`
  already builds it.
- **Try-construction returns the nullable**: a struct method
  `fn parse(s: str) -> ?Version` answers `nil` on failure.
- **No parameter properties**: parameters are parameters — the
  `Self { field: name }` literal makes the param→field mapping explicit.
- **`async` struct methods are not woven in this build** — they parse,
  and the checker refuses one wherever it reaches it, dead or called
  (a generic async method, or one in a generic struct nothing has
  instantiated, is simply never reached). Async points live in free
  fns or `async { }` blocks inside sync methods
  ([async](async.md)); on that lane the checker's coverage is
  narrower: a non-generic async fn whose parameters are not
  interface-typed is type-checked even when nothing calls it; a
  generic async fn is refused at its declaration instead, dead or
  called — the weave refuses generics (v1 weaves only non-generic
  async fns), so its body compiles nowhere; and one with an
  interface-typed parameter is the lane's only never-checked shape —
  its body compiles only at its call sites, where the parameter's
  concrete origin is known (a non-generic async method itself is
  always reached: the never-reached cases above are the only ones).

## `[constructor]` — the designated construction surface

A bracket marker designates THE member a surface binds to — the
member's name is free; the designation routes the call. Three
designated surfaces, one law:

| marker | surface | caller | signature owner | body compiled |
|---|---|---|---|---|
| `[disposal]` | cell death | the engine, at refcount zero | the engine — `(self, cx: DisposalContext)` | eagerly queued at death ([the Rc heap](rc-heap.md)) |
| `[iterable]` | `for (x of it)` | the for-of desugar | the member — its `emit` parameter fixes `E` | fused into the loop ([interfaces](interfaces.md)) |
| `[constructor]` | the call form `Type(..)` | user code | the member — its parameters fix the call's shape | byte-identical to `Point::from_xy(..)` |

`[constructor]` designates the struct's construction surface — the
call form `Type(..)` binds to the one marked member:

```rut
use ink::{ Logger };

struct Point {
    pub x: f32;
    pub y: f32;

    [constructor] pub fn from_xy(x: f32, y: f32) -> Self {
        return Self { x: x, y: y };
    }
}

entry fn main() {
    let log = Logger("t");
    let p = Point(1.0, 2.0);      // sugar for Point::from_xy(1.0, 2.0)
    log.info(f"p=({p.x}, {p.y})");
}
```

```text
p=(1, 2)
```

- **Sugar, not a new mechanism.** `Point(1.0, 2.0)` lowers
  byte-identically to `Point::from_xy(1.0, 2.0)` — the marker changes
  what the call form binds to, never what the call compiles to.
  `Point` as a bare (non-call) expression stays an error: the
  construction surface is the call form `Type(..)`, never the bare
  name.
- **One designated constructor per struct, in the struct body.**
  A struct body declares fields first, then methods; a second
  `[constructor]` member is refused — "`Point` already carries a
  `[constructor]` member —
  `origin` and `from_xy` both designate the construction surface; at
  most one per struct (`Point(..)` must lower to one member)". The
  member takes no receiver — "a `[constructor]` member takes no
  receiver — `fn <free>(..) -> Self` (the call `Type(..)` spells the
  struct, not a value)" — and returns `Self` (or `?Self`): "a
  `[constructor]` member returns `Self` (or `?Self` — the
  try-construction: `Type(..)` then yields `?Type`)". An unknown
  bracket word was always refused, and the closed set now names three:
  "`[fragile]` is not a designated surface — the closed marker set is
  `[disposal]`, `[iterable]`, and `[constructor]`".
- **`?Self` is try-construction.** A constructor spelled
  `fn parse(s: str) -> ?Self` makes `Type(..)` answer `?Type` — the
  call yields the nullable, `nil` on a refused construction, exactly
  like the method call it is.
- **Only structs carry it.** Newtypes never do — `JsonI64(64)` is
  already the newtype's construction surface, the compiler-provided
  positional mint; there is nothing for the marker to designate. Enums
  are refused too — an enum's members are its own immortal singletons.
- **The seal holds.** Visibility rides the method's `pub` — an
  unannotated (module-private) constructor answers `Type(..)` only
  inside its own module. Outside, a struct with no designated call form
  refuses one with:
  `` `Point` has no `[constructor]` — construct through a struct method (`Point::new(..)`) or a record literal (`Point { .. }`) where every field is visible ``.
  Arity is the member call's — the refusal names the member
  (`Point::from_xy`).
- **Resolution order for `Name(args)`** is the layer model derived:
  the local layer answers first (a fn body's own fns), then the file
  scope, then the ambient primitive names. A struct's call form sits in the
  file scope too — so a free fn named `Point` and a struct `Point`
  can no longer both spell: the one-name law refuses the second
  spelling (``duplicate name `Point` — the struct already declares it
  in this file``). What remains is the ladder within one name: the
  newtype mint first, then the designated constructor, then the
  error.
- **Generics ride the method-call path.** `Box(3)` infers exactly
  like `Box::of(3)` — the sugar IS the member call after resolution.
- **Named constructors stay live.** `new`, `from_square`, `parse`,
  `open`, `default` — every existing struct method keeps its place;
  the marker designates one of them as the call form's target, it
  does not remove the siblings.

## Newtypes: the one-field wrapper

`struct Name(Wrapped);` — the positional one-field decl. It IS an
ordinary struct: exactly one field, `inner`, of the wrapped type. The
positional spelling additionally provides the constructor — the call
form `Name(value)`. An optional body follows the head and declares
**methods only** — the wrapped position is the sole field, so a field
in that body diagnoses:

```rut
struct JsonI64(i64) {
    pub fn encode(self, w: JsonWriter) -> nil { w.number(f"{self.inner}"); }
}
struct JsonI32(i32);              // the bare wrappers keep the positional
struct JsonF64(f64);              // spelling — one per wrapped type

dump(JsonI64(64));               // manufacture at the boundary
```

- **The wrapped type is unrestricted** — primitives, composites,
  tuples, fn types, another module's struct: `struct Opt(?i64);`,
  `struct Pair((i32, str));`, `struct Cb(fn(i32) -> str);` are all legal.
  The wrapped position is the **sole field**, never a second member
  home — that is the point. A wrapper is how a primitive or a
  third-party type gains a capability satisfaction can't reach: declare
  the wrapper, spell the methods in its optional body, hand the wrapper
  across the boundary.
- **No auto-insertion, ever.** `dump(64)` is an error forever; the
  capability exists exactly where the constructor is spelled. And no
  implicit forwarding: the wrapper exposes exactly its own members —
  `inner` (the ordinary field, ordinary visibility) and the methods its
  body declares.
- **The naming law**: wrappers are named for what they wrap (`JsonI64`,
  never `JsonExt`). Per-type wrappers with type-specific bodies when
  the bodies differ; a generic wrapper covers the uniform cases:
  `struct DebugWrap<T>(T);`.
- **The generic instantiation law**: a binder is determined by the
  wrapped argument when it appears there (`struct Tail<T>([T]);` →
  `Tail([1, 2])` is a `Tail<i32>`), or by explicit type arguments at
  the constructor (`Converter<i32>("64")` — `struct Converter<T>(str);`
  cannot infer, the binder is not in `str`). If any binder is
  undetermined, the call spells ALL binders — all-or-nothing:
  `struct Pair<A, B>(i32);` accepts `Pair<i32, str>(7)`, never
  `Pair<i32>(7)`.
- **The third-party adapter** (the orphan case, dissolved):
  `struct TheirJson(TheirType);` plus a body `encode` hands THEIR
  type the capability — consumers manufacture `TheirJson(x)` from their
  own modules; the newtype flag rides the struct's surface row like the
  struct itself does.
- A braced struct — even one with a single `inner` field — has no call
  construction of its own: the positional spelling is what provides
  the newtype's constructor, and a braced struct gains the call form
  only by designating a `[constructor]` member (above). A newtype
  itself never carries the marker — its mint already IS `Name(v)` —
  and no struct gains a call form without the marker.

At runtime the construction mints a real cell: the wrapper is a value
like every struct.

## Reference semantics and equality

A struct value is a **heap cell handle** like every non-primitive (see
[By-reference and nullable](by-reference-and-nullable.md)):
assignment, argument passing, and returning share the cell, and a
mutation through any alias is visible through all of them.

```rut
use ink::{ Logger };

struct Point { pub x: i32; pub y: i32; }

entry fn main() {
    let log = Logger("t");
    let p = Point { x: 1, y: 2 };
    let q = p;                       // SHARE: q and p name one cell (O(1))
    p.x = 4;                         // q.x is 4 now — sharing is the law
    log.info(f"{q.x}");
}
```

```text
4
```

Writing is gated by the const-binding law (see
[Modules and visibility](modules-and-visibility.md)): field stores are
legal through any `let` binding — `const` opts out, refusing only the
binding's own reassignment, never the write-through. Parameters are
mutable like any `let`: `fn nudge(pt: Point)` may write the caller's
point; `fn length(pt: Point) -> f64` promises not to, and returns a
fresh record instead.

`==` on two record values is a **cell-identity test** — `q == p` is true
exactly when they name one cell; two separately built literals are never
equal. Field-wise comparison is an interface-shaped contract of your own
(spell a member that compares — see
[Interfaces and dispatch](interfaces.md)).

Recursive shapes (`next: ?Node`, trees, lists) are legal: composite
fields and elements are pointer-sized handle slots.

## No inheritance

- Fields may be given in any order, by name.
- **The every-field-covered law**: a literal must cover **every** field
  — spelled in the literal, or covered by the field's declared
  initializer (`tag: str = "..."`). Omitting a field that has no
  initializer is a compile error — ``missing field `b` in the `P`
  literal (the every-field-covered law)`` — the silent zero-fill
  default is gone.
- A field spelled twice is a compile error — ``duplicate field `a` in
  the `P` literal`` — there is no last-wins.
- An omitted field with an initializer takes it; `{}` with
  all-initialized fields is legal.
- **Field-init shorthand**: a bare field name takes its value from the
  like-named binding in scope — `Name { x, y }` is exactly
  `Name { x: x, y: y }`.

```rut
use ink::{ Logger };

struct Point { x: i32; y: i32; }
struct Style { color: u32 = 0xff00ff; width: f32 = 1; }
struct Rect { min: Point; max: Point; }

entry fn main() {
    let log = Logger("t");
    let q = Point { x: 9, y: 9 };
    let s = Style {};                     // the declared initializers fill the fields
    let r = Rect { min: Point { x: 0, y: 0 }, max: q };  // max shares q's cell
    log.info(f"{s.color} {r.max.x}");
}
```

```text
16711935 9
```

```rut
use ink::{ Logger };

struct Task { id: i32; title: str; done: bool }

entry fn main() {
    let log = Logger("sh");
    let id = 7;
    let t = Task { id, title: "Eat an apple", done: false };  // `id` is `id: id`
    log.info(f"{t.id} {t.title} {t.done}");
}
```

```text
7 Eat an apple false
```

## All fields public, always

A struct is an open data record: field visibility in a struct body is
a compile error (privacy needs construction control, which is the
struct's job — see [Classes and constructors](classes.md)). Structs
also have no `static` members.

## Methods live in the type body

A struct body declares its **fields first, then its methods**; a field
after a method diagnoses. A method is an ordinary body member —
`[marker]? [pub]? [async]? fn ..` — and the body is its one home. A
struct names its contracts on its own head (`struct Point impl
Shape`), never in an `impl I for T` block (see
[Interfaces and dispatch](interfaces.md)):

```rut
pub interface Hashable {
    fn hash(self) -> u64;
    fn eq(self, other: Self) -> bool;
}

struct Point impl Hashable {
    x: f32;
    y: f32;

    pub fn hash(self) -> u64 { .. }              // body members
    pub fn eq(self, other: Point) -> bool { .. } // the proof reads these
}
```

Methods carry real visibility — the struct rule: `pub fn` exports
cross-module, plain `fn` is module-private. `Self` spells the struct,
in signatures (`-> Self`) and the literal (`Self { x: 1, y: 2 }`)
alike:

```rut
use ink::{ Logger };

struct Counter {
    n: i32;

    pub fn new() -> Self { return Self { n: 0 }; }
    fn bump(self) -> Self { self.n += 1; return self; }
    fn value(self) -> i32 { return self.n; }
}

entry fn main() {
    let log = Logger("t");
    let c = Counter::new().bump().bump();
    log.info(f"{c.value()}");
}
```

```text
2
```

Free functions over data remain the default idiom; body methods are for
tight helpers and for the members other code observes.

Limits, exhaustively:

- **fields are always public** — no field-visibility dial (privacy
  needs construction control, which is the struct's job — see
  [Classes and constructors](classes.md));
- **construction is the literal** — `Point { x: 1, y: 2 }` everywhere
  (open literal vs struct-method-gated *is* the struct/struct
  distinction).
- A member is also a value at `Type::member`; see
  [Functions, closures, and generics](functions-closures-generics.md#member-values).

Everything else struct-shaped is allowed — `Self`, body methods, and
`[disposal]`. And the old "no destructor" limit is gone: a shared value
dies exactly when its cell's refcount reaches zero, so cleanup is one
body member away — mark a `[disposal]` member on the type and the
engine calls `dispose` at that moment (see
[Rc, dispose, and identity](rc-dispose-identity.md)).

- **No `extends`** — no base-struct constructors (`super(..)`), no method
  overriding, no `super.m()`, no `protected`.
- Code sharing is composition (hold a helper object in a field) or free
  functions; polymorphism is only the structural kind — a type used
  through an interface whose members it has (see
  [Interfaces and dispatch](interfaces.md)).
- Layout stays trivial: fields at fixed offsets — identical inside every
  cell payload (see [Reified types and layout](reified-types.md)) — no
  prefix layout, no fat pointers, and every object has exactly one
  concrete struct forever. That keeps `is` a single descriptor check.

## Interfaces and representation

- Widening a struct to an interface `I` **attaches the itable to the
  same handle** — no allocation, no copy: the interface-typed value
  aliases the record, and mutations through it are visible to every
  other handle.
- Representation: one slot per field inside the cell, in declaration
  order — primitive fields widened into their slot, composite fields as
  cell-handle slots (see [Reified types and layout](reified-types.md)).
  Recursive shapes (`next: ?Node`) are legal because composite fields
  are pointer-sized.
- Structs are for records of any size; the field table is the whole
  shape.
