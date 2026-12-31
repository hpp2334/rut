# Packages

The language's ready-made surface splits in two. **`builtin`** is the
engine surface — one package of `intrinsic` declarations that the
compiler implements, auto-mounted into every package compile and
reserved against user packages. Its *ambient* half is the name prelude
— exactly the primitive items: the primitives and their members, in
scope in every package compile, no `import` needed. Everything a program
*calls* — `panic`, the `str`↔`bytes` codec functions, `StackTrace::capture`
— plus every opt-in struct is builtin's exported surface,
**import-gated**: it resolves only through `import { .. } from "builtin"`.
Everything else is one of the repo's **packages** — one directory in
`pkgs/` whose `rut/` is the rut source (an ordinary package directory;
a package with host rows declares its package-local provider artifacts
in `host.providers`, with the provider source crate beside the package)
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

function assert(c: bool, m: str) { if (!c) { panic(m); } }
assert(total == expected, "checksum"); // abort when false
```

### Integer safety ladder

Every integer width carries compiler-lowered methods. Plain `+`/`-`/`*`
trap on overflow; these never do:

```rut
import { Logger } from "ink";

offer function main() {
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
import { encode_utf8 } from "builtin";
import { Logger } from "ink";

offer function main() {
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
builds the 1-codepoint `str` for a Unicode scalar value `u32`
(`0..=D7FF`, `E000..=10FFFF`); any other value faults `Invalid` with
`str::from_code: not a Unicode scalar value: 0x{hex}` (lowercase hex),
never a U+FFFD substitute. Tokenizing is ordinary rut:
a `code_at` walk over a caller-owned `[u8]` struct table (exactly the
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
    let (text, err) = decode_utf8(b);   // STRICT: success is (str, nil)
    log.info(f"len={b.len()} text={text!} ok={err == nil}");
    let (bad, bad_err) = decode_utf8(bytes::from([104, 255]));
    log.info(f"bad={bad == nil} err={bad_err!}");
    log.info(f"lossy={decode_utf8_lossy(bytes::from([104, 255]))}");
    let z = bytes::zeroed(4);
    let nums = bytes::from([1, 2, 3]);
    log.info(f"zeroed={z.len()} nums={nums.len()}");
}
```

```text
len=8 text=rut runs ok=true
bad=true err=invalid UTF-8 at octet 1
lossy=h�
zeroed=4 from=3
```

`decode_utf8` is the strict decode: success `(str, nil)`, failure
`(nil, "invalid UTF-8 at octet {i}")` where `i` is the 0-based first
offending octet — exactly one leg is non-nil. `decode_utf8_lossy`
substitutes U+FFFD for invalid bytes and is the only U+FFFD substitution
lane. `bytes::zeroed(n)` requires a non-negative length: a negative `n`
faults `Invalid` with `bytes.zeroed: negative length ({n})`. Bindings
share the buffer like every cell — `bytes` is immutable and has no
copy member (`bytes::concat(a, b)` is the one materializer).

### Erasure and cleanup

`opaque(v)` seals any value (interface objects included) for recovery
with `opaque::downcast::<T>(o) -> ?T` / `unopaque::<T>(o) -> T` under its
exact static spelling — see [errors and optionality](errors.md). Marking
a `[disposal]` member on a type gives it a cleanup hook that is
engine-only: it runs when its cell's refcount reaches zero (drained at a
call/drive boundary), and source method calls to it are refused at
compile time naming the cell-death hook. `Weak::new(v)` holds a
non-keeping reference (`upgrade() -> ?T`, `nil` once the referent died) —
the memory stories live in
[the Rc heap and destructors](../reference/rc-heap.md) and
[weak references](../reference/weak-refs.md).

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

Across calls, collect the pieces in a `[str]` and join once with the
ambient `str::join(parts)` ([the packages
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
`for..of` loop snapshots the length at entry. A repeat `[v; n]` requires
a non-negative count: a negative count faults `Invalid` with
`array repeat: negative count ({n})`; `0` is a legal empty array. A `[u8]`
is the mutable byte builder; `bytes::from(a)` shares its live window as
the immutable `bytes` (the array's first write copies). A `slice(from,
to)` is compiler-lowered — an O(1) `[T]` share of the receiver's block,
with a copy paid on first write.

## Keyed collections — `map<K, V>`

```rut
import { Logger } from "ink";

offer function main() {
    let log = Logger::new("map");
    let counts: map<str, i32> = map::<str, i32>{};
    let fresh = counts.put("rut", 1);          // answers true when the key was NEWLY added
    let n = 1;
    let hit = counts["rut"];       // ?i32 — nil means absent
    if (hit != nil) { n = hit! + 1; }   // the guard; inside it the assert cannot trap
    let there = counts.has("rut");             // membership
    let gone = counts.remove("runs");         // answers whether it was there
    let size = counts.len();
    counts["runs"] = 2;                       // index write: insert or replace

    let seen: map<str, nil> = map::<str, nil>{ "x": nil };  // a set is the unit map
    let first = seen.put("y", nil);            // true — newly added
    let again = seen.put("x", nil);            // false — already there
    let unit_hit = seen["x"];                  // nil on a hit too (unit map)
    let present = seen.has("x");               // true — has discriminates
    log.info(f"fresh={fresh} n={n} has={there} removed={gone} len={size}");
    log.info(f"first={first} again={again} setlen={seen.len()}");
    log.info(f"unit_hit_nil={unit_hit == nil} present={present}");
}
```

```text
fresh=true n=2 has=true removed=false len=1
first=true again=false setlen=2
unit_hit_nil=true present=true
```

Keys come from a fixed set — integers, `bool`, `str`, `bytes` (no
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
member (`public function iterate(self, emit: function(E) -> bool)` — `emit`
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
    return Flow::new(function (emit: function(T) -> bool) -> nil {
        for (let x of xs) { if (!emit(x)) { return; } }
    });
}

offer function main() -> nil {
    let log = Logger::new("flow");
    let nums: [i32] = [];
    nums.push(1); nums.push(2); nums.push(3); nums.push(4); nums.push(5);

    // entry → adapters → consumer
    let picked: Flow<i32> = src(nums)
        .map(function(x: i32) -> i32 { return x * 2; })
        .filter(function(x: i32) -> bool { return x > 4; })
        .take(3);
    let total: i32 = picked.fold(0, function(acc: i32, x: i32) -> i32 { return acc + x; });

    // a fresh chain re-drives the same source
    let joined: [str] = [];
    src(nums).skip(1).for_each(function(x: i32) -> nil {
        joined.push(f"{x}");                    // a shared cell survives the closure
    });
    log.info(f"total={total} n={joined.len()} first={joined[0]} last={joined[joined.len()-1]}");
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
  `Flow::new` push function is the raw entry; arrays, `str`, `bytes`,
  and maps have no entry adapter. The sink (`FromFlow<E>`, the no-self
  member `function from_flow(it: Flow<E>) -> Self`) is carried by
  `ArrFlow<T>` (`collected()` unwraps the `[T]`; a set is
  `map<T, nil>`, so there is no set or map sink). The sink adapter is
  spelled at the call site, never auto-inserted.
- **`map` introduces a new type variable.** Annotate the lambda, spell
  the type argument (`.map::<i32>(..)`), or pass a function path — a lambda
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

When pieces come from several calls, collect them in one `[str]` and
join once with the ambient `str::join`:

```rut
import { Logger } from "ink";

function tag(name: str, n: i32) -> str { return f"{name}={n}"; }

offer function main() {
    let log = Logger::new("accumulate");
    let parts: [str] = [];
    parts.push(tag("a", 1));
    parts.push(tag("b", 2));
    log.info(str::join(parts));
}
```

```text
a=1b=2
```

Within one function the local accumulator `out = f"{out}{piece}"`
appends in place, linear in the total output; the piece list is the
cross-call form, one `str::join` materialization at the end.

## Float math — the primitives' own members

```rut
import { Logger } from "ink";
import { math } from "builtin";

offer function main() {
    let log = Logger::new("math");
    let x: f64 = -2.0;
    let a: f64 = 3.0;
    let b: f64 = 7.0;
    let d = 2.0f64.sqrt();      // f64 members: sin, pow, atan2, fma, ...
    let f = 2.0.sqrt();         // f32 — unsuffixed literals default f32
    let mx = a.max(b);
    let sg = x.signum();
    log.info(f"sqrt={d} sqrt_f={f} pi={math::PI}");
    log.info(f"abs={x.abs()} min={a.min(b)} max={mx} signum={sg}");
}
```

```text
sqrt=1.4142135623730951 sqrt_f=1.4142135 pi=3.141592653589793
abs=2 min=3 max=7 signum=-1
```

There is no package and no `import` here either: float math is the float
primitives' own ambient member surface — `x.sqrt()` reads like
`s.len()`, the width is the receiver's (`2.0f64.sqrt()` is the f64
row, `2.0.sqrt()` the f32 row — unsuffixed literals default f32), and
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
    let (n, e) = decode_json::<i64>("42");               // (?i64, ?E) — see errors
    let (s, ee) = encode_json([1, 2, 3]);              // bare types ride the walker
    if (e == nil && ee == nil) {
        log.info(f"n={n!} s={s!}");
    }
}
```

```text
n=42 s=[1,2,3]
```

Bare types ride the walker directly — `encode_json([1, 2, 3])` and
`decode_json::<[i64]>(doc)` need no wrapper and no bound: the standard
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
[embedding and native modules](../reference/embedding.md).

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
function assert(c: bool, m: str) { if (!c) { panic(m); } }

offer function main() {
    let log = Logger::new("app");

    // [T]: build, pop, read
    let v: [i32] = [];
    v.push(10);
    v.push(20);
    v.push(30);
    let last = v.pop();
    log.info(f"len={v.len()} last={last} first={v[0]}");

    // arrays + str::join from builtin
    let parts: [str] = ["rut", "runs"];
    log.info(f"joined={str::join(parts)}");

    // string accumulation: local in-place appends
    let out = "count:";
    out = f"{out}{v.len()}";
    log.info(out);

    // the float's own members — the width rides the receiver; the
    // constants are builtin's module consts
    let d = 2.0f64.sqrt();
    let f = 2.0.sqrt();
    log.info(f"sqrt2 f64~{d} f32~{f} pi={math::PI}");

    // assert: the bug-catcher this file wrote itself
    assert(v.len() == 2, "the array should hold two");
    log.info("asserted");
}
```

```text
len=2 last=30 first=10
joined=rutruns
count:2
sqrt2 f64~1.4142135623730951 f32~1.4142135 pi=3.141592653589793
asserted
```

That completes the tutorial. From here, the
[core concepts](../core-concepts/design-goals.md) explain *why* the
language is shaped the way it is, and the
[reference](../reference/lexical-structure.md) pins down every rule.
