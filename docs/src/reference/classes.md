# Classes and constructors

`class` — the sealed record: module-private fields by default,
construction gated behind class methods, no inheritance.

## Declaration and construction

```rut
use core::{ panic };
use ink::{ Logger };

class Rect {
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

- **Classes construct through their own class methods — nothing else is
  constructible.** No outside literal exists:

  ```rut
  let r = Rect::new(3, 4);            // the one construction surface
  let v = Version::parse("1.2");      // ?Version — nil on failure
  // Rect { w: 1, h: 1 };            // ERROR: classes have no outside literal
  ```

  `new` is not special syntax — just the conventional primary-constructor
  name (`from`, `parse`, `open`, `default` are its siblings); it is an
  ordinary identifier. Try-construction returns the nullable: a class
  method `fn parse(s: str) -> ?Version` answers `nil` on failure. A
  class may designate its primary constructor with `[constructor]` —
  then the call form spells the construction too: std's `Logger("t")`
  constructs through the `[constructor]` member (the `[constructor]`
  section below).

- **The `Self { field: expr, .. }` literal is the class-private
  construction** — legal anywhere inside the class body (class methods
  and instance methods alike); the class name spells it inside the body
  too (`Rect { .. }`). The literal must initialize every field without
  an initializer — the every-field-covered law, structs and classes
  alike — and a field spelled twice is an error; field initializers
  run for omitted fields. Private
  fields are settable in the literal — inside the class body only.
  That privacy *is* the seal: outside code can build a class value only
  by calling a class method that chooses to build one.

- **No implicit default construction.** A class whose fields all have
  initializers still needs an explicit `fn new() -> Self { return
  Self {}; }` if outsiders should build it. A class with no accessible
  constructing class method is **sealed** — constructible only inside
  its own body.

- **No parameter properties**: parameters are parameters — the
  `Self { field: name }` literal makes the param→field mapping explicit.

- **`async` class methods are not woven in this build** — they parse,
  and the checker refuses one wherever it reaches it, dead or called
  (a generic async method, or one in a generic class nothing has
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

### `[constructor]` — the designated construction surface

A bracket marker designates THE member a surface binds to — the
member's name is free; the designation routes the call. Three
designated surfaces, one law:

| marker | surface | caller | signature owner | body compiled |
|---|---|---|---|---|
| `[disposal]` | cell death | the engine, at refcount zero | the engine — `(self, cx: DisposalContext)` | eagerly queued at death ([the Rc heap](rc-heap.md)) |
| `[iterable]` | `for (x of it)` | the for-of desugar | the member — its `emit` parameter fixes `E` | fused into the loop ([interfaces](interfaces.md)) |
| `[constructor]` | the call form `Type(..)` | user code | the member — its parameters fix the call's shape | byte-identical to `Point::from_xy(..)` |

`[constructor]` designates the class's construction surface — the
call form `Type(..)` binds to the one marked member:

```rut
use ink::{ Logger };

