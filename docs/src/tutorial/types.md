# Structs, enums, and records

rut has two user-defined type forms, each with one job:

- **`enum`** — a small set of named constants.
- **`struct`** — a record: fields and methods in one body, shared by
  reference, with the member visibility dial on every field and method.

A `struct` or `enum` declares its members in one body — a struct lists
fields first, then methods. An enum declares variants only; its helpers
are free functions. The reference pages are
[structs](../reference/structs.md),
[enums](../reference/enums.md), and
[construction through struct methods](../reference/structs.md#construction-through-struct-methods).

## Enums

An enum is a distinct named type over plain symbols. No payloads
and no computed members — where another language would use a
union of literal strings, rut uses an enum:

```rut
import { Logger } from "ink";

enum Light { Green, Yellow, Red }

enum Direction { Up, Down, Left, Right }

offer function main() {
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

## Structs — records

Declare with `struct`, construct with a literal when every field is
visible at the site — anywhere in a function body, nested inside other
literals. Fields and methods take the member dial: unannotated is
file-private, `public` crosses with the type, `public(pkg)` is
package-wide. Construction is the literal where every field is visible;
there is no constructor gate:

```rut
import { Logger } from "ink";

struct Point {
    public x: float32;
    public y: float32;
}

struct Rect {
    public min: Point;
    public max: Point;
}

struct Style {
    public color: uint32 = 0xff00ff;   // field initializer: literals may omit it
    public width: float32 = 1;
}

offer function main() {
    let log = Logger::new("structs");
    let p = Point { x: 1, y: 2 };                    // every field, by name
    let s = Style {};                                // declared initializers fill the rest
    let r = Rect { min: Point { x: 0, y: 0 }, max: p };
    let v = r.max.x; let width2 = s.width; log.info(f"r.max.x={v} width={width2}");
}
```

```text
r.max.x=1 width=1
```

A literal must cover **every** field — spelled in the literal, or
covered by the field's declared initializer. Omitting a field with no
initializer is a compile error, and so is spelling a field twice (see
[structs](../reference/structs.md) for the exact diagnostics).

Field visibility is the seal on the literal: an unannotated field is
file-private, `public` is visible wherever the struct is, and
`public(pkg)` is visible in every file of the package. A record literal
is legal iff every field is visible at the site; a record with any
field invisible there is sealed and constructs through its own struct
methods. Body methods take the same member dial — `public function`
crosses with the type, `public(pkg) function` is package-wide, plain
`function` stays file-private (see [structs](../reference/structs.md)).

**Structs share.** A struct value is a handle to a heap cell:
assignment, arguments, and returns all pass the handle, and a write
through any alias is visible through all of them. Any binding may
write — mutability is the default, `const` only refuses the binding's
own reassignment (and a `const` field its own, the same shallow way —
see [structs](../reference/structs.md#const-fields--the-write-gate)):

```rut
import { Logger } from "ink";

struct Point { x: float32; y: float32 }

offer function main() {
    let log = Logger::new("sharing");
    let p = Point { x: 1, y: 2 };
    let q = p;              // q and p name ONE cell
    p.x = 4;                // q.x is 4 now
    let x2 = q.x; log.info(f"q.x={x2}");
}
```

```text
q.x=4
```

`==` on struct values compares by **cell identity** — two bindings are
equal exactly when they name the same cell; two records built from equal
fields are not equal (see
[by-reference and nullable](../reference/by-reference-and-nullable.md#--identity-for-cells-content-for-text)).
To compare field by field, write a function
(`function same(a: Point, b: Point) -> boolean { return a.x == b.x && a.y == b.y; }`).

Recursive shapes are legal — a record may name itself through a
nullable field, because `?Node` is one word:

```rut
import { Logger } from "ink";

struct Node {
    value: int32;
    left: ?Node;
    right: ?Node;
}

function count(n: ?Node) -> int32 {
    let c = 1;
    if (n!.left != nil) { c += count(n!.left); }
    if (n!.right != nil) { c += count(n!.right); }
    return c;
}

offer function main() {
    let log = Logger::new("nodes");
    let n = Node {
        value: 1,
        left: Node { value: 2, left: nil, right: nil },
        right: nil,
    };
    let v = count(n); log.info(f"count={v}");
}
```

```text
count=2
```

The guard decides absence; the `!` reads the field — the nullable's
only peel is the assert, and inside a true guard it cannot trap.

## Sealed records — construction through struct methods

A struct is sealed at a site when not every field is visible there: an
unannotated field is file-private (and `public(pkg)` is package-only),
so outside code cannot spell the literal — the only way to build the
value is to call a struct method that chooses to. (Cleanup is not a
special hook: a type that owns a resource exposes an ordinary method and
the caller invokes it explicitly — cells tear down inline at their last
release, with no user death hook; see
[Rc and identity](../reference/rc-identity.md).)

```rut
import { Logger } from "ink";

struct Counter {
    n: int32 = 0;             // file-private — the struct's business

    public function new() -> Self {                 // the construction surface
        return Self { };                   // legal here: every field is visible
    }

    public function press(self) {
        self.n = self.n.wrapping_add(1);
    }

    public function count(self) -> int32 { return self.n; }
}

offer function main() {
    let log = Logger::new("counter");
    let c = Counter::new();
    c.press();
    c.press();
    let v = c.count(); log.info(f"count={v}");      // 2
}
```

```text
count=2
```

The pieces:

- **A struct method is just a function without `self`.** `Rect::new(w, h)`,
  `Version::parse(s)`, `Rect::from_square(s)` — any no-`self` method
  returning `Self` is a constructor. `new` is a convention, not syntax.
- **The `Self { .. }` literal follows the same visibility law** — legal
  anywhere every field is visible, including anywhere in the struct's
  own body; when a field is not visible outside, the literal is sealed
  there.
- **Instance methods spell `self` explicitly** as the first parameter;
  every method may write (mutability is the default). A computed
  property is a method (`c.count()`).
- **Construction is validation.** A constructor is an ordinary
  function — it can check arguments and refuse:

```rut
import { panic } from "builtin";
import { Logger } from "ink";

struct Rect {
    w: float32;
    h: float32;


    public function new(w: float32, h: float32) -> Self {
        if (w <= 0 || h <= 0) {
            panic("Rect: negative extents");
        }
        return Self { w: w, h: h };
    }

    public function from_square(s: float32) -> Self {
        return Rect::new(s, s);
    }

    public function area(self) -> float32 { return self.w * self.h; }
}


offer function main() {
    let log = Logger::new("rect");
    let r = Rect::new(3, 4);
    let sq = Rect::from_square(2);
    let v = r.area(); let v2 = sq.area(); log.info(f"area={v} square={v2}");
}
```

```text
area=12 square=4
```

### Methods live directly in the body

A struct body spells its methods directly: the body is the type's one
member home, so there is no other surface to declare them on. The same
`public` forms apply:

```rut
import { Logger } from "ink";

struct Counter {
    n: int32;
    public function new() -> Counter { return Counter { n: 0 }; }
    function bump(self) -> int32 { self.n += 1; return self.n; }
    public function label(self) -> string { let n2 = self.n; return f"n={n2}"; }
}

offer function main() {
    let log = Logger::new("inline");
    let c = Counter::new();
    c.bump();
    c.bump();
    let v = c.bump(); let v2 = c.label(); log.info(f"count={v} {v2}");
}
```

```text
count=3 n=3
```

A *try*-constructor answers the nullable — `nil` is a failed
validation, not a crash:

```rut
struct Version {
    public function parse(s: string) -> ?Version {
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

- Struct fields and methods share the member dial: unannotated is
  file-private; `public` crosses with the type; `public(pkg)` is
  package-wide.
- A record literal is legal iff every field is visible at the site;
  otherwise construct through a struct method.
- The types themselves follow the item dial: `export struct Box<T>` /
  `export(pkg) struct Box<T>` is importable, a bare `struct Helper`
  stays in its file. See [modules and packages](modules.md).

## Open or sealed?

Default to a struct with visible fields: data in, data out, shared like
every other value. Reach for a sealed record when the type has rules
construction must enforce, holds private state that outsiders must not
read, or owns a resource that needs explicit cleanup.

## Put it together

```rut
import { panic } from "builtin";
import { Logger } from "ink";

struct Counter {
    n: int32 = 0;


    public function new() -> Self {
        return Self { };
    }

    public function press(self) {
        self.n = self.n.wrapping_add(1);
    }

    public function count(self) -> int32 { return self.n; }
}


struct Rect {
    w: float32;
    h: float32;


    public function new(w: float32, h: float32) -> Self {
        if (w <= 0 || h <= 0) {
            panic("Rect: negative extents");
        }
        return Self { w: w, h: h };
    }

    public function from_square(s: float32) -> Self {
        return Rect::new(s, s);
    }

    public function area(self) -> float32 { return self.w * self.h; }
}


offer function main() {
    let log = Logger::new("structs");
    let c = Counter::new();
    c.press();
    c.press();
    let r = Rect::new(3, 4);
    let sq = Rect::from_square(2.0float32);
    let v = c.count(); let v2 = r.area(); let v3 = sq.area(); log.info(f"count={v} area={v2} square={v3}");
}
```

```text
count=2 area=12 square=4
```

Next: [interfaces and dispatch](interfaces.md).
