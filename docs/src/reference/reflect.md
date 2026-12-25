# Reflection — builtin::reflect

`builtin::reflect` is a read-only view of the program's own
tables: the type table (shape, fields, visibility dials, labels), the
heap's cells, the declaration-filled interface rows. There is no second
metadata table and nothing registers at runtime — every door reads what
the compiler already produced. It is the machinery json's walker is built from: encode
walks a value's `public` fields, decode builds one back (see
[core and the swappable packages](stdlib.md)).

## The manifest gate

Reflection reads the whole table, so the capability is opt-in per
package: a pkg imports `builtin::reflect` only where its **own** manifest
declares it. A `use` line without the declaration refuses at name
resolution, and the diagnostic names the fix:

```jsonc
{
  "name": "inspector",
  "builtin": { "reflect": true }
}
```

```text
`builtin::reflect` is not in scope — declare `builtin: { reflect: true }` in rut.jsonc
```

The key is a **participation contract with two ends, one spelling**.
`builtin: { reflect: true }` means "this package participates in the
reflect capability" — and the engine's own manifest carries the same
line: builtin (the engine core) declares the capability in its own
`rut.jsonc`, which is what makes `reflect` the gated module at all.
For the provider, the line names the gated surface; for a taker, the
same spelling grants the import right. The capability is reviewable as
a manifest diff on both ends, and every export row of the gated module
names its capability — the importing package's own manifest answers
whether it takes it; no lane re-derives it from the path spelling.

The declaration lives at the import, and it does not travel: json
declares the capability because its walker imports `builtin::reflect`,
while a package that merely uses json declares nothing — being
reflected **by** json is not using reflect. The gate is a
source-compile gate only: it never rides the wire, so a compiled
bundle that already carries reflect calls works for every consumer.

The static type question next door stays **ungated**:
`builtin::ty::is_same_type<T, U>()` needs no declaration, because it
reads no table — the answer folds at compile time
(see [Reified types and layout](reified-types.md)). Two doors, one
rule: the door guards reading the program's tables; questions the
compiler can answer on types alone never needed one.

## Encode and decode — the standard shape

Most programs meet reflection through json's entries, where the
standard shape is entirely automatic:

```rut
import { decode_json, encode_json } from "json";
import { Logger } from "ink";

struct Point {
    public x: i32;
    public y: i32;
}

offer function main() {
    let log = Logger::new("json");
    let (s, e) = encode_json(Point { x: 1, y: 2 });
    if (e != nil) { return; }
    let (q, e2) = decode_json<Point>(s!);
    if (e2 != nil) { return; }
    log.info(f"{s!} back={q!.x},{q!.y}");
}
```

```text
{"x":1,"y":2} back=1,2
```

The walker's shape knowledge is the reflection's kind walk:

- A record encodes as an object — its `public` fields, in declaration
  order — and decodes the same way. Unknown keys refuse
  (`WrongType`), and every non-optional field must appear
  (a missing field refuses; a missing `?T` field decodes as `nil`).
- An enum encodes as its member's name string and decodes by matching
  the text against the declaration's members.
- `?T` encodes `null` when nil; JSON `null` decodes to `nil`.
- Numbers follow the reader's policy: the expected type decides the
  grammar (`i64` takes integer lexemes only; `f64` two tiers, best
  effort beyond exact).
- Depth caps at 128 in both directions; `bytes` have no JSON spelling.

## Containers, maps, and sets

Containers are engine primitives, and the walker rides them directly —
no wrapper, no interface, no bound:

```rut
import { decode_json, encode_json } from "json";
import { Logger } from "ink";

enum Shade { Lite, Dark }

struct Row {
    public name: str;
    public shade: Shade;
    public note: ?str;
}

offer function main() {
    let log = Logger::new("json");
    let ages: map<str, i32> = map<str, i32>{ "ada": 36, "bob": 25 };
    let tags: map<str, nil> = map<str, nil>{ "red": nil, "blue": nil };
    let (m, e1) = encode_json(ages);
    let (t, e2) = encode_json(tags);
    let (r, e3) = encode_json(Row { name: "wall", shade: Shade::Dark, note: nil });
    if (e1 != nil || e2 != nil || e3 != nil) { return; }
    log.info(f"{m!} | {t!} | {r!}");
    let (back, e4) = decode_json<map<str, nil>>(t!);
    if (e4 != nil) { return; }
    let n = back!.len();
    log.info(f"tags={n}");
}
```

