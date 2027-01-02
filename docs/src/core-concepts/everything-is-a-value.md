# Everything is a value

rut's type system has one spine: **every name binds a value**, and there
are exactly two ways a value can exist. Primitives and `function` values are
*immediate* — moved by copying their bits. Every other type is a
*cell* — a heap object whose **handle** is what gets copied. That single
split explains assignment, parameter passing, equality, and why
`bytes` builds a divergent copy only through `bytes::concat(a, b)`.

## The two regimes

| | immediate | cells |
|---|---|---|
| types | `uint8..uint64`, `int8..int64`, `float32`, `float64`, `boolean`, `function` values | `string`, `bytes`, struct records, `[T]` arrays, enums, interface objects, `opaque` boxes, `?T` boxes, closures' captured cells |
| assignment | copies the bits | copies the handle (O(1)) |
| mutation | n/a — write the variable | visible through every alias |
| `==` | by value | `string`/`bytes`: by content; function values and everything else: identity |

> **Function values.** Every function value is a closure object. A named
> function's value is one canonical closure object per function and type
> instantiation, so `add == add`, `let f = add; f == add`, and
> `tag::<int32> == tag::<int32>` are `true`; generic instantiations are
> named with `::<...>` (`id::<int32>`), and distinct instantiations of the
> same function type are distinct objects (`tag::<int32> != tag::<string>`),
> while instantiations with different function types are not
> `==`-comparable. A closure expression mints a fresh object per
> evaluation, so `g() != g()` and `mk() != mk()` are `true`. Closure
> objects compare by identity — see
> [Rc and identity](../reference/rc-identity.md).

There is no third regime. No type is "sometimes copied, sometimes
shared": a struct value never silently deep-copies, a `string` never
silently aliases. The regime is a property of the *type*, known at
compile time, and the compiler emits the right move for it.

## Sharing is the law for cells

`let b = a` on any cell type is one handle move: the new binding retains
the cell, the old binding releases it. Passing a million-element array
to a function retains once. A loop binding iterates the *stored*
elements, not copies of them.

```rut
import { Logger } from "ink";

struct Point { public x: float32; public y: float32 }

offer function main() {
    let log = Logger::new("values");
    let p = Point { x: 1, y: 2 };
    let q = p;          // q and p name ONE cell
    p.x = 4;            // q.x is 4 now — sharing is the law
    let x2 = q.x; log.info(f"q.x = {x2}");   // read through the other alias
}
```

```text
q.x = 4
```

Mutation through an alias is visible through all of them, in both
directions. What gates *writing* is the const-binding rule — a `const`
binding refuses its own reassignment (`x = ...`), while writes through
the value (`p.x = 3`) stay legal, shallow by design — never the sharing
itself. Sharing is always safe: a handle keeps its referent alive, so
nothing dangles, and there is no borrow checker because there are no
loans.

If you want a value that aliases nothing, you build one: a literal, a
constructor, a copy of the fields you need. The one materializing op is
`bytes::concat(a, b)` — the fresh owned join, both operands' octets
copying out (`bytes::from(a)` copies its array too). There is no generic
`clone`: a divergent
value of any other type is unreachable by construction, which is what
makes aliasing something you can reason about locally.

## `?T` — the nullable

Absence is `nil` on a nullable type, spelled as a prefix on the type:
`?T` is "a `T` or `nil`". `?` applies to the type term that follows, so
`[?T]` is an array of nullables while `?[T]` is a nullable array, and
`??T` chains (one `?` layer per `!`).

The coercions are asymmetric — **`T → ?T` boxes, implicit, cannot
fail; `?T → T` happens ONLY through the postfix assert `e!`** — one
`?` layer per `!`. The box is a fresh one-slot cell that *aliases* the
value's cell — boxing a record shares it, boxing a primitive copies
its bits. The peel is never implicit: a nullable reads through the
assert — `u!.name`, `u!.m(..)`, `u![i]` — and a `nil` operand traps
`NilDeref` at the `!`'s own site.

```rut
import { Logger } from "ink";

struct User { public id: int64; public name: string }

function lookup(id: int64) -> ?User {
    if (id == 7) { return User { id: 7, name: "ada" }; }
    return nil;             // a miss is nil, nothing else
}

offer function main() {
    let log = Logger::new("values");
    let u = lookup(7);                // ?User
    let v = u!.name; log.info(f"u.name = {v}");  // the assert — traps HERE if nil
    let missing = lookup(8);
    let v2 = missing == nil; log.info(f"miss is nil: {v2}");   // guard where absence is expected
}
```

```text
u.name = ada
miss is nil: true
```

