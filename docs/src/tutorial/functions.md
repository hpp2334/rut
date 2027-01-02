# Functions, closures, and generics

Functions are declared with `function`, values can be functions, and generic
functions monomorphize at compile time — each instantiation gets its
own specialized code. The details live in
[the reference on functions, closures, and generics](../reference/functions-closures-generics.md).

## Declaring functions

Parameter and return types are always written. A function whose return
type is omitted returns nothing:

```rut
import { Logger } from "ink";

struct Point { x: float32; y: float32 }

function swap(xs: [int32], a: int32, b: int32) {
    let t = xs[a];
    xs[a] = xs[b];
    xs[b] = t;
}

function length(pt: Point) -> float64 {
    return ((pt.x * pt.x + pt.y * pt.y) as float64).sqrt();
}

offer function main() {
    let log = Logger::new("fns");
    let xs = [1, 2, 3];
    swap(xs, 0, 2);
    let v = xs[0]; let v2 = length(Point { x: 3, y: 4 }); log.info(f"first={v} length={v2}");
}
```

```text
first=3 length=5
```

Parameters are mutable by default: `function step(p: Point)` may write
through `p` — and because non-primitive values share, that means the
caller's value. There is no const parameter in v1; to refuse a write,
pass a copy (a primitive already is one).

Recursion works as expected — functions are visible in their own
bodies, and mutual recursion within a module needs no forward
declaration.

A named declaration and an anonymous closure both spell the one keyword
`function` — so does the function type `function(P..) -> R`; `lambda`,
`fn`, `def`, and `func` are ordinary identifiers. A named function's
value is one canonical object (`add == add` and `let f = add; f == add`
are `true`), while a closure expression mints a fresh object per
evaluation (`g() != g()`, `mk() != mk()`).

## Anonymous functions

The closure spelling is an anonymous `function` with a block body — the
same `function` keyword as a named declaration. A closure expression is a
fresh object on every evaluation: storing it in a variable aliases that
object (`let k = h; h == k`), while two evaluations are unequal. There is
no arrow shorthand — every closure states its parameter and return
types, which is what lets it inhabit a first-class `function` type:

```rut
import { Logger } from "ink";

offer function main() {
    let log = Logger::new("closures");
    let add = function (a: int32, b: int32) -> int32 { return a + b; };

    let area_of = function (r: float32) -> float32 {
        let sq = r * r;
        return sq * 3.14159265float32;
    };

    add(1, 2);          // call it like any function
    let v = add(1, 2); let v2 = area_of(1); log.info(f"add={v} area={v2}");
}
```

```text
add=3 area=3.1415927
```

Function types are written `function(P..) -> R` and appear anywhere a type
does:

```rut
import { Logger } from "ink";

function apply(f: function(int32) -> int32, v: int32) -> int32 {
    return f(v);
}

offer function main() {
    let log = Logger::new("fns");
    let double = function (x: int32) -> int32 { return x * 2; };
    let v2 = apply(double, 21); log.info(f"apply={v2}");
}
```

```text
apply=42
```

Closures capture the enclosing bindings — a closure body sees and can
use the locals around it, including after the enclosing function would
have returned, because captured cells stay alive as long as the
closure does. The capture law has two halves: primitives (and `nil`
and `function` values) copy — the closure gets its own slot, and a reassign
inside the closure never moves the original — while everything
ref-headed (an array, a struct, `string`, `?T`, …) crosses as a handle to
the same cell. That second half includes whole-value reassignment: a
captured binding that is reassigned — either frame — shares its slot
with the closure, so both sides always see the current value:

```rut
import { Logger } from "ink";

offer function main() -> nil {
    let log = Logger::new("cap");
    let xs: [int32] = [];
    xs.push(1);
    let len = function() -> int32 { return xs.length(); };
    let ys: [int32] = [];
    ys.push(9); ys.push(9);
    xs = ys;                       // a rebind the closure sees
    let v = len(); log.info(f"len={v}");      // 2 — the closure shares the slot
}
```

## Generics

A generic function declares type parameters in angle brackets. Each
concrete instantiation is compiled separately (monomorphized), so
generics cost nothing at runtime:

```rut
import { Logger } from "ink";

function first<T>(xs: [T], fallback: T) -> T {
    if (xs.length() == 0) {
        return fallback;
    }
    return xs[0];
}

offer function main() {
    let log = Logger::new("generics");
    let head = first([10, 20], -1);      // first::<int32> — inferred
    let name = first(["a", "b"], "?");   // first::<string> — a separate instance
    log.info(f"head={head} name={name}");
}
```

