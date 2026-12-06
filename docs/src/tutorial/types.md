# Structs, enums, and structs

rut has three user-defined type forms, each with one job:

- **`enum`** — a small set of named constants.
- **`struct`** — an open data record: every field public, literal
  construction everywhere.
- **`struct`** — a sealed record: private fields, construction through
  struct methods only.

A `struct` or `struct` declares its fields **and** its methods in one
body — fields first, then methods. An enum declares variants only;
its helpers are free functions. The reference pages are
[structs](../reference/structs.md),
[enums](../reference/enums.md), and
[structs and constructors](../reference/structs.md).

## Enums

An enum is a distinct named type over plain symbols. No payloads
and no computed members — where another language would use a
union of literal strings, rut uses an enum:

```rut
use ink::{ Logger };

enum Light { Green, Yellow, Red }

enum Direction { Up, Down, Left, Right }

entry fn main() {
    let log = Logger::new("enums");
    log.info(f"{Light::Green} {Direction::Left} {Direction::Right}");
}
```

```text
Green Left Right
```

Members are the enum's values and are spelled qualified:
`Light::Green`. A member is a symbol — there is no integer value
under it to read or spell.

`when` over an enum must be exhaustive — every member, or an `else`
arm (see [control flow and when](control-flow.md)). Enums render as
their member name in format strings. An enum is variants only — a
helper such as `default_color()` is an ordinary free function, not a
member (see [enums](../reference/enums.md)).

## Structs — open records

Declare with `struct`, construct with a literal — anywhere in a
function body, nested inside other literals. Construction is the
literal; there is no constructor gate:

```rut
use ink::{ Logger };

struct Point {
    x: f32;
    y: f32;
}

struct Rect {
    min: Point;
    max: Point;
}

struct Style {
    color: u32 = 0xff00ff;      // field initializer: literals may omit it
    width: f32 = 1;
}

entry fn main() {
    let log = Logger::new("structs");
    let p = Point { x: 1, y: 2 };                    // every field, by name
    let s = Style {};                                // declared initializers fill the rest
    let r = Rect { min: Point { x: 0, y: 0 }, max: p };
    log.info(f"r.max.x={r.max.x} width={s.width}");
}
```

```text
r.max.x=1 width=1
```

A literal must cover **every** field — spelled in the literal, or
covered by the field's declared initializer. Omitting a field with no
initializer is a compile error, and so is spelling a field twice (see
[structs](../reference/structs.md) for the exact diagnostics).

All fields are public, always — field visibility in a struct is a
compile error. Privacy is what structs are for. Body methods take real
visibility — `pub fn` exports cross-module, plain `fn` stays
module-private (see [structs](../reference/structs.md)).