A `nil` reaching an assert traps (`NilDeref`) at the `!` — never a
silent read, and the trap site is marked in the source: `grep '!'`
over a program is the complete list of its nil-trap sites. Guard with
`u == nil` where absence is expected — the guard idiom is
`if (u != nil) { let user = u!; .. }`: inside a true guard the assert
cannot trap, but the compiler does not prove it (no flow typing). A
miss is `nil` and nothing else: a lookup that finds nothing returns
`?V`, and callers compare against `nil`.

## `==` is honest about the regime

- Primitives compare **by value**.
- `string` compares **by content** (codepoints); `bytes` by octets.
- Everything else — records, tuples, and closure objects included —
  compares **by identity**: two bindings are equal exactly when they name
  the same cell. A named function's value is one canonical closure object
  (`add == add`, `let f = add; f == add`), while a closure expression
  mints a per-evaluation object (`g() != g()`, `mk() != mk()`) — see
  [Rc and identity](../reference/rc-identity.md).
- An optional `?T` is exactly `T | nil`: `nil` equals only `nil`, and
  two present values compare as their `T` does.

Identity is the only equality full sharing can defend: two separately
built `[1, 2]` arrays are two cells, so `[1,2] == [1,2]` is `false`.
The same holds for records — `P { x: 1 } == P { x: 1 }` is `false`; the
field-wise compare is a loop you write where content is the contract.
The one place identity quietly behaves
like value equality: enum variants are immortal singletons, so
`Flavor::Sour == Flavor::Sour` is `true`.

## The answer channel: a pair

There is no exception type. Failures are data in
the second element of a record — `(value, err)` — with one documented
convention:

- an **empty err plus a value** is success;
- an **empty err plus `nil`** means "not found";
- a **non-empty err** means "failed".

```rut
import { decode_utf8_lossy } from "builtin";
import { Logger } from "ink";

function parse_hex(s: string) -> (bytes, string) {
    if (s.length() % 2 != 0) {
        return (bytes::zeroed(0), "hex: odd-length input");
    }
    let n = s.length() / 2;
    let buf: [uint8] = [0uint8; n];
    for (let i = 0; i < n; i += 1) {
        let hi = hex_digit(s.code_at(i * 2));
        let lo = hex_digit(s.code_at(i * 2 + 1));
        if (hi < 0 || lo < 0) {
            return (bytes::zeroed(0), "hex: not a digit");
        }
        buf[i] = ((hi * 16) + lo) as uint8;
    }
    return (bytes::from(buf), "");       // (data, "") on success
}

function hex_digit(c: uint32) -> int64 {
    if (c >= 48 && c <= 57) { return (c - 48) as int64; }   // '0'..'9'
    if (c >= 97 && c <= 102) { return (c - 87) as int64; }  // 'a'..'f'
    return -1;
}

offer function main() {
    let log = Logger::new("values");
    let (raw, err) = parse_hex("4869");
    if (err != "") { log.info(f"err: {err}"); return; }   // propagate
    let v = decode_utf8_lossy(raw); let v2 = raw.length(); log.info(f"ok: {v} ({v2} bytes)");
    let (raw, err) = parse_hex("486");
    if (err != "") { log.info(f"err: {err}"); }           // the failure channel
}
```

```text
ok: Hi (2 bytes)
err: hex: odd-length input
```

The pair destructure in return position is free — the compiler fuses the
mint away — so this shape costs nothing on hot paths. At the host
boundary the same pair crosses field by field, which makes
`offer function -> (?T, err)` the standard answer a Rust embedder reads.

## Consequences you feel day to day

- **Reassignment is cheap.** Moving containers around — returning them,
  storing them, restructuring them — is handle traffic, not payload
  traffic. Algorithms that churn records and arrays pay aliasing, not
  copying.
- **Loop variables share elements; the binding is one variable.** A
  `for (let x of xs)` loop hands you the stored element: the loop
  variable is mutable like any `let`, and a `const` header opts out —
  refusing the body's reassignment of `x`, never the write-through.
  A `let` loop variable's writes mutate the sequence. The loop
  variable is ONE binding reassigned per
  iteration — `for..of` is sugar for a `while`-shaped loop, and the
  capture law treats it like any other ref-headed binding.
- **Containers of primitives stay flat.** A growable `[int32]` is a packed
  `int32` buffer; the nullable-element array `[?int32]` stores raw payloads
  with a one-byte nil tag — no per-element heap box.
- **Erasure is a box.** `opaque(v)` mints an erasure box; recovery is
  `opaque::downcast::<T>(o)`, checked against the runtime type. See
  [reified types](reified-types.md) and the reference on
  [`opaque`](../reference/opaque.md).

The memory machinery under all of this — refcounts, deterministic
inline teardown, weak references — is the next chapter's subject:
[memory](memory.md). The exact rules live in the reference on
[by-reference and nullable](../reference/by-reference-and-nullable.md).