```text
head=10 name=a
```

`T` is inferred from the arguments; you rarely spell `first::<int32>(..)`
explicitly. A generic function also has a value once you spell its
instantiation — `let head_fn = first::<int32>;` has type
`function([int32], int32) -> int32`, and `head_fn(xs, -1)` is the same
call. The value is one canonical object per instantiation
(`head_fn == first::<int32>`), and a bare generic value name diagnoses
with the spelling hint (`first` is generic — spell the type arguments
(`first::<..>`)). Two rules to know:

- A bare `T` has **no methods** — you cannot call anything on a value
  whose type is just `T`. Pass concrete values in, spell an interface
  bound (`T requires Labeled`), or take an interface-typed parameter
  (next chapter).
- A *user generic struct* is an ordinary type in parameter position:
  `struct Box<T> { v: T; }` instantiates as `Box<int32>`, and a function
  may take `Box<int32>` concretely or `Box<T>` under its own generic
  binder. The sequence itself needs no struct — use `[T]` directly, as
  `sum(xs: [int32])` does below.

### `requires` bounds

An inline `requires` bound gates which instantiations compile:

```rut
import { Logger } from "ink";

interface Labeled {
    function label(self) -> string;
}

struct Tag implement Labeled { id: int32;

    public function label(self) -> string { let id2 = self.id; return f"tag-{id2}"; }
}


function name<T requires Labeled>(x: T) -> string {
    let w: Labeled = x;     // the bound proves this widening
    return w.label();
}

offer function main() {
    let log = Logger::new("bounds");
    log.info(name(Tag { id: 7 }));
}
```

```text
tag-7
```

The bound is *admission-only*: it checks at each call site that the
concrete type's head names the named interface (or that it matches a
union of type names), and it
proves a `T`-typed value may be used as that interface type — it does not
put methods on `T` itself. Union bounds admit any member:

```rut
function kind<T requires Ridge | Trench>(x: T) -> string { .. }
```

JSON's entries take the type directly with no bound — `encode_json<T>(v: T)`
and `decode_json<T>(s: string)` — see
[the packages](packages.md); a custom wire shape opts in by naming
`OverriddenJsonCodec` on its type head, not by a bound. Bounds and
unions are covered fully in
[the reference on type aliases and union bounds](../reference/type-aliases.md).

## Free functions are the default idiom

rut's structs and structs can carry methods in their own bodies (see
[structs, enums, and structs](types.md)), but the everyday shape is
still small data plus free functions over it:

```rut
import { Logger } from "ink";

struct Point { x: float32; y: float32 }

function nudged(pt: Point) -> Point {
    return Point { x: pt.x + 1, y: pt.y };
}

offer function main() {
    let log = Logger::new("free-fns");
    let p = nudged(Point { x: 2, y: 5 });
    let x2 = p.x; let y2 = p.y; log.info(f"p.x={x2} p.y={y2}");
}
```

```text
p.x=3 p.y=5
```

Reach for methods when something is genuinely *the receiver's*
behavior, and for the members other code observes through interfaces —
everything else is a plain function.

## Put it together

```rut
import { Logger } from "ink";

function first<T>(xs: [T], fallback: T) -> T {
    if (xs.length() == 0) {
        return fallback;
    }
    return xs[0];
}

function sum(xs: [int32]) -> int32 {
    let total = 0;
    for (let x of xs) {
        total += x;         // the loop binds int32 — no assert
    }
    return total;
}

offer function main() {
    let log = Logger::new("closures");
    let add = function (a: int32, b: int32) -> int32 { return a + b; };
    let area_of = function (r: float32) -> float32 {
        let sq = r * r;
        return sq * 3.14159265float32;
    };
    let v = add(1, 2); let v2 = area_of(1); let v3 = sum([1, 2, 3]); log.info(f"add={v} area={v2} sum={v3}");

    let head = first([10, 20], -1);       // first::<int32> — monomorphized
    let name = first(["a", "b"], "?");    // first::<string> — separate instance
    log.info(f"head={head} name={name}");
}
```

```text
add=3 area=3.1415927 sum=6
head=10 name=a
```

Next: [structs, enums, and structs](types.md).
