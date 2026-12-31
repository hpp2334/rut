# Packages

The language's ready-made surface splits in two. **`builtin`** is the
engine surface — one package of `intrinsic` declarations that the
compiler implements, auto-mounted into every package compile and
reserved against user packages. Its *ambient* half is the name prelude
— exactly the primitive items: the primitives and their members, in
scope in every package compile, no `import` needed. Everything a program
*calls* — `panic`, the `string`↔`bytes` codec functions, `StackTrace::capture`
— plus every opt-in struct is builtin's exported surface,
**import-gated**: it resolves only through `import { .. } from "builtin"`.
Everything else is one of the repo's **packages** — one directory in
`pkgs/` whose `rut/` is the rut source (an ordinary package directory;
a package with host rows declares its package-local provider artifacts
in `host.providers` — a `wasi` 0.3 component or browser `web-wasm` core
module, with the provider source crate beside the package — or the
declaration-only `{ "kind": "rust", "abi": 1 }` row supplied by the
embedding Rust binary)
— and a program that wants one says so: an `import` line in the
source and the package's `deps` row in its `rut.jsonc` ([project
structure](../reference/project-structure.md), [providers](../reference/providers.md)). Any of them can be replaced wholesale; the
engine knows none of their names.

The reference page is [builtin and the packages](../reference/packages.md).

## What's always there (`builtin`)

### Reporting and bugs

```rut
import { panic } from "builtin";

panic("Rect: negative extents");       // abort with a message
```