class Point {
    x: f32;
    y: f32;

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
- **One designated constructor per class, in the class body.**
  A class body declares fields first, then methods; a second
  `[constructor]` member is refused — "`Point` already carries a
  `[constructor]` member —
  `origin` and `from_xy` both designate the construction surface; at
  most one per class (`Point(..)` must lower to one member)". The
  member takes no receiver — "a `[constructor]` member takes no
  receiver — `fn <free>(..) -> Self` (the call `Type(..)` spells the
  class, not a value)" — and returns `Self` (or `?Self`): "a
  `[constructor]` member returns `Self` (or `?Self` — the
  try-construction: `Type(..)` then yields `?Type`)". An unknown
  bracket word was always refused, and the closed set now names three:
  "`[fragile]` is not a designated surface — the closed marker set is
  `[disposal]`, `[iterable]`, and `[constructor]`".
- **`?Self` is try-construction.** A constructor spelled
  `fn parse(s: str) -> ?Self` makes `Type(..)` answer `?Type` — the
  call yields the nullable, `nil` on a refused construction, exactly
  like the method call it is.
- **Newtypes never carry it** — `JsonI64(64)` is already the
  newtype's construction surface, the compiler-provided positional
  mint; there is nothing for the marker to designate. Structs and
  enums are refused too — structs construct by literal, and an enum's
  members are its own immortal singletons.
- **The seal holds.** Visibility rides the method's `pub` — an
  unannotated (module-private) constructor answers `Type(..)` only
  inside its own module. Outside, the used-class hint says so: "`Point`
  constructs through its class methods (`Point::new(..)`) — mark one
  `[constructor]` to call the class itself". Arity is the member
  call's — the refusal names the member (`Point::from_xy`).
- **Resolution order for `Name(args)`** is the layer model derived:
  the local layer answers first (a fn body's own fns), then the file
  scope, then the ambient primitive names. A class's call form sits in the
  file scope too — so a free fn named `Point` and a class `Point`
  can no longer both spell: the one-name law refuses the second
  spelling (``duplicate name `Point` — the class already declares it
  in this file``). What remains is the ladder within one name: the
  newtype mint first, then the designated constructor, then the
  error.
- **Generics ride the method-call path.** `Box(3)` infers exactly
  like `Box::of(3)` — the sugar IS the member call after resolution.
- **Named constructors stay live.** `new`, `from_square`, `parse`,
  `open`, `default` — every existing class method keeps its place;
  the marker designates one of them as the call form's target, it
  does not remove the siblings.

## Newtypes: the one-field wrapper

`class Name(Wrapped);` — the positional one-field decl. It IS an
ordinary class: exactly one field, `inner`, of the wrapped type. The
positional spelling additionally provides the constructor — the call
form `Name(value)`. An optional body follows the head and declares
**methods only** — the wrapped position is the sole field, so a field
in that body diagnoses:

```rut
pub interface JsonSerialize {
    fn encode(self, w: JsonWriter) -> nil;
}

class JsonI64(i64) impl JsonSerialize {
    pub fn encode(self, w: JsonWriter) -> nil { w.number(f"{self.inner}"); }
}
class JsonI32(i32);              // the bare wrappers keep the positional
class JsonF64(f64);              // spelling — one per wrapped type

fn dump(x: JsonSerialize, w: JsonWriter) -> nil {
    x.encode(w);                 // the interface-typed boundary
}
dump(JsonI64(64), JsonWriter::new());   // manufacture at the boundary
```

- **The wrapped type is unrestricted** — primitives, composites,
  tuples, fn types, another module's class: `class Opt(?i64);`,
  `class Pair((i32, str));`, `class Cb(fn(i32) -> str);` are all legal.
  The wrapped position is the **sole field**, never a second member
  home — that is the point. A wrapper is how a primitive or a
  third-party type gains a capability the type itself cannot carry:
  declare the wrapper, name the interface on the wrapper's head, spell
  the methods in its optional body, hand the wrapper across the
  boundary.
- **No auto-insertion, ever.** `dump(64)` is an error forever; the
  capability exists exactly where the constructor is spelled. And no
  implicit forwarding: the wrapper exposes exactly its own members —
  `inner` (the ordinary field, ordinary visibility) and the methods its
  body declares.
- **The naming law**: wrappers are named for what they wrap (`JsonI64`,
  never `JsonExt`). Per-type wrappers with type-specific bodies when
  the bodies differ; a generic wrapper covers the uniform cases:
  `class DebugWrap<T>(T);`.
- **The generic instantiation law**: a binder is determined by the
  wrapped argument when it appears there (`class Tail<T>([T]);` →
  `Tail([1, 2])` is a `Tail<i32>`), or by explicit type arguments at
  the constructor (`Converter<i32>("64")` — `class Converter<T>(str);`
  cannot infer, the binder is not in `str`). If any binder is
  undetermined, the call spells ALL binders — all-or-nothing:
  `class Pair<A, B>(i32);` accepts `Pair<i32, str>(7)`, never
  `Pair<i32>(7)`.
- **The third-party adapter** (the orphan case, dissolved):
  `class TheirJson(TheirType) impl JsonSerialize { pub fn encode(self,
  w: JsonWriter) -> nil { .. } }` — the wrapper's head names the
  contract and its body spells the member; the wrapped type gains
  nothing. Consumers manufacture `TheirJson(x)` from their own
  modules; the newtype flag rides the class's surface row like the
  class itself does.
- A braced class — even one with a single `inner` field — has no call
  construction of its own: the positional spelling is what provides
  the newtype's constructor, and a braced class gains the call form
  only by designating a `[constructor]` member (above). A newtype
  itself never carries the marker — its mint already IS `Name(v)`;
  everything else stays sealed.

At runtime the construction mints a real cell: the wrapper is a value
like every class.

## Methods: explicit `self`

- **The receiver is explicit.** An instance method spells its receiver
  as the first parameter — `fn add(self, x: i32, y: i32)` — and the
  body reads fields through `self`. A method that mutates just writes
  through `self`: mutation is the default, gated only by the caller's
  const opt-out (a `const` binding refuses its own reassignment, never
  the write-through — see
  [Modules and visibility](modules-and-visibility.md)).
- A method **without** a `self` parameter is a **class method** —
  invoked on the class itself (`Rect::new(..)`, `Self.new(..)` inside
  the body). Presence or absence of `self` is the whole distinction.
  Class methods are ordinary functions: they validate, default,
  cache, register, or hand out singletons.
- **A computed property is a method** (`c.count()`), and a settable one
  takes an argument (`c.set_count(n)`). One member kind, one call
  convention.
- **Static fields** are declared `static name: T = init;` in the class
  body, with the same visibility forms as fields.
- A member is also a value at `Type::member`; see
  [Functions, closures, and generics](functions-closures-generics.md#member-values).

## Member visibility

Members follow the same visibility forms as declarations (see
[Modules and visibility](modules-and-visibility.md)): an unannotated
field or method is **module-private**; `pub`, `pub(super)`, `pub(pkg)`
expose it to the form's audience. The construction surface
is therefore explicit: `pub fn new(..)` builds; unannotated members
stay the class's own business within its module.

## Reference semantics and equality

A class value is a **heap cell handle** like every non-primitive (see
[By-reference and nullable](by-reference-and-nullable.md)):
assignment shares, mutation is visible through aliases. `==` is cell
identity; field-wise comparison is an interface you write for it.

## No inheritance

- **No `extends` for classes** — no base-class constructors
  (`super(..)`), no method overriding, no `super.m()`, no `protected`.
- Code sharing is composition (hold a helper object or struct in a
  field) or free functions; polymorphism is only the declared kind —
  a type used through an interface its head names (see
  [Interfaces and dispatch](interfaces.md)).
- Layout stays trivial: fields at fixed offsets — identical inside every
  cell payload (see [Reified types and layout](reified-types.md)) — no
  prefix layout, no fat pointers, and every object has exactly one
  concrete class forever. That keeps `is` a single descriptor check.