```text
{"ada":36,"bob":25} | ["red","blue"] | {"name":"wall","shade":"Dark","note":null}
tags=2
```

- `[T]` encodes and decodes as a JSON array.
- A `map<K, V>` encodes as an object over the legal key shapes
  (`str`, `i64`, `u64`, `bool`); decode parses the key text back per
  the declared key type. A duplicate key answers last-writer-wins.
- **A set is `map<K, nil>`**, and it travels as the keys' JSON array —
  the only shape with no value column (see
  [Primitive types](primitive-types.md#keyed-tables--mapk-v)).
- `bytes` keys and `bytes` values refuse: there is no JSON spelling.

## The Value view

Declaring the gate opens the surface itself. A `Value` is a view box
over a rut value — minted from a static value, read by kind, field,
and recovery; it never adopts an erased `opaque` box:

```rut
import { reflect } from "builtin";

struct Point { public x: i32; public y: i32; }

function inspect(p: Point) -> ?i32 {
    let v = reflect::Value::of<Point>(p);  // the view box (the static type is spelled)
    let t = v.ty();                     // the type-identity handle ("Point")
    if (v.kind() != reflect::Kind::Struct) { return nil; }
    let fx = v.field(0);                // field 0 (x) — the key is a position
    if (fx == nil) { return nil; }
    return fx!.get<i32>();              // exact recovery: the field is declared i32
}
```

Read doors answer `nil`/`false` on a miss — reflection never traps.
The full surface:

| door | answers |
|---|---|
| `Value::of<T>(v)` / `Value::of_nil()` | a view of a static value / of `nil` |
| `reflect::type_of<T>() -> Type` | the type-identity handle (the gate's entry) |
| `v.ty()` / `v.kind()` | the value's `Type` / its `Kind` (`Struct`, `Array`, `Map`, `Enum`, …) |
| `v.field(i) -> ?Value` | field `i`'s sub-view (declaration order; non-`public` → `nil`) |
| `v.set_field(i, x) -> bool` | the one write door — parent-addressed; a const field refuses |
| `v.len()` / `v.at(i)` / `v.entries()` | `[T]` and `map` reads: count, element, the birth-order pairs |
| `v.is_nil()` / `v.unwrap()` | `?T` and `opaque` views |
| `v.get_enum_member() -> ?str` | the enum member's name (non-Enum → `nil`) |
| `v.get<T>() -> ?T` | the typed recovery door (below) |
| `Value::of_struct(t, fields)` | total construction: every field, declaration order, all `public` |
| `Value::of_array(t, elems)` / `of_map(t, pairs)` | build the containers back |
| `Value::of_enum_member(t, i)` / `of_opt(t, v)` | build an enum member / box a `?T` |

`Type` is the identity handle the queries hang on:

| door | answers |
|---|---|
| `t.name()` | the display name — `"Point"`, `"map<str, i32>"` |
| `t.eq(other)` | the identity comparison (a `Value` never compares with `==`) |
| `t.field_count()` / `field_name(i)` / `field_type(i)` / `field_visible(i)` | the record's fields — names and types are not secrets, the dial answers |
| `t.member_count()` / `member_name(i)` | the enum's members |
| `t.elem()` / `t.key_type()` / `t.val_type()` | `?T`'s payload, `[T]`'s element, `map<K, V>`'s columns |
| `t.dispatch(iface, m, args) -> ?Value` | an interface **static** method, run by declaration (json's decode dispatch) |

Keys are positions everywhere — a field index, a member ordinal, a
type handle. Names are a read-only projection (`str` only ever
leaves): turning a name into a position is the consumer's own loop
over `field_name`/`member_name`, which is exactly what json's key
matching does.

## The public face

Reflection's read face is the `public` face. A field that is not `public`
never reads: `v.field(i)` answers `nil`, `v.set_field(..)` answers
`false`, and `Value::of_struct` refuses to build the record. The dial
itself stays answerable — `field_count`/`field_name`/`field_type`
still list a hidden field (names and types are not secrets), and
`field_visible(i)` reports it. A struct whose fields are all hidden
encodes as `{}` and refuses to decode: there is no visible shape to
construct.

## Const fields — literals may omit, reflection may not

One asymmetry, stated once. At a literal site a field with a declared
initializer may be omitted — the initializer fills it
(see [Structs and records](structs.md)). Reflection cannot ride that
lane: the compiled shape carries the field's **const bit, never the
initializer's value**, so the view and the constructor are total.

```rut
import { reflect } from "builtin";

struct Step {
    public const def: i32 = 4;
    public hits: i32;
}

function build() -> ?Value {
    let t = reflect::type_of<Step>();
    let v = reflect::Value::of_struct(t, [reflect::Value::of<i32>(4), reflect::Value::of<i32>(0)]);
    //            ^^^^^^ total: both fields, declaration order — `def` included
    let short = reflect::Value::of_struct(t, [reflect::Value::of<i32>(0)]);
    let _ = short;                       // nil — a literal may omit, reflection may not
    return v;
}
```

The write gate holds on the view side: `v.set_field(0, ..)` on the
const field answers `false` (construction was its one write), while
the ordinary field writes. json aligns with the total law — every
non-optional field must appear in the document, const fields included.

## Recovery — one door, two halves

`v.get<T>()` is the only typed recovery door, and one question covers
both shapes:

```rut
import { reflect } from "builtin";

export interface Shape {
    function area(self) -> f64;
}

export struct Circle implement Shape {
    public r: f64;
    public function area(self) -> f64 { return 3.14159 * self.r * self.r; }
}

function dispatch_area(v: reflect::Value) -> ?f64 {
    let s = v.get<Shape>();             // the declaration half: implement on the head
    if (s == nil) { return nil; }
    return s!.area();                   // the ordinary interface call
}
```

- **`T` concrete** — the value's effective type must be exactly `T`:
  an `i32` box answers `get<i32>()` and `nil` to `get<i64>()` (no
  family widening), and the read pierces an interface seal — a `Shape`
  slot still holds the `Circle` cell, so `get<Circle>()` hits.
- **`T` an interface** — the declaration decides: non-nil exactly when
  the value's type names the interface on its head. The fills are
  declaration-driven (`fill ≡ declaration`), so a pair answers even if
  no site ever boxed the value as that interface
  (see [Reified types and layout](reified-types.md)).

A miss answers `nil` — nothing else, and never a trap. Dispatching
through the recovered value is the language's own `CallI`; the static
half (an interface **static** method, where the caller holds only the
`Type`) is `t.dispatch(iface, m, args)`.

## Calls walk the language, not reflection

Reflection is data; behavior goes through the type system. A method
needs no reflect door: `Counter::add` **is** a function value (the
receiver is the first argument), and from a view the road is
recover-then-call — `v.get<Counter>()!` and the ordinary `c.add(2)`, or
`v.get<Shape>()` for the interface dispatch. There is no
`invoke`, no `construct`, and no method enumeration: async and generic
members refuse at their spelling with the language's own diagnostics
(a member value of an async or generic method does not exist).

Building an enum member from a name is the same shape: loop
`t.member_name(i)` to find the ordinal, then
`Value::of_enum_member(t, i)` — the name-to-position walk is the
consumer's, the position is the door's key.

## The compiler's own word

The identity **value** has no public spelling: `__builtin_typeof T`
is the compiler's internal word (a raw id), spellable only inside
`builtin`. User code asks the two questions instead —
`builtin::ty::is_same_type<T, U>()` (ungated, a folded constant) or
`reflect::type_of<T>()` (behind the gate, the `Type` handle whose
`eq` compares identities). See
[Reified types and layout](reified-types.md) for the static half.