`assert` is not a built-in — a package that wants one writes the helper
over `panic` ([bugs, not flow](errors.md#panic-for-bugs-not-for-flow)):

```rut
import { panic } from "builtin";

function assert(c: boolean, m: string) { if (!c) { panic(m); } }
assert(total == expected, "checksum"); // abort when false
```

### Integer safety ladder

Every integer width carries compiler-lowered methods. Plain `+`/`-`/`*`
trap on overflow; these never do:

```rut
import { Logger } from "ink";

offer function main() {
    let log = Logger::new("ladder");
    let v: uint8 = 250;
    v = v.wrapping_add(10);            // 4 — two's-complement wrap
    let over = 200uint8.checked_add(100); // (44, false) — .1 false = escaped
    let sat = 200uint8.saturating_add(100); // 255 — clamp at the bounds
    let v2 = over.0; let v3 = over.1; log.info(f"v={v} over=({v2}, {v3}) sat={sat}");
}
```

```text
v=4 over=(44, false) sat=255
```

`checked_*` answers `(T, boolean)`; `.0` holds the wrapped bits either
way. Pick per call site: a checksum wraps, a length checks.

### `string` members

```rut
import { encode_utf8 } from "builtin";
import { Logger } from "ink";

offer function main() {
    let log = Logger::new("string");
    let s = "héllo rut";
    let v = s.length(); let v2 = s.code_at(0); log.info(f"len={v} first={v2}");
    let v3 = s.code_at(1); let v4 = encode_utf8(s).length(); log.info(f"at1={v3} octets={v4}");
    let v5 = s.slice(6, 9); log.info(f"view={v5}");
    let head: string = "héllo";
    let v6 = s.starts_with(head); log.info(f"starts={v6}");
    let joined = string::join(["rut", "runs"]);
    log.info(f"joined={joined}");
    let h = string::from_code(72);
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
re-slice. Codepoint access is spelled with integers — `string::from_code(n)`
builds the 1-codepoint `string` for a Unicode scalar value `uint32`
(`0..=D7FF`, `E000..=10FFFF`); any other value faults `Invalid` with
`string::from_code: not a Unicode scalar value: 0x{hex}` (lowercase hex),
never a U+FFFD substitute. Tokenizing is ordinary rut:
a `code_at` walk over a caller-owned `[uint8]` struct table (exactly the
shape the `json` package's reader runs). See
[string slicing and views](../reference/string-views.md).

### `bytes` members

The text↔octet conversions are the gated codec functions — `encode_utf8`,
`decode_utf8`, `decode_utf8_lossy` — imported like any `builtin` name:

```rut
import { decode_utf8, decode_utf8_lossy, encode_utf8 } from "builtin";
import { Logger } from "ink";

offer function main() {
    let log = Logger::new("bytes");
    let b = encode_utf8("rut runs");
    let (text, err) = decode_utf8(b);   // STRICT: success is (string, nil)
    let v = b.length(); let v2 = text!; let v3 = err == nil; log.info(f"len={v} text={v2} ok={v3}");
    let (bad, bad_err) = decode_utf8(bytes::from([104, 255]));
    let v4 = bad == nil; let v5 = bad_err!; log.info(f"bad={v4} err={v5}");
    let v6 = decode_utf8_lossy(bytes::from([104, 255])); log.info(f"lossy={v6}");
    let z = bytes::zeroed(4);
    let nums = bytes::from([1, 2, 3]);
    let v7 = z.length(); let v8 = nums.length(); log.info(f"zeroed={v7} nums={v8}");
}
```

```text
len=8 text=rut runs ok=true
bad=true err=invalid UTF-8 at octet 1
lossy=h�
zeroed=4 from=3
```

`decode_utf8` is the strict decode: success `(string, nil)`, failure
`(nil, "invalid UTF-8 at octet {i}")` where `i` is the 0-based first
offending octet — exactly one leg is non-nil. `decode_utf8_lossy`
substitutes U+FFFD for invalid bytes and is the only U+FFFD substitution
lane. `bytes::zeroed(n)` requires a non-negative length: a negative `n`
faults `Invalid` with `bytes.zeroed: negative length ({n})`. Bindings
share the buffer like every cell — `bytes` is immutable and has no
copy member (`bytes::concat(a, b)` is the one materializer).

### Erasure, identity, and cleanup

`opaque(v)` seals any value (interface objects included) for recovery
with `opaque::downcast::<T>(o) -> ?T` / `unopaque::<T>(o) -> T` under its
exact static spelling — see [errors and optionality](errors.md). Cells
tear down inline at their last release, with no user death hook: a type
that owns a resource exposes an ordinary method (such as `close`) and
the caller invokes it explicitly at the point cleanup belongs.
`Weak::new(v)` holds a non-keeping reference (`upgrade() -> ?T`, `nil`
once the referent died) — the memory stories live in
[the Rc heap](../reference/rc-heap.md),
[weak references](../reference/weak-refs.md), and
[Rc and identity](../reference/rc-identity.md).

### Async: futures and the launcher

`Future<T>` and the typed async surface — `LaunchedFutureHandle`,
`launch_future`, `sleep`, `Either2`, `select2`, `select_all`,
`Completer`, `completer` — are `builtin`'s root exports, auto-mounted
into every package compile: `import { Future, launch_future, sleep } from "builtin"`
needs no package offer and no `deps` row
([async and await](../reference/async.md)). The raw launcher
intrinsics are `builtin`'s own implementation detail, not a package.

### String accumulation

builtin ships no string-builder struct. Inside one function, the local
accumulator idiom `out = f"{out}{piece}"` is recognized by the compiler
and appends in place — linear in the total output:

```rut
import { Logger } from "ink";

offer function main() {
    let log = Logger::new("accumulate");
    let out = "count:";
    for (let i of [1, 2, 3]) {
        out = f"{out} {i}";
    }
    log.info(out);
}
```

```text
count: 1 2 3
```

Across calls, collect the pieces in a `[string]` and join once with the
ambient `string::join(parts)` ([the packages
reference](../reference/packages.md#string-accumulation)).

### One gated name

`NAN` is builtin's one root constant, deliberately name-explicit:
`import { NAN } from "builtin";`. The rest of the float family lives one namespace
down, in builtin's `math` — `import { math } from "builtin"` and qualified
`math::PI`.

## `[T]` — the builtin sequence

```rut
import { Logger } from "ink";

offer function main() {
    let log = Logger::new("array");
    let xs: [int32] = [];                       // the empty literal
    xs.push(10);                              // amortized O(1)
    let v: [float32] = [0.0; 1024];                // n slots of one value
    let w = [1, 2, 3];                         // an array literal (copies)
    let x = xs[0];                            // indexing yields int32
    xs[0] = 42;                               // a write through the binding
    let last = xs.pop();                      // removes + returns; traps if empty
    let n = xs.length();
    let total = 0;
    for (let e of w) {                        // iteration — e binds int32
        total += e;
    }
    let v2 = v.length(); log.info(f"x={x} last={last} len-after-pop={n} filled={v2} total={total}");
}
```

```text
x=10 last=42 len-after-pop=0 filled=1024 total=6
```

`[T]` is the one sequence: `push` appends, `pop` removes and returns the
last element (trapping on empty), `length()` is the live count, and a
`for..of` loop snapshots the length at entry. A repeat `[v; n]` requires
a non-negative count: a negative count faults `Invalid` with
`array repeat: negative count ({n})`; `0` is a legal empty array. A `[uint8]`
is the mutable byte builder; `bytes::from(a)` shares its live window as
the immutable `bytes` (the array's first write copies). A `slice(from,
to)` is compiler-lowered — an O(1) `[T]` share of the receiver's block,
with a copy paid on first write.

## Keyed collections — `map<K, V>`

```rut
import { Logger } from "ink";

offer function main() {
    let log = Logger::new("map");
    let counts: map<string, int32> = map::<string, int32>{};
    let fresh = counts.put("rut", 1);          // answers true when the key was NEWLY added
    let n = 1;
    let hit = counts["rut"];       // ?int32 — nil means absent
    if (hit != nil) { n = hit! + 1; }   // the guard; inside it the assert cannot trap
    let there = counts.has("rut");             // membership
    let gone = counts.remove("runs");         // answers whether it was there
    let size = counts.length();
    counts["runs"] = 2;                       // index write: insert or replace

    let seen: map<string, nil> = map::<string, nil>{ "x": nil };  // a set is the unit map
    let first = seen.put("y", nil);            // true — newly added
    let again = seen.put("x", nil);            // false — already there
    let unit_hit = seen["x"];                  // nil on a hit too (unit map)
    let present = seen.has("x");               // true — has discriminates
    log.info(f"fresh={fresh} n={n} has={there} removed={gone} len={size}");
    let v = seen.length(); log.info(f"first={first} again={again} setlen={v}");
    let v2 = unit_hit == nil; log.info(f"unit_hit_nil={v2} present={present}");
}
```

```text
fresh=true n=2 has=true removed=false len=1
first=true again=false setlen=2
unit_hit_nil=true present=true
```

Keys come from a fixed set — integers, `boolean`, `string`, `bytes` (no
floats: they have no stable equality contract); a user-defined key
escapes by encoding canonically to `bytes`. A read answers `?V` and a
hit returns the stored cell, not a copy; duplicate literal or runtime
keys behave as successive puts, so the last value wins. Iteration is
unordered (a hash-table snapshot at loop start) and yields each entry
pair once: `for (const (k, v) of counts)`. A set is the unit map
`map<K, nil>` — keys only, a lookup answers `nil` on both a hit and a
miss (`has` discriminates, `!` traps `NilDeref`); there is no set type
and no set-literal shorthand. Construction spells `map::<K, V>{}` or
`map::<K, V>::new()`; `with_capacity(n)` reserves up front and a negative
capacity is an `Invalid` fault.

## `flow` — the push pipeline

`Flow<E>` chains the push contract: a drive is an `iterate`-shaped
member (`public function iterate(self, emit: function(E) -> boolean)` — `emit`
returning `false` stops), and a Flow wraps one drive in adapter
stages: a closure per stage, never per element. Entry is `Flow::new`
(wrap a push function) or a user type's own
`into_flow(self) -> Flow<E>` member; the only sink adapter is
`ArrFlow::<T>::from_flow(pipe).collected()`, which materializes the
`[T]` — and everything after is chaining:

```rut
import { Flow, IntoFlow, FromFlow, ArrFlow } from "flow";
import { Logger } from "ink";

function src<T>(xs: [T]) -> Flow<T> {
    return Flow::new(function (emit: function(T) -> boolean) -> nil {
        for (let x of xs) { if (!emit(x)) { return; } }
    });
}

offer function main() -> nil {
    let log = Logger::new("flow");
    let nums: [int32] = [];
    nums.push(1); nums.push(2); nums.push(3); nums.push(4); nums.push(5);

    // entry → adapters → consumer
    let picked: Flow<int32> = src(nums)
        .map(function(x: int32) -> int32 { return x * 2; })
        .filter(function(x: int32) -> boolean { return x > 4; })
        .take(3);
    let total: int32 = picked.fold(0, function(acc: int32, x: int32) -> int32 { return acc + x; });

    // a fresh chain re-drives the same source
    let joined: [string] = [];
    src(nums).skip(1).for_each(function(x: int32) -> nil {
        joined.push(f"{x}");                    // a shared cell survives the closure
    });
    let v = joined.length(); let v2 = joined[0]; let v3 = joined[joined.length()-1]; log.info(f"total={total} n={v} first={v2} last={v3}");
}
```

```text
total=24 n=4 first=2 last=5
```

Three laws to know:

- **The entries and sink are interfaces, implemented by declaration** —
  `IntoFlow<E>` is `function into_flow(self) -> Flow<E>`: `Flow` itself
  carries the identity member (a chain re-enters as a source), and a
  user type enters by carrying `into_flow` in its own body (naming
  `IntoFlow<E>` on its head when generic bound code accepts it). The
  `Flow::new` push function is the raw entry; arrays, `string`, `bytes`,
  and maps have no entry adapter. The sink (`FromFlow<E>`, the no-self
  member `function from_flow(it: Flow<E>) -> Self`) is carried by
  `ArrFlow<T>` (`collected()` unwraps the `[T]`; a set is
  `map<T, nil>`, so there is no set or map sink). The sink adapter is
  spelled at the call site, never auto-inserted.
- **`map` introduces a new type variable.** Annotate the lambda, spell
  the type argument (`.map::<int32>(..)`), or pass a function path — a lambda
  that spells nothing diagnoses with the fix.
- **Stateful stages are single-shot.** `take`/`skip` hold their
  counter in a record the drive mutates; a drained stage stays
  drained. `take` answers `false` at its stop, which stops the SOURCE
  — the elements after it are never driven. A fresh `into_flow()`
  chain re-drives the source from its start.

Pipelines are the clarity tier: each stage costs one indirect call per
element, and the fused built-in loops stay the perf tier. The full
member table lives in [the packages
reference](../reference/packages.md#flow--the-push-pipeline).

## String accumulation — cross-call piece lists

When pieces come from several calls, collect them in one `[string]` and
join once with the ambient `string::join`:

```rut
import { Logger } from "ink";

function tag(name: string, n: int32) -> string { return f"{name}={n}"; }

offer function main() {
    let log = Logger::new("accumulate");
    let parts: [string] = [];
    parts.push(tag("a", 1));
    parts.push(tag("b", 2));
    log.info(string::join(parts));
}
```

```text
a=1b=2
```

Within one function the local accumulator `out = f"{out}{piece}"`
appends in place, linear in the total output; the piece list is the
cross-call form, one `string::join` materialization at the end.

## Float math — the primitives' own members

```rut
import { Logger } from "ink";
import { math } from "builtin";

offer function main() {
    let log = Logger::new("math");
    let x: float64 = -2.0;
    let a: float64 = 3.0;
    let b: float64 = 7.0;
    let d = 2.0float64.sqrt();      // float64 members: sin, pow, atan2, fma, ...
    let f = 2.0.sqrt();         // float32 — unsuffixed literals default float32
    let mx = a.max(b);
    let sg = x.signum();
    log.info(f"sqrt={d} sqrt_f={f} pi={math::PI}");
    let v = x.abs(); let v2 = a.min(b); log.info(f"abs={v} min={v2} max={mx} signum={sg}");
}
```

```text
sqrt=1.4142135623730951 sqrt_f=1.4142135 pi=3.141592653589793
abs=2 min=3 max=7 signum=-1
```

There is no package and no `import` here either: float math is the float
primitives' own ambient member surface — `x.sqrt()` reads like
`s.length()`, the width is the receiver's (`2.0float64.sqrt()` is the float64
row, `2.0.sqrt()` the float32 row — unsuffixed literals default float32), and
the engine executes every call as a per-width native. The full member
table, the `atan2`/`fma`/`signum` laws, and the constants live in
[the packages reference](../reference/packages.md#the-float-math-surface).
The integer ladder earlier in this chapter is the same shape — members
on the primitive's own body, always available.

## `json` — encode and decode

```rut
import { decode_json, encode_json } from "json";
import { Logger } from "ink";

offer function main() {
    let log = Logger::new("json");
    let (n, e) = decode_json::<int64>("42");               // (?int64, ?E) — see errors
    let (s, ee) = encode_json([1, 2, 3]);              // bare types ride the walker
    if (e == nil && ee == nil) {
        let v = n!; let v2 = s!; log.info(f"n={v} s={v2}");
    }
}
```

```text
n=42 s=[1,2,3]
```

Bare types ride the walker directly — `encode_json([1, 2, 3])` and
`decode_json::<[int64]>(doc)` need no wrapper and no bound: the standard
shape comes from the reflection (reflect's kind walk over `public`
fields, arrays, maps and sets), and json's own manifest declares the
capability (`builtin: { reflect: true }`) so your package inherits
nothing.

Decode is direct and schema-driven: the walker reads exactly the
fields your type declares, no intermediate tree, unknown keys refused.
A type with a DIFFERENT wire shape opts in by naming
`OverriddenJsonCodec` on its head and spelling
`to_json(self, w: JsonWriter) -> ?EncodeJsonError` /
`of_json(r: JsonReader) -> (?Self, ?DecodeJsonError)` — the walker
dispatches by declaration at any depth, and inside a codec body
`write_json`/`read_json` compose the standard shape of the inner
values. The cursor speaks JSON grammar — `key`,
`string`, `int`/`float`, `boolean`, `null`, `begin_*`/`end_*`, `skip`,
and the terminal `finish()`. Error values are
a kind enum plus a struct with `.at`/`.got`/`.expected` (decode) or
`.at`/`.path` (encode) — see [errors and optionality](errors.md).

## `ink` — logging

All output goes through a logger:

```rut
import { Logger } from "ink";

offer function main() {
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
`ink` package's declared provider artifacts implement the logger rows
(a portable WASI 0.3 component using `wasi:cli` stdout in the `rut` CLI /
native host, `web-wasm` console in the browser). `Logger` sends the
`LogLevel` numeric layout — `debug` 1, `info`/`log` 2, `warn` 3,
`error` 4 (levels `0` trace through `5` silent) — and the bundled
provider logs every line with no threshold or logger state. The same
pattern — declare host rows in a package's source, declare its provider
artifacts, wrap the `opaque` handle in a rut struct — is how *any*
embedder package reaches rut code; see
[providers](../reference/providers.md) and
[embedding and host modules](../reference/embedding.md).

## `http`

The async HTTP client lives with the concurrency chapter —
builder construction, `send()` resolving at headers, body drains and
byte streams — in [async: futures and await](async.md).

`builtin` is auto-mounted with the async surface too: `Future<T>`,
`launch_future`, `sleep`, `select2`, `select_all`, `completer`,
`Completer`, `Either2`, and `LaunchedFutureHandle` import from
`"builtin"` with no package offer.

## Put it together

```rut
import { panic } from "builtin";
import { math } from "builtin";
import { Logger } from "ink";

// assert is plain rut code now: the helper a package writes over panic
function assert(c: boolean, m: string) { if (!c) { panic(m); } }

offer function main() {
    let log = Logger::new("app");

    // [T]: build, pop, read
    let v: [int32] = [];
    v.push(10);
    v.push(20);
    v.push(30);
    let last = v.pop();
    let v2 = v.length(); let v3 = v[0]; log.info(f"len={v2} last={last} first={v3}");

    // arrays + string::join from builtin
    let parts: [string] = ["rut", "runs"];
    let v4 = string::join(parts); log.info(f"joined={v4}");

    // string accumulation: local in-place appends
    let out = "count:";
    let v5 = v.length(); out = f"{out}{v5}";
    log.info(out);

    // the float's own members — the width rides the receiver; the
    // constants are builtin's module consts
    let d = 2.0float64.sqrt();
    let f = 2.0.sqrt();
    log.info(f"sqrt2 float64~{d} float32~{f} pi={math::PI}");

    // assert: the bug-catcher this file wrote itself
    assert(v.length() == 2, "the array should hold two");
    log.info("asserted");
}
```

```text
len=2 last=30 first=10
joined=rutruns
count:2
sqrt2 float64~1.4142135623730951 float32~1.4142135 pi=3.141592653589793
asserted
```

That completes the tutorial. From here, the
[core concepts](../core-concepts/design-goals.md) explain *why* the
language is shaped the way it is, and the
[reference](../reference/lexical-structure.md) pins down every rule.
