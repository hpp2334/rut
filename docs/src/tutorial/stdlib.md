# The standard library

The standard library splits in two. **`core`** is the only true
standard — a lib package whose source depends on the engine's
`core_host` host package, auto-offered to every compilation unit. Its
*ambient* half is the name prelude — exactly the primitive items:
the primitives and their members, in scope in every
compilation unit, no `use` needed. Everything a program *calls* —
`panic`, the `str`↔`bytes` codec fns,
`capture_stacktrace` — plus every opt-in struct is core's `pub`
surface, **import-gated**: it
resolves only through `use core::{ .. }`. Everything else is a set of
**swappable packages** shipped in the toolchain tree — a program that
wants one says so: a `use` line in the source and the package's
`deps` row in its `rut.jsonc` ([project
structure](../reference/project-structure.md)). Any of them can be
replaced wholesale; the engine knows none of their names.

The reference page is [core and the swappable packages](../reference/stdlib.md).

## What's always there (`core`)

### Reporting and bugs

```rut
use core::{ panic };

panic("Rect: negative extents");       // abort with a message
```

`assert` is not a built-in — a package that wants one writes the helper
over `panic` ([bugs, not flow](errors.md#panic-for-bugs-not-for-flow)):

```rut
use core::{ panic };

fn assert(c: bool, m: str) { if (!c) { panic(m); } }
assert(total == expected, "checksum"); // abort when false
```

### Integer safety ladder

Every integer width carries compiler-lowered methods. Plain `+`/`-`/`*`
trap on overflow; these never do:

```rut
use ink::{ Logger };

entry fn main() {
    let log = Logger::new("ladder");
    let v: u8 = 250;
    v = v.wrapping_add(10);            // 4 — two's-complement wrap
    let over = 200u8.checked_add(100); // (44, false) — .1 false = escaped
    let sat = 200u8.saturating_add(100); // 255 — clamp at the bounds
    log.info(f"v={v} over=({over.0}, {over.1}) sat={sat}");
}
```

```text
v=4 over=(44, false) sat=255
```

`checked_*` answers `(T, bool)`; `.0` holds the wrapped bits either
way. Pick per call site: a checksum wraps, a length checks.

### `str` members

```rut
use core::{ encode_utf8 };
use ink::{ Logger };

entry fn main() {
    let log = Logger::new("str");
    let s = "héllo rut";
    log.info(f"len={s.len()} first={s.code_at(0)}");
    log.info(f"at1={s.code_at(1)} octets={encode_utf8(s).len()}");
    log.info(f"view={s.slice(6, 9)}");
    let head: str = "héllo";
    log.info(f"starts={s.starts_with(head)}");
    let joined = str::join(["rut", "runs"]);
    log.info(f"joined={joined}");
    let h = str::from_code(72);
    log.info(f"from_code={h}");
}
```

```text
len=9 first=104
at1=233 octets=10
view=rut
starts=true
joined=rutruns
from_code=H
```

`s.slice` deserves a second look: no octets move; the view records a
window over the parent, prints, compares by content, iterates, and can
re-slice. Codepoint access is spelled with integers — `str::from_code(n)`
builds the 1-codepoint `str` for a `u32`. Tokenizing is ordinary rut:
a `code_at` walk over a caller-owned `[u8]` struct table (exactly the
shape the `json` package's reader runs). See
[string slicing and views](../reference/string-views.md).

### `bytes` members

The text↔octet conversions are the gated codec fns — `encode_utf8`,
`decode_utf8`, `decode_utf8_lossy` — imported like any `core` name:

```rut
use core::{ decode_utf8, decode_utf8_lossy, encode_utf8 };
use ink::{ Logger };

entry fn main() {
    let log = Logger::new("bytes");
    let b = encode_utf8("rut runs");
    let (text, err) = decode_utf8(b);   // STRICT: success is (str, nil)
    log.info(f"len={b.len()} text={text!} ok={err == nil}");
    let (bad, bad_err) = decode_utf8(bytes::from([104, 255]));
    log.info(f"bad={bad == nil} err={bad_err!}");
    log.info(f"lossy={decode_utf8_lossy(bytes::from([104, 255]))}");
    let z = bytes::zeroed(4);
    let from = bytes::from([1, 2, 3]);
    log.info(f"zeroed={z.len()} from={from.len()}");
}
```

```text
len=8 text=rut runs ok=true
bad=true err=invalid UTF-8 at octet 1
lossy=h�
zeroed=4 from=3
```

`decode_utf8` is the strict decode: success `(str, nil)`, failure
`(nil, "invalid UTF-8 at octet {i}")` — exactly one leg is non-nil.
`decode_utf8_lossy` substitutes U+FFFD for invalid bytes. Bindings
share the buffer like every cell — `bytes` is immutable and has no
copy member (`bytes::concat(a, b)` is the one materializer).

### Erasure and cleanup

`opaque(v)` seals any value for recovery with
`opaque::downcast<T>(o) -> ?T` — see [errors and
optionality](errors.md). Marking a `[disposal]` member on a type gives it
cleanup code that runs when its cell's refcount reaches zero, and
`Weak::new(v)` holds a non-keeping reference (`upgrade() -> ?T`, `nil`
once the referent died) — the memory stories live in
[the Rc heap and destructors](../reference/rc-heap.md) and
[weak references](../reference/weak-refs.md).

### The builder is a package

Core has no string-building struct: the growable builder lives in the
`strbuild` package ([the stdlib
reference](../reference/stdlib.md#strbuild--the-builder)) —
`use strbuild::{ StringBuilder }`. For the common accumulator shape you
need no builder at all: `out = f"{out}{t}"` appends in place, linear in
the total output.

### One gated name

`NAN` is core's one root constant, deliberately name-explicit:
`use core::{ NAN };`. The rest of the float family lives one module
down, in core's `math` — `use core::math::{ PI }` or qualified
`core::math::PI`.

## `[T]` — the builtin sequence

```rut
use ink::{ Logger };

entry fn main() {
    let log = Logger::new("array");
    let xs: [i32] = [];                       // the empty literal
    xs.push(10);                              // amortized O(1)
    let v: [f32] = [0.0; 1024];                // n slots of one value
    let w = [1, 2, 3];                         // an array literal (copies)
    let x = xs[0];                            // indexing yields i32
    xs[0] = 42;                               // a write through the binding
    let last = xs.pop();                      // removes + returns; traps if empty
    let n = xs.len();
    let total = 0;
    for (let e of w) {                        // iteration — e binds i32
        total += e;
    }
    log.info(f"x={x} last={last} len-after-pop={n} filled={v.len()} total={total}");
}
```

```text
x=10 last=42 len-after-pop=0 filled=1024 total=6
```

`[T]` is the one sequence: `push` appends, `pop` removes and returns the
last element (trapping on empty), `len()` is the live count, and a
`for..of` loop snapshots the length at entry. A `[u8]` is the mutable
byte builder; `bytes::from(a)` freezes its live octets into the
immutable `bytes`. A `slice(from, to)` window is compiler-lowered — an
O(1) `?[T]` view that writes through to the parent, stays attached when
the parent grows, and traps on `push`/`pop` (copy the elements out to
grow or shrink).

## Keyed collections — `map<K, V>`

```rut
use ink::{ Logger };

entry fn main() {
    let log = Logger::new("map");
    let counts: map<str, i32> = map<str, i32>{};
    let fresh = counts.put("rut", 1);          // answers true when the key was NEWLY added
    let n = 1;
    let hit = counts["rut"];       // ?i32 — nil means absent
    if (hit != nil) { n = hit! + 1; }   // the guard; inside it the assert cannot trap
    let there = counts.has("rut");             // membership
    let gone = counts.remove("runs");         // answers whether it was there
    let size = counts.len();
    counts["runs"] = 2;                       // index write: insert or replace

    let seen: map<str, nil> = map<str, nil>{ "x": nil };  // a set is the unit map
    let first = seen.put("y", nil);            // true — newly added
    let again = seen.put("x", nil);            // false — already there
    log.info(f"fresh={fresh} n={n} has={there} removed={gone} len={size}");
    log.info(f"first={first} again={again} setlen={seen.len()}");
}
```

```text
fresh=true n=2 has=true removed=false len=1
first=true again=false setlen=2
```

Keys come from a fixed set — integers, `bool`, `str`, `bytes` (no
floats: they have no stable equality contract); a user-defined key
escapes by encoding canonically to `bytes`. A read answers `?V` and a
hit returns the stored cell, not a copy. Iteration yields the entry
pair in birth order: `for (const (k, v) of counts)`. A set is the unit
map `map<K, nil>` — keys only, membership via `has`/index writes; there
is no set type and no set-literal shorthand. Construction spells
`map<K, V>{}` or `map<K, V>::new()`; `with_capacity(n)` stays named.

## `flow` — the push pipeline

`Flow<E>` chains the push contract: a drive is an `iterate`-shaped
member (`pub fn iterate(self, emit: fn(E) -> bool)` — `emit`
returning `false` stops), and a Flow wraps one drive in adapter
stages: a closure per stage, never per element. Entry is
`into_flow()` — a
member your value carries directly (`Flow` itself) or gets through a
declared adapter row (`ArrFlow`/`StrFlow`/`BytesFlow` — flow mints them
itself; external code enters through `into_flow()` or the `Flow::new`
push fn)
— and everything after is chaining:

```rut
use flow::{ Flow, IntoFlow, FromFlow, ArrFlow };
use ink::{ Logger };

fn src<T>(xs: [T]) -> Flow<T> {
    return Flow::new(fn (emit: fn(T) -> bool) -> nil {
        for (let x of xs) { if (!emit(x)) { return; } }
    });
}

entry fn main() -> nil {
    let log = Logger::new("flow");
    let nums: [i32] = [];
    nums.push(1); nums.push(2); nums.push(3); nums.push(4); nums.push(5);

    // entry → adapters → consumer
    let picked: Flow<i32> = src(nums)
        .map(fn(x: i32) -> i32 { return x * 2; })
        .filter(fn(x: i32) -> bool { return x > 4; })
        .take(3);
    let total: i32 = picked.fold(0, fn(acc: i32, x: i32) -> i32 { return acc + x; });

    // a fresh chain re-drives the same source
    let joined: [str] = [];
    src(nums).skip(1).for_each(fn(x: i32) -> nil {
        joined.push(f"{x}");                    // a shared cell survives the closure
    });
    log.info(f"total={total} n={joined.len()} first={joined[0]} last={joined[joined.len()-1]}");
}
```

```text
total=24 n=4 first=2 last=5
```

Three laws to know:

- **The entries and sinks are interfaces, implemented by declaration** —
  `IntoFlow<E>` is `fn into_flow(self) -> Flow<E>`: `Flow` itself
  carries the identity member (a chain re-enters as a source), and the
  built-in sequences — which can never carry an `impl` clause — enter
  through the spelled wrappers (`ArrFlow<T>`, `StrFlow`, `BytesFlow`),
  each naming `IntoFlow` on its head. The sink (`FromFlow<E>`, the
  no-self member `fn from_flow(it: Flow<E>) -> Self`) is carried by
  `ArrFlow<T>` (`collected()` unwraps the `[T]`; a set is
  `map<T, nil>`, so there is no set wrapper). Wrappers are explicit
  manufacture at the call site, never auto-inserted.
- **`map` introduces a new type variable.** Annotate the lambda, spell
  the type argument (`.map<i32>(..)`), or pass a fn path — a lambda
  that spells nothing diagnoses with the fix.
- **Stateful stages are single-shot.** `take`/`skip` hold their
  counter in a record the drive mutates; a drained stage stays
  drained. `take` answers `false` at its stop, which stops the SOURCE
  — the elements after it are never driven. A fresh `into_flow()`
  chain re-drives the source from its start.

Pipelines are the clarity tier: each stage costs one indirect call per
element, and the fused built-in loops stay the perf tier. The full
member table lives in [the standard library
reference](../reference/stdlib.md#flow-the-push-pipeline).

## `strbuild` — the string builder

```rut
use strbuild::{ StringBuilder };
use ink::{ Logger };

entry fn main() {
    let log = Logger::new("strbuild");
    let n = 3;
    let b = StringBuilder::new();     // or StringBuilder::with_cap(1024)
    b.append("count: ");
    b.append_code(33);                   // one codepoint
    b.append(f" up to {n}");             // appends are amortized O(1)
    let s = b.build();                   // the ONE materialization; builder keeps its buffer
    log.info(s);
}
```

```text
count: ! up to 3
```

`StringBuilder::new()` grows from small; `with_cap(n)` pre-sizes and
stays named.

Every `out = f"{out}{chunk}"` loop copies the whole prefix each time;
the builder appends into one growable cell and copies once, at
`build()`.

## Float math — the primitives' own members

```rut
use ink::{ Logger };
use core::math::{ PI };

entry fn main() {
    let log = Logger::new("math");
    let x: f64 = -2.0;
    let a: f64 = 3.0;
    let b: f64 = 7.0;
    let d = 2.0f64.sqrt();      // f64 members: sin, pow, atan2, fma, ...
    let f = 2.0.sqrt();         // f32 — unsuffixed literals default f32
    let mx = a.max(b);
    let sg = x.signum();
    log.info(f"sqrt={d} sqrt_f={f} pi={PI}");
    log.info(f"abs={x.abs()} min={a.min(b)} max={mx} signum={sg}");
}
```

```text
sqrt=1.4142135623730951 sqrt_f=1.4142135 pi=3.141592653589793
abs=2 min=3 max=7 signum=-1
```

There is no package and no `use` here either: float math is the float
primitives' own ambient member surface — `x.sqrt()` reads like
`s.len()`, the width is the receiver's (`2.0f64.sqrt()` is the f64
row, `2.0.sqrt()` the f32 row — unsuffixed literals default f32), and
the engine executes every call as a per-width native. The full member
table, the `atan2`/`fma`/`signum` laws, and the constants live in
[the stdlib reference](../reference/stdlib.md#the-float-math-surface).
The integer ladder earlier in this chapter is the same shape — members
on the primitive's own body, always available.

## `json` — encode and decode

```rut
use json::{ decode_json, encode_json, JsonArr, JsonI64 };
use ink::{ Logger };

entry fn main() {
    let log = Logger::new("json");
    let (n, e) = decode_json<JsonI64>("42");           // (?JsonI64, ?E) — see errors
    let (s, ee) = encode_json(JsonArr<JsonI64>::new([JsonI64::new(1), JsonI64::new(2), JsonI64::new(3)]));
    if (e == nil && ee == nil) {
        log.info(f"n={n!.get()} s={s!}");
    }
}
```

```text
n=42 s=[1,2,3]
```

A bare `[i64]` never implements anything — it has no member home to
carry an `impl` clause. The wrapper is the
manufacture, spelled at the call (`JsonArr<JsonI64>::new([JsonI64::new(1), ..])`), and
the decode direction names the wrapper as the type argument
(`decode_json<JsonArr<JsonI64>>(doc)` then `.to_arr()`); a user type
skips all of it by naming the interfaces on its head and spelling
`encode`/`decode` in its own body.

Decode is direct and schema-driven: your type's `decode` member reads
exactly the fields it expects, no intermediate tree. Your types opt in
by naming the interfaces on their heads (conformance is declared, not
inferred): `struct Row impl JsonSerialize, JsonDeserialize { .. }`
with two small public members —
`pub fn encode(self, w: JsonWriter) -> nil` (a member that
must fail calls `w.fail(kind)`) and `pub fn decode(r: JsonReader) ->
(?Self, ?DecodeJsonError)`. The cursor speaks JSON grammar — `key`,
`string`, `int`/`float`, `boolean`, `null`, `begin_*`/`end_*`, `skip`,
and the terminal `finish()` — while width lives in the wrapper schema
(`JsonArr<T>` for `[T]`, the `JMap*` family for the ambient
`map<K, V>` primitive); those wrappers mount
automatically when json is in your program. Error values are
a kind enum plus a struct with `.at`/`.got`/`.expected` (decode) or
`.at`/`.path` (encode) — see [errors and optionality](errors.md).

## `ink` — logging

All output goes through a logger:

```rut
use ink::{ Logger };

entry fn main() {
    let n = 3;
    let log = Logger::new("app");
    log.info(f"started with {n} items");
    log.debug("..."); log.warn("..."); log.error("...");
}
```

```text
started with 3 items
...
...
...
```

`Logger` is a plain rut struct over a host-provided handle; the
embedder chooses the sink (the `rut` CLI prints to stdout). The same
pattern — declare a host surface in a `.d.rut`, wrap it in a rut struct —
is how *any* embedder package reaches rut code; see
[embedding and native modules](../reference/embedding.md).

## `http`

The async HTTP client lives with the concurrency chapter —
builder construction, `send()` resolving at headers, body drains and
byte streams — in [async: futures and await](async.md).

## Put it together

```rut
use core::{ panic };
use strbuild::{ StringBuilder };
use core::math::{ PI };
use ink::{ Logger };

// assert is plain rut code now: the helper a package writes over panic
fn assert(c: bool, m: str) { if (!c) { panic(m); } }

entry fn main() {
    let log = Logger::new("std");

    // [T]: build, pop, read
    let v: [i32] = [];
    v.push(10);
    v.push(20);
    v.push(30);
    let last = v.pop();
    log.info(f"len={v.len()} last={last} first={v[0]}");

    // arrays + str::join from core
    let parts: [str] = ["rut", "runs"];
    log.info(f"joined={str::join(parts)}");

    // StringBuilder: amortized appends, one materialization
    let b = StringBuilder::new();
    b.append("count: ");
    b.append_code(33);
    b.append(f" up to {v.len()}");
    let s = b.build();
    log.info(s);

    // the float's own members — the width rides the receiver; the
    // constants are core's module consts
    let d = 2.0f64.sqrt();
    let f = 2.0.sqrt();
    log.info(f"sqrt2 f64~{d} f32~{f} pi={PI}");

    // assert: the bug-catcher this file wrote itself
    assert(v.len() == 2, "the array should hold two");
    log.info("asserted");
}
```

```text
len=2 last=30 first=10
joined=rutruns
count: ! up to 2
sqrt2 f64~1.4142135623730951 f32~1.4142135 pi=3.141592653589793
asserted
```

That completes the tutorial. From here, the
[core concepts](../core-concepts/design-goals.md) explain *why* the
language is shaped the way it is, and the
[reference](../reference/lexical-structure.md) pins down every rule.
