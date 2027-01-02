# Functions, closures, and generics

Function declarations, anonymous closures, and monomorphized generics
with admission-only bounds.

**One keyword.** `function` spells every function form — a named
declaration (`function add(..) { .. }`), an anonymous closure
(`function (..) { .. }`), and the function type `function(P..) -> R`.
No other word is a keyword: `lambda`, `fn`, `def`, and `func` are
ordinary identifiers. There is one function type, admitting both a named
function and a closure, and every function value is a closure object.

**Top-level functions are capture-free.** A module-level `function` never
captures: the module `const`s it references are compile-time constants
(inlined at the use) and other top-level functions are direct calls or
canonical values — none of these is a capture. Its value is therefore a
plain function pointer — a zero-capture closure object — while a closure
expression nested inside it is still a closure expression and captures
its enclosing locals normally (see the capture law under
[Closures](#closures)).

## Functions

```rut
import { Logger } from "ink";

function add(a: int32, b: int32) -> int32 {
    return a + b;
}

offer function main() {
    let log = Logger::new("t");
    let v = add(2, 3); log.info(f"{v}");
}
```

```text
5
```

- Parameters are `name: Type`; they are mutable like any `let` —
  `function step(p: Point)` may write the caller's object (see
  [Modules and visibility](modules-and-visibility.md)).
- A function without a result arrow returns `nil`; `return;` (or
  falling off the end) is its return.
- A function WITH a result arrow must return on every path: a body
  that can fall off the end diagnoses — `missing return: 'f' is
  '-> string' but a path reaches the end of the body`, naming the
  function and its arrow — instead of handing the caller a
  never-written value. Ending the body in a **tail** — the last
  expression, no `;` (the block value law) — is the implicit return
  and counts: the analysis sees `return`, a value-producing body
  tail (including a tail `when` expression, just like `if`),
  `break`/`continue`, an `if`/`else` whose arms both return or
  produce the tail, an exhaustive `when` whose arms all return, and a
  `while (true)` with no `break` bound to it (the scan-loop shape);
  dead statements after a `return` are still just dead code. The same
  law covers the closure block form.
- Methods are functions in a type's body: the first parameter spelled
  `self` makes it an instance method; absence of `self` makes it a
  struct method (see [Structs and records](structs.md)).
- `offer function` publishes a function to the embedder (see
  [Modules and visibility](modules-and-visibility.md)); `async function`
  declares a suspending function (see [Async and await](async.md)).
- Function types are first-class: `function apply(f: function(int32) -> int32, v: int32) -> int32`.
- **Signature names are unique.** Each function, method, or lambda
  signature declares each parameter at most once and each generic
  parameter at most once — a repeat fails at the declaration, at the
  second occurrence, with `` duplicate parameter `a` on `f` `` /
  `` duplicate generic parameter `T` on `f` `` (a method's owner is
  `<Type>.<method>`, a lambda's is `lambda`). Local shadowing inside the
  body is a separate lexical layer and stays legal (see
  [The name laws](modules-and-visibility.md#the-name-laws)).

## Member values

Every inherent member is a value at `Type::member`, whether or not it
spells `self`. An instance member's value takes the receiver as its first
parameter; a struct method's takes only its declared parameters.
`bar.g(s)` and `Bar::g(bar, s)` are the same application — the receiver is
evaluated first, cell values share (nothing copies), and the member's own
body runs. The call spelling is sugar: it compiles to a direct call, never
through a materialized value.

```rut
import { Logger } from "ink";

struct Tally { n: int32;

    public function of(n: int32) -> Self { return Self { n: n }; }
    public function plus(self, k: int32) -> int32 { return self.n + k; }
}


function apply(f: function(Tally, int32) -> int32, t: Tally, k: int32) -> int32 { return f(t, k); }

offer function main() {
    let log = Logger::new("t");
    let t = Tally::of(1);
    let f = Tally::plus;                       // function(Tally, int32) -> int32
    let v = f(t, 2); let v2 = apply(Tally::plus, t, 3); let v3 = t.plus(4); log.info(f"{v} {v2} {v3}");
}
```

```text
3 4 5
```

- A member value is a function pointer: copyable, no captures, no bound
  receiver. There is no `bar.g` value spelling — `bar.g` is a field
  access; write `Bar::g` or call it.
- Concrete at the site: a generic struct spells its arguments on the head
  (`Box::<int32>::get`), or takes them from the expected `function` type's receiver
  slot (`let f: function(Box<int32>) -> int32 = Box::get;`). An unspelled generic
  diagnoses with the fix.
- A generic member's value spells its type arguments with the turbofish:
  `Bar::put::<int32>` is a `function(Bar, int32) -> int32` value, and
  `Bar::put::<int32>(b, v)` is the same call. An unspelled generic member
  value diagnoses with the spelling hint (`Bar::put` is generic — spell
  the type arguments (`Bar::put::<..>`)).
- `async` members have a value too: the value's return type is `Future<T>`
  (the call site awaits the result).
- Interface members are signatures, not bodies: there is nothing to
  point at.

## Closures

The closure spelling is the **anonymous function** — the keyword-headed
`function (params) -> T { ... }` (or `function (params) { ... }` when it
returns `nil`), with a block body. It mints a closure value and obeys the
capture law below:

```rut
import { Logger } from "ink";

offer function main() {
    let log = Logger::new("t");
    let add = function (a: int32, b: int32) -> int32 { return a + b; };
    let area_of = function (r: float32) -> float32 {
        let sq = r * r;
        return sq * 3.14159265float32;
    };
    let inc: function(int32) -> int32 = function (x: int32) -> int32 { return x + 1; };
    let v = add(1, 2); let v2 = area_of(1); let v3 = inc(1); log.info(f"add={v} area={v2} inc={v3}");
}
```

```text
add=3 area=3.1415927 inc=2
```

- A named function and a closure share the one keyword `function` and
  the one type `function(P..) -> R`: an anonymous function inhabits the
  function type directly and is interchangeable with a named function at
  every boundary.
- A closure is keyword-headed: bare `(` in expression position is always
  grouping or a tuple, never a closure.
- **Identity**: function values compare by object identity. A named
  function (or member) value is **one canonical zero-capture closure
  object per function and per type instantiation** — so `add == add`,
  `let f = add; f == add`, and `f() == f()` (where `f` returns `z`) are
  `true`; `Tally::plus == Tally::plus`, `id::<int32> == id::<int32>`, and
  `tag::<int32> != tag::<string>` (for a `function tag<T>() -> int32`)
  are `true` — distinct instantiations with the same function type are
  distinct objects. `id::<int32>` and `id::<int64>` have **different
  function types**, so they are not comparable with `==` at all —
  equality requires equal operand types. A **closure expression**
  mints a **fresh object per evaluation**, so `g() != g()` (where `g`
  returns `z()`) and `mk() != mk()` are `true`. Matching code or captures
  do not make two closure objects equal, and a named function's object
  never equals a closure expression's object of the same type. A copy
  aliases the same object (`let k = h`), and `?function(..)` follows `?T`.
- **The capture law**: primitives, `nil`, and `function` values copy — a
  captured scalar is the closure's own slot, and reassigning it inside
  the closure never moves the original. Ref-headed values (records,
  arrays, `string`/`bytes`, `?T`, enums) cross as handles: writes
  through the captured handle reach the shared cell, and so does a
  whole-value REASSIGNMENT — a captured-and-reassigned binding is
  promoted to a hidden shared-slot cell, so both frames stay linked
  for the binding's whole scope (a stash-then-reassign, a reassign
  inside the closure, and the `for..of` loop variable — one binding
  reassigned per iteration, its reassignment gated by the header's
  `const` opt-out — all follow this one law). Refcounting keeps
  captures alive; a closure is itself a shared cell value.

```rut
import { Logger } from "ink";

function add(x: int32) -> int32 { return x + 1; }
function tag<T>() -> int32 { return 0; }
function z() -> function() -> int32 { return function () -> int32 { return 1; }; }
function f() -> function() -> function() -> int32 { return z; }
function g() -> function() -> int32 { return z(); }

offer function main() {
    let log = Logger::new("identity");
    let alias = add;
    let named_same = add == add;                 // true — one canonical object
    let alias_same = alias == add;               // true — the same object
    let canonical = f() == f();                  // true — z as a value is canonical
    let fresh = g() != g();                      // true — each z() mints a new object
    let mixed = add != (function (x: int32) -> int32 { return x + 1; });
    let tag_same = tag::<int32> == tag::<int32>;      // true — one object per instantiation
    let tag_distinct = tag::<int32> != tag::<string>; // true — distinct instantiations, same fn type
    log.info(f"named={named_same} alias={alias_same} canonical={canonical} fresh={fresh} mixed={mixed} tag_same={tag_same} tag_distinct={tag_distinct}");
}
```

```text
named=true alias=true canonical=true fresh=true mixed=true tag_same=true tag_distinct=true
```

## Generics

```rut
import { Logger } from "ink";

function first<T>(xs: [T], fallback: T) -> T {
    if (xs.length() == 0) { return fallback; }
    return xs[0];
}

offer function main() {
    let log = Logger::new("t");
    let head = first([10, 20], -1);      // first::<int32>   — monomorphized
    let name = first(["a", "b"], "?");   // first::<string>   — separate instance
    let head_fn = first::<int32>;        // the explicit instantiation's value
    let v = head_fn([10, 20], -1);
    log.info(f"{head} {name} {v}");
}
```

```text
10 a 10
```

- **Generics monomorphize at compile time**: each instantiation emits
  its own typed code. `T` infers from the arguments; explicit type
  arguments are spelled with turbofish `::<...>` at value call sites —
  free calls (`first::<int32>(xs, -1)`), method calls
  (`self.st.get::<T>(self)`), static calls (`map::<string, int32>::new()`),
  and record literals (`map::<string, int32>{ "a": 1 }`) — and at named
  function or member values too (`let f = id::<int32>;`,
  `Bar::put::<int32>`). Type positions keep
  `<...>` (`let xs: [int32] = ...;`, `Box<int32>`).
- Interface-typed arguments are ordinary arguments: a `T` instantiated at an
  interface type becomes a handle slot, implementing no interface and
  satisfying no bound.
- **Generic parameters are unconstrained by default** — you cannot call
  methods on a bare `T`. Pass values in, take an `I`-typed parameter,
  or spell the bound (`T requires I`).
- **Generic parameters are unique per declaration** — a repeated name in
  the generic list fails at the declaration with
  `` duplicate generic parameter `T` on `f` ``.
- There are no const-generic user parameters. The engine's declared
  surfaces fix
  their shapes (`[T]` is one type; lengths are runtime values).

### Inline bounds — `requires`

```rut
gparam := Ident ('requires' bound)?
bound := Type ('|' Type)*
```

`function f<T requires A | B>(x: T)` — an **admission-only** bound on function,
method, and struct generic parameters (struct and interface generic
parameters reject `requires`):

- The bound gates which instantiations compile: enforcement is at every
  substitution-completing site (free-function calls, method instantiation,
  method enqueue). A failing instantiation diagnoses with the
  bound spelled out — "`boolean` does not satisfy `T` requires `int32 |
  string`".
- Members may be concrete type names (satisfied by exact type
  identity), aliases (expanded first — see
  [Type aliases and union bounds](type-aliases.md)), a single interface
  (admitted only when the type's head names it — the declaration is
  read where `T` is chosen), or a **type union** of concrete
  names/aliases. An interface member inside a union spelling is invalid —
  an interface bound stands alone.
- **Interface-typed values satisfy nothing**: a `T` instantiated at an
  interface type fails any bound — only a concrete type whose head
  names the interface admits.
- A non-union bound **proves the widening**: the body may widen a
  `T`-typed value into a bound-interface-typed slot
  (`let w: Labeled = x;`), but gains no method calls on bare `T`.
- A **union bound** carries the whole-bound contract: a method call on
  a union-bounded value requires **every** member to provide the method
  — even a member that is never actually instantiated. Dispatch is
  untouched: each instantiation still binds the concrete member's own
  method.
- Bounds may reference the item's other generics:
  `function hold<T, U requires [T]>(x: U)`.
- Generic **structs** take bounds on their parameters — the bound
  records on the struct descriptor and admits every instantiation:
  `export struct Slot<T requires int32 | int64> { .. }` — the same admission
  law as a function's `requires`.