**Structs share.** A struct value is a handle to a heap cell:
assignment, arguments, and returns all pass the handle, and a write
through any alias is visible through all of them. Any binding may
write — mutability is the default, `const` only refuses the binding's
own reassignment (and a `const` field its own, the same shallow way —
see [structs](../reference/structs.md#const-fields--the-write-gate)):

```rut
use ink::{ Logger };

struct Point { x: f32; y: f32 }

entry fn main() {
    let log = Logger::new("sharing");
    let p = Point { x: 1, y: 2 };
    let q = p;              // q and p name ONE cell
    p.x = 4;                // q.x is 4 now
    log.info(f"q.x={q.x} same cell: {q == p}");
}
```

```text
q.x=4 same cell: true
```

`==` on struct values is **cell identity** — `q == p` is true (one
cell), `p == Point { x: 4, y: 2 }` is false (a different cell). To
compare field by field, write a function.

Recursive shapes are legal — a record may name itself through a
nullable field, because `?Node` is one word:

```rut
use ink::{ Logger };

struct Node {
    value: i32;
    left: ?Node;
    right: ?Node;
}

fn count(n: ?Node) -> i32 {
    let c = 1;
    if (n!.left != nil) { c += count(n!.left); }
    if (n!.right != nil) { c += count(n!.right); }
    return c;
}

entry fn main() {
    let log = Logger::new("nodes");
    let n = Node {
        value: 1,
        left: Node { value: 2, left: nil, right: nil },
        right: nil,
    };
    log.info(f"count={count(n)}");
}
```

```text
count=2
```

The guard decides absence; the `!` reads the field — the nullable's
only peel is the assert, and inside a true guard it cannot trap.

## Classes — sealed records

A struct adds two things to a struct: module-private fields and
construction gated through struct methods. There is no outside literal —
the only way to build a struct value from outside is to call a struct
method that chooses to. (Cleanup hooks are not a struct privilege:
mark a `[disposal]` member on either shape, and the engine calls it
when the value's cell refcount reaches zero — see
[Rc, dispose, and identity](../reference/rc-dispose-identity.md).)

```rut
use ink::{ Logger };

struct Counter {
    n: i32 = 0;             // module-private — the struct's business

    pub fn new() -> Self {                 // the construction surface
        return Self { };                   // the struct-private literal
    }

    pub fn press(self) {
        self.n = self.n.wrapping_add(1);
    }

    pub fn count(self) -> i32 { return self.n; }
}

entry fn main() {
    let log = Logger::new("counter");
    let c = Counter::new();
    c.press();
    c.press();
    log.info(f"count={c.count()}");      // 2
}
```

```text
count=2
```

The pieces:

- **A struct method is just a function without `self`.** `Rect::new(w, h)`,
  `Version::parse(s)`, `Rect::from_square(s)` — any no-`self` method
  returning `Self` is a constructor. `new` is a convention, not syntax.
- **The `Self { .. }` literal is struct-private** — legal anywhere in
  the struct's own body, never outside. This is the seal.
- **Instance methods spell `self` explicitly** as the first parameter;
  every method may write (mutability is the default). A computed
  property is a method (`c.count()`).
- **Construction is validation.** A constructor is an ordinary
  function — it can check arguments and refuse:

```rut
use core::{ panic };
use ink::{ Logger };

struct Rect {
    w: f32;
    h: f32;


    pub fn new(w: f32, h: f32) -> Self {
        if (w <= 0 || h <= 0) {
            panic("Rect: negative extents");
        }
        return Self { w: w, h: h };
    }

    pub fn from_square(s: f32) -> Self {
        return Rect::new(s, s);
    }

    pub fn area(self) -> f32 { return self.w * self.h; }
}


entry fn main() {
    let log = Logger::new("rect");
    let r = Rect::new(3, 4);
    let sq = Rect::from_square(2);
    log.info(f"area={r.area()} square={sq.area()}");
}
```

```text
area=12 square=4
```

### Methods live directly in the body

A struct body spells its methods directly: the body is the type's one
member home, so there is no other surface to declare them on. The same
`pub` forms apply:

```rut
use ink::{ Logger };

struct Counter {
    n: i32;
    pub fn new() -> Counter { return Counter { n: 0 }; }
    fn bump(self) -> i32 { self.n += 1; return self.n; }
    pub fn label(self) -> str { return f"n={self.n}"; }
}

entry fn main() {
    let log = Logger::new("inline");
    let c = Counter::new();
    c.bump();
    c.bump();
    log.info(f"count={c.bump()} {c.label()}");
}
```

```text
count=3 n=3
```

A *try*-constructor answers the nullable — `nil` is a failed
validation, not a crash:

```rut
struct Version {
    pub fn parse(s: str) -> ?Version {
        // ... split "1.2" — on failure:
        return nil;
    }
}
```

**No inheritance.** There is no `extends`, no `super`, no overriding.
Code sharing is composition (hold a helper in a field) or free
functions; polymorphism is declared interfaces — a type names the
interface on its head, the next chapter.

## Visibility recap

- Struct fields: public, always.
- Class members: unannotated is module-private; `pub` exposes to
  importers (also `pub(super)`, `pub(pkg)`).
- The types themselves follow the same rule: `pub struct Box<T>` is
  importable, a bare `struct Helper` stays in its module. See
  [modules and packages](modules.md).

## Struct or struct?

Default to a struct: data in, data out, shared like every other value.
Reach for a struct when the type has rules that construction must
enforce, holds private state that outsiders must not read, or owns a
resource that needs explicit cleanup.

## Put it together

```rut
use core::{ panic };
use ink::{ Logger };

struct Counter {
    n: i32 = 0;


    pub fn new() -> Self {
        return Self { };
    }

    pub fn press(self) {
        self.n = self.n.wrapping_add(1);
    }

    pub fn count(self) -> i32 { return self.n; }
}


struct Rect {
    w: f32;
    h: f32;


    pub fn new(w: f32, h: f32) -> Self {
        if (w <= 0 || h <= 0) {
            panic("Rect: negative extents");
        }
        return Self { w: w, h: h };
    }

    pub fn from_square(s: f32) -> Self {
        return Rect::new(s, s);
    }

    pub fn area(self) -> f32 { return self.w * self.h; }
}


entry fn main() {
    let log = Logger::new("structs");
    let c = Counter::new();
    c.press();
    c.press();
    let r = Rect::new(3, 4);
    let sq = Rect::from_square(2.0f32);
    log.info(f"count={c.count()} area={r.area()} square={sq.area()}");
}
```

```text
count=2 area=12 square=4
```

Next: [interfaces and dispatch](interfaces.md).
