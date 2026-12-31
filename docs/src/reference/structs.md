# Structs and records

`struct` is rut's one user-defined record: fields and methods in one body,
visibility on every member, reference semantics, no inheritance. It is
the only record declaration.

## Declaration

A struct body declares its **fields first, then its methods**; a field
after a method diagnoses. There is no `implement` block: `implement` is an ordinary
identifier, not a grammar word (see
[Interfaces and dispatch](interfaces.md)).

```rut
import { Logger } from "ink";

struct Rect {
    public w: float32;
    public h: float32;

    public function area(self) -> float32 { return self.w * self.h; }
}

offer function main() {
    let log = Logger::new("t");
    let r = Rect { w: 3, h: 4 };
    let v = r.area(); log.info(f"area={v}");
}
```

```text
area=12
```

`Self` names the struct inside its body, in signatures (`-> Self`) and in
the record literal (`Self { .. }`) alike. `Self` is a type spelling and
the `Self { .. }` literal head only — never a value reference; write
`self` for the receiver or the struct's own name for associated members
(`Rect::new(..)`, not `Self::new(..)`).

Names are unique within the declaration: a field declared twice in the
same struct is an error at the second entry — `` duplicate field `a` on
`S` `` — in addition to the literal's own duplicate rule below. Struct
method names, struct generic parameters, and each method's parameters
follow the same declaration-uniqueness law (see
[The name laws](modules-and-visibility.md#the-name-laws)).

## Field visibility is the seal

Fields carry the ordinary visibility dial (see
[Modules and visibility](modules-and-visibility.md)):

| Form | Meaning |
|---|---|
| *(unannotated)* | file-private — visible in the declaring file only; **the default** |
| `public` | crosses with the type — visible anywhere the struct is |
| `public(pkg)` | visible in every file of this package |
| `const` | the **write gate** — not reassignable after construction; orthogonal to visibility, so `public const` spells both (see [Const fields](#const-fields--the-write-gate)) |

A record is **open** when all its fields are visible at the site that
builds a literal, and **sealed** there otherwise. The seal is field
visibility — there is no second record kind and no type-kind flag:

- Inside the declaring file every private field is visible, so
  `Self { .. }` and module-internal construction keep working.
- Another file of the same package sees `public(pkg)` fields, not private
  ones.
- Across packages only `public` fields are visible.

A sealed struct constructs through its struct methods; an open struct
offers both the literal and any construction methods it declares.

## The record literal

`Name { field: expr, .. }` builds a record:

- Fields may be given in any order, by name.
- **The every-field-covered law**: a literal must cover **every** field
  — spelled in the literal, or covered by the field's declared
  initializer (`tag: string = "..."`). Omitting a field that has no
  initializer is a compile error — ``missing field `b` in the `P`
  literal (the every-field-covered law)``. There is no silent zero-fill.
- A field declared twice in the struct body is an error — `` duplicate
  field `a` on `S` `` — and a field spelled twice in a literal is a
  compile error — ``duplicate field `a` in the `P` literal`` — there is
  no last-wins at either site.
- An omitted field with an initializer takes it; `{}` with
  all-initialized fields is legal.
- **Field-init shorthand**: a bare field name takes its value from the
  like-named binding in scope — `Name { x, y }` is exactly
  `Name { x: x, y: y }`.

```rut
import { Logger } from "ink";

struct Point { public x: int32; public y: int32; }
struct Style { public color: uint32 = 0xff00ff; public width: float32 = 1; }
struct Rect { public min: Point; public max: Point; }

offer function main() {
    let log = Logger::new("t");
    let q = Point { x: 9, y: 9 };
    let s = Style {};                     // the declared initializers fill the fields
    let r = Rect { min: Point { x: 0, y: 0 }, max: q };  // max shares q's cell
    let color2 = s.color; let v = r.max.x; log.info(f"{color2} {v}");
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
a caller-visible gap in the shape.

Spelling a literal the site cannot see diagnoses, naming the first
invisible field in declaration order:

```text
struct `Point` is sealed here — field `_sealed` is not visible; a record literal needs every field visible (construct through `Point`'s struct methods)
```

Inside the struct's own module the same literal is clean. That privacy is
the seal: outside code builds a sealed value only by calling a struct
method that chooses to build one.

## Every-field-covered and initializers

Field initializers run for omitted fields. A struct is **sealed at a
site** exactly when not every field is visible there — never because of
which methods it declares. A struct whose fields are all visible at the
site is open and needs no constructor at all.

```rut
import { Logger } from "ink";

struct Task { public id: int32; public title: string; public done: boolean }

offer function main() {
    let log = Logger::new("sh");
    let id = 7;
    let t = Task { id, title: "Eat an apple", done: false };  // `id` is `id: id`
    let id2 = t.id; let title2 = t.title; let done2 = t.done; log.info(f"{id2} {title2} {done2}");
}
```

```text
7 Eat an apple false
```

Field initializers cross with the struct: a literal in another package
that omits an initialized field runs that field's initializer body,
specialized for the struct's type arguments. The initializer is part of
the struct's declaration, not the caller's code, and every field still
has to be visible for the literal itself to be legal.

## Const fields — the write gate

A field spelled `const` is **not reassignable after construction** —
the const law extends from bindings to members: one keyword, one law.
`const` on a field means what `const` on a binding means — the direct
write lane refuses, writes through stay legal (the binding law lives
in [By-reference and nullable](by-reference-and-nullable.md)):

```rut
import { Logger } from "ink";

struct Counter {
    public const step: int32 = 1;   // the initializer is the one writer
    public hits: int32 = 0;         // ordinary mutable field

    public function bump(self) -> nil {
        self.hits += self.step;   // legal: hits is written, step is READ
        // self.step += 1;        // REFUSED: cannot reassign `Counter.step` — a `const` field is not reassignable
    }
}

offer function main() {
    let log = Logger::new("t");
    let c = Counter { };       // legal: the declared initializers fill both fields
    c.hits = 10;               // legal: hits is not const
    c.bump();
    // c.step = 2;             // REFUSED — the gate is absolute, inside and outside, own module and foreign
    let hits2 = c.hits; let step2 = c.step; log.info(f"hits={hits2} step={step2}");
}
```

```text
hits=11 step=1
```

**Construction is the one writer.** A const field receives its value
exactly where the record is built — from the field's declared
initializer (`step` above) or from the literal that spells it. A const
field with no initializer obeys the every-field-covered law like any
other: every literal must spell it, and spelling it is that literal's
one write. No method — the struct's own included — ever writes one:
the gate is absolute, never module-relative, so the body's
`self.step += 1` and the site's `c.step = 2` refuse identically:

```text
cannot reassign `Counter.step` — a `const` field is not reassignable
```

`P.x` names the owner type and the field.

The gate is **shallow** — reassignment of the field itself, nothing
else. A const field holding a composite value is still a shared cell
(see [By-reference and nullable](by-reference-and-nullable.md)):
writes THROUGH it stay legal, and only rebinding the field refuses:

```rut
struct Log {
    public const lines: [string];    // the FIELD is const; the array is the payload

    public function add(self, s: string) -> nil {
        self.lines.push(s);    // legal: a write THROUGH the field, not a reassign of it
        // self.lines = [ ];   // REFUSED: the direct write lane
    }
}
```

Constness rides the field's carried export row, beside its
visibility, so a foreign package's direct write refuses with the same
message:

```rut
// package A: export struct Config { public const retries: int32 = 3; }
// package B: cfg.retries = 5;   // REFUSED — the carried row answers, same message
```

## Methods

- **The receiver is explicit.** An instance method spells its receiver
  as the first parameter — `function add(self, x: int32)` — and the body reads
  fields through `self`. A method that mutates just writes through
  `self`: mutation is the default, gated only by the caller's `const`
  opt-out (a `const` binding refuses its own reassignment, never the
  write-through — see [Modules and visibility](modules-and-visibility.md)).
- A method **without** a `self` parameter is a **struct method** —
  invoked on the struct itself (`Rect::new(..)`; inside the body spell
  the struct name too — `Rect::new(..)`, not `Self::new(..)`). Presence
  or absence of `self` is the whole distinction.
  Struct methods are ordinary functions: they validate, default, cache,
  register, or hand out singletons.
- **A computed property is a method** (`c.count()`), and a settable one
  takes an argument (`c.set_count(n)`). One member kind, one call
  convention.
- A member is also a value at `Type::member`; see
  [Functions, closures, and generics](functions-closures-generics.md#member-values).

Methods take the member dial — `public function` crosses with the type,
`public(pkg) function` is visible in every file of this package, and plain
`function` is file-private:

```rut
import { Logger } from "ink";

struct Counter {
    public n: int32;

    public function new() -> Self { return Self { n: 0 }; }
    function bump(self) -> Self { self.n += 1; return self; }
    public function value(self) -> int32 { return self.n; }
}

offer function main() {
    let log = Logger::new("t");
    let c = Counter::new().bump().bump();
    let v = c.value(); log.info(f"{v}");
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
import { panic } from "builtin";
import { Logger } from "ink";

struct Rect {
    w: float32;
    h: float32;

    public function new(w: float32, h: float32) -> Self {   // construction VALIDATES — it is
        if (w <= 0 || h <= 0) {            // just a function
            panic("Rect: negative extents");
        }
        return Self { w: w, h: h };
    }

    public function from_square(s: float32) -> Self {   // named constructors are siblings
        return Rect::new(s, s);
    }

    public function area(self) -> float32 { return self.w * self.h; }
}

offer function main() {
    let log = Logger::new("t");
    let r = Rect::from_square(3);
    let v = r.area(); log.info(f"area={v}");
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
  `function new(..) -> Self { return Self { field: value }; }` for outsiders
  to build it. An open record needs
  nothing: its literal is the construction surface, so `Style {}`
  already builds it.
- **Try-construction returns the nullable**: a struct method
  `function parse(s: string) -> ?Version` answers `nil` on failure.
- **No parameter properties**: parameters are parameters — the
  `Self { field: name }` literal makes the param→field mapping explicit.
- **`async` struct methods are ordinary methods whose body may
  `await`** — they compile like any method, and they run like any
  async body: called directly, dispatched through an interface, and
  across packages ([async](async.md)). A dead async method compiles
  clean — the ordinary dead-code law covers it: a private member is a
  dead-code root, an exported one roots beside its struct, and a
  generic async method's body compiles where an instantiation is met.

## The call form — none

A struct has NO call form. `Type(..)` refuses — locally, through a
module path, and across a used module's exports — because both spellings that
ever armed it are gone: v31 retires the `[constructor]` designation,
and the one-construction law retires the newtype's positional mint.
The refusal names the two surviving construction surfaces:

```text
`Point` is not callable — construct through a struct method (`Point::new(..)`) or a record literal (`Point { .. }`) where every field is visible
```

A struct constructs through its struct methods (`Point::new(..)`,
`Rect::from_square(..)`, `Version::parse(..)`) or a record literal
(`Point { .. }`) where every field is visible. A bare (non-call) type
name stays an error too: the construction surface is the method, never
the name.

- **The one-name law.** A free function named `Point` and a struct `Point`
  cannot both spell in one file: the one-name law refuses the second
  (`duplicate name ` + "`Point`" + ` — the struct already declares it in this file`).
  No call form competes with a function because there is no call form.
- **Named constructors are the surface.** `new`, `from_square`, `parse`,
  `open`, `default` — every struct method keeps its place; the member
  call IS the construction (`Point::new(..)`), and its arity/visibility
  laws are the ordinary member call's.
- **Try-construction returns the nullable**: a struct method
  `function parse(s: string) -> ?Version` answers `nil` on failure.
- **No parameter properties**: parameters are parameters — the
  `Self { field: name }` literal makes the param→field mapping explicit.

## The one-field wrapper

A wrapper is an ordinary one-field struct: field `inner`, of the
wrapped type, plus a struct-method constructor (`public function new(v: T) ->
Self`) when construction is the published API — one shape grammar, one
construction path:

```rut
import { Logger } from "ink";

struct Meters {
    inner: int64;

    public function new(v: int64) -> Self { return Self { inner: v }; }
    public function label(self) -> string { let inner2 = self.inner; return f"{inner2}m"; }
}
struct RawId { inner: int32; }      // where only the module builds it,
                                  // no constructor method is needed

offer function main() {
    let log = Logger::new("wrap");
    let m = Meters::new(64);      // construct at the boundary
    log.info(m.label());
}
```

```text
64m
```

- **The wrapped type is unrestricted** — primitives, composites,
  tuples, function types, another module's struct: `?int64`, `(int32, string)`,
  `function(int32) -> string` are all legal field types. The field is the **sole
  member home** for the wrapped value — that is the point. A wrapper is
  how a primitive or a third-party type gains a capability satisfaction
  can't reach: declare the wrapper, spell the methods in its body,
  hand the wrapper across the boundary.
- **No auto-insertion, ever.** `Meters(64)` is a call-form error forever;
  the capability exists exactly where the constructor method is spelled.
  And no implicit forwarding: the wrapper exposes exactly its own
  members — `inner` (the ordinary field, ordinary visibility) and the
  methods its body declares.
- **The naming law**: wrappers are named for what they wrap (`Meters`,
  never `MetersExt`). Per-type wrappers with type-specific bodies when
  the bodies differ; a generic wrapper covers the uniform cases:
  `struct DebugWrap<T> { inner: T; }`.
- **The generic instantiation law**: a constructor method's binders
  come from explicit type arguments or the expected type — never from
  the argument's shape (`DebugWrap::<Point>::new(p)` — spell ALL binders
  or none; `let w: DebugWrap<int32> = DebugWrap::new(9)` takes them from
  the annotation). An undetermined binder refuses with the
  annotate-the-binding diagnostic, exactly like a generic function call.
- **The third-party adapter** (the orphan case, dissolved):
  `struct TheirWrap { inner: TheirType; }` plus a body method hands
  THEIR type the capability — consumers manufacture `TheirWrap::new(x)`
  from other files; the `public` method crosses on the struct's
  export row like the struct itself does.

At runtime the construction builds a real cell: the wrapper is a value
like every struct.

## Reference semantics and equality

A struct value is a **heap cell handle** like every non-primitive (see
[By-reference and nullable](by-reference-and-nullable.md)):
assignment, argument passing, and returning share the cell, and a
mutation through any alias is visible through all of them.

```rut
import { Logger } from "ink";

struct Point { public x: int32; public y: int32; }

offer function main() {
    let log = Logger::new("t");
    let p = Point { x: 1, y: 2 };
    let q = p;                       // SHARE: q and p name one cell (O(1))
    p.x = 4;                         // q.x is 4 now — sharing is the law
    let x2 = q.x; log.info(f"{x2}");
}
```

```text
4
```

Writing is gated by the const laws (see
[Modules and visibility](modules-and-visibility.md)): field stores are
legal through any `let` binding — the binding's `const` opts out,
refusing only the binding's own reassignment, never the write-through,
and a `const` field refuses its own reassignment the same way (see
[Const fields](#const-fields--the-write-gate)).
Parameters are
mutable like any `let`: `function nudge(pt: Point)` may write the caller's
point; `function length(pt: Point) -> float64` promises not to, and returns a
fresh record instead.

`==` on two record values compares by **cell identity** — two bindings
are equal exactly when they name the same cell; two records built from
equal fields are not equal. Field-wise comparison is a function you
write, or an interface-shaped contract of your own (see
[By-reference and nullable](by-reference-and-nullable.md#--identity-for-cells-content-for-text) and
[Interfaces and dispatch](interfaces.md)).

Recursive shapes (`next: ?Node`, trees, lists) are legal: composite
fields and elements are pointer-sized handle slots.

## Methods live in the type body

A struct body declares its **fields first, then its methods**; a field
after a method diagnoses. A method is an ordinary body member —
`[public]? [async]? function ..` — and the body is its one home. A
struct names its contracts on its own head (`struct Point implement
Shape`), never in a separate `implement I for T` form (see
[Interfaces and dispatch](interfaces.md)):

```rut
export interface Hashable {
    function hash(self) -> uint64;
    function eq(self, other: Self) -> boolean;
}

struct Point implement Hashable {
    x: float32;
    y: float32;

    public function hash(self) -> uint64 { .. }              // body members
    public function eq(self, other: Point) -> boolean { .. } // the proof reads these
}
```

Methods carry the member dial: `public function` crosses with the type,
`public(pkg) function` is visible in every file of this package, and plain
`function` stays private to the file. `Self` spells the struct,
in signatures (`-> Self`) and the literal (`Self { x: 1, y: 2 }`)
alike:

```rut
import { Logger } from "ink";

struct Counter {
    n: int32;

    public function new() -> Self { return Self { n: 0 }; }
    function bump(self) -> Self { self.n += 1; return self; }
    function value(self) -> int32 { return self.n; }
}

offer function main() {
    let log = Logger::new("t");
    let c = Counter::new().bump().bump();
    let v = c.value(); log.info(f"{v}");
}
```

```text
2
```

Free functions over data remain the default idiom; body methods are for
tight helpers and for the members other code observes.

Limits, exhaustively:

- **fields and methods take the member dial** — `public` crosses with
  the type, `public(pkg)` is visible in every file of this package, and
  unannotated is file-private (see
  [Field visibility is the seal](#field-visibility-is-the-seal));
- **construction is the literal where every field is visible, or a
  struct method when the record is sealed** — a literal is legal iff
  every field is visible at the site; a struct with any field invisible
  there constructs through its own struct methods (`Point { x: 1, y: 2 }`
  for an open record, `Rect::new(3, 4)` for a sealed one).

Everything else struct-shaped is allowed — `Self` and body methods. A
shared value is torn down inline when its cell's refcount reaches zero —
weak boxes null first, then its ref-typed fields release through the
iterative worklist ([the Rc heap](rc-heap.md)); there is no destructor
hook. Identity and equality semantics are covered in
[Rc and identity](rc-identity.md).

- **No `extends`** — no base-struct constructors (`super(..)`), no method
  overriding, no `super.m()`, no `protected`.
- Code sharing is composition (hold a helper object in a field) or free
  functions; polymorphism is only the structural kind — a type used
  through an interface whose members it has (see
  [Interfaces and dispatch](interfaces.md)).
- Layout stays trivial: fields at fixed offsets — identical inside every
  cell payload (see [Reified types and layout](reified-types.md)) — no
  prefix layout, no fat pointers, and every object has exactly one
  concrete struct forever. That keeps the type question a single table
  lookup.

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
