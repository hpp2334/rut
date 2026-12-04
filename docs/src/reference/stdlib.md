# core and the swappable packages

The standard library splits in two:

- **`core`** — the only standard. Ordinary rut source (a lib) over the
  engine's `core_host` host pkg: auto-offered to every compilation unit,
  so no manifest declares it and no run offers it.
- **the swappable packages** — in-tree rut/host packages that a module
  declares in its manifest `deps`
  ([project structure](project-structure.md)). The community may replace
  any of them wholesale; nothing in the engine knows their names.

Anything else — `gfx`, `imaging`, your own `my_map` — is an **embedder
package**: a declaration file plus Rust bodies registered the same way
([embedding and native modules](embedding.md)).

## core — the primitive set and its source

`core` is two packages, embedded in the toolchain and mirrored to the
store (`$RUT_HOME/core/` and `$RUT_HOME/core_host/`):

| package | kind | carries |
|---|---|---|
| `core_host` | host pkg | the engine's stateful rows: `capture_stacktrace` + the `trace_*` reads, `weak_new`/`weak_upgrade`, `run_checkpoint`/`run_cancelled`, `disposal_context` — crossing primitives/`str`/`bytes`/`opaque`/`?T` only |
| `core` | lib (rut source) | the primitives, the five classes, the intrinsic fns, and `NAN` — over `core_host` |

The **name prelude is exactly the primitive items**: `primitive str`,
`primitive bytes`, `primitive opaque`, and the integer widths' bodies
are a top-level item in core's source, ambient by kind, in scope in
every compilation unit with no `use` needed — their member contracts
included. (`type_id<T>()` and `str(x)` are compiler syntax folded before
name resolution — not prelude names.) Everything a program *calls* is
core's `pub` surface and resolves only through `use core::{ .. }` — the
import-gated spellings: `panic`, the codec family
(`encode_utf8`/`decode_utf8`/`decode_utf8_lossy`),
`capture_stacktrace`, and the constant `NAN`, plus every opt-in
class — the stack snapshot `StackTrace`, the disposal context
`DisposalContext`, the weak reference `Weak<T>`, and the async
pair (`Future<T>`, `RunContext`). The engine's weave itself never
needs the import, only source that spells the names (a `cx: T`
parameter, a launcher's `f: Future<T>`, a `downcast<Future<..>>`).
The bracket markers (`[disposal]`/`[iterable]`/`[constructor]`) need
NO import — the marker word is the designation, not a name. The
ambient/gated split is documented in
[Host fns and declaration files](host-fns.md) and
[Modules and visibility](modules-and-visibility.md).

### Functions

All import-gated — `use core::{ .. }` names them:

| signature | meaning |
|---|---|
| `panic(msg: str) -> nil` | abort with the message |
| `encode_utf8(s: str) -> bytes` | the UTF-8 octets of `s` |
| `decode_utf8(b: bytes) -> (?str, ?str)` | STRICT decode: success `(str, nil)`, failure `(nil, "invalid UTF-8 at octet {i}")` — exactly one leg non-nil |
| `decode_utf8_lossy(b: bytes) -> str` | the lossy decode — invalid bytes yield U+FFFD |
| `capture_stacktrace() -> StackTrace` | opt-in stack snapshot: raw frames only, symbols resolved lazily per access |
| `str::from_code(n: u32) -> str` | the 1-codepoint string |

`str::join(parts: [str]) -> str` is a `str` **type-method** — ambient
with the primitive, no `use` needed — joining the elements in one pass.

### Primitives and their members

```rut
primitive str {
    fn len(self) -> i32;                     // codepoints
    fn code_at(self, i: i32) -> u32;         // the codepoint at index i
                                             // (traps out of bounds)
    fn slice(self, from: i32, to: i32) -> str; // O(1) view, codepoint bounds
    fn starts_with(self, head: str) -> bool; // the prefix test; offset cases
                                             // spell `slice(pos, len)` and
                                             // test the window
}

primitive bytes {
    fn len(self) -> i32;                     // octets
    fn slice(self, from: i32, to: i32) -> bytes; // O(1) view [from, to),
                                             // OCTET bounds — the result is
                                             // an ordinary `bytes` cell
}
// type-methods: bytes::zeroed(n) -> bytes, bytes::from(a: [u8]) -> bytes,
// bytes::concat(a: bytes, b: bytes) -> bytes (the fresh owned join —
// the ONE materializer: bytes is immutable, no copy member).
// The str↔bytes conversions are the GATED codec fns:
// encode_utf8(s) -> bytes, decode_utf8(b) -> (?str, ?str) (strict),
// decode_utf8_lossy(b) -> str — `use core::{ .. }` resolves them.

primitive opaque {
    fn downcast<T>(o: Self) -> ?T;           // nil on mismatch; `x is T` probes
}
```

Construction keeps its forms: `opaque(v)` seals, `Weak::new(v)`
wraps (the class-method construction; the `Weak` name itself is
import-gated — `use core::{ Weak }`) ([opaque](opaque.md),
[weak references](weak-refs.md)).

### Classes

The five are plain source classes in `core`: a private field holds an
`opaque` payload the engine mints, so user code cannot construct one.
The engine (generated code included) is core's implementer and reaches
the private constructors; `capture_stacktrace` is core source over the
`core_host` row.

| class | members |
|---|---|
| `StackTrace` | `len() -> i32`, `name(i) -> str`, `line(i) -> i32`, `col(i) -> i32`, `render() -> str` — **import-gated** with `capture_stacktrace`: `use core::{ capture_stacktrace, StackTrace }` |
| `Weak<T>` | `Weak::new(v)` (traps at runtime on nil and on a non-reference `T`), `upgrade() -> ?T` — `nil` once the referent died. **import-gated** — `use core::{ Weak }` |
| `DisposalContext` | no public members — the engine-minted parameter of a `[disposal]` member; it exists so the context can grow without touching the marker's signature |

### Engine contracts — markers and the async pair

The engine's contracts are spellings on types, standing alone — no
interface machinery behind them:

| contract | spelling | notes |
|---|---|---|
| `[iterable]` | `fn <free>(self, emit: fn(E) -> bool)` in the type's body | `for (x of it)` calls that ONE designated member; `emit` returning `false` stops; the element type falls out of the marked member's signature. No import — the marker IS the designation; the built-in sequences' fused loops never mark one |
| `[disposal]` | `fn <free>(self, cx: DisposalContext)` in the type's body | the cell-death contract: the engine calls it at refcount zero ([the Rc heap](rc-heap.md)); `DisposalContext` is **import-gated** — `use core::{ DisposalContext }` |
| `[constructor]` | `fn <free>(..) -> Self` (or `?Self`) in a class's body | the construction surface: the call form `Type(..)` binds to the ONE designated member — user-invoked, the lowering byte-identical to `Type.<name>(..)`; one per class, no receiver; newtypes are refused — their positional mint already IS `Name(v)` ([classes](classes.md)) |
| `Future<T>` | a source class — `core`'s private field holds the frame | every async producer's answer ([async and await](async.md)); **import-gated** — `use core::{ Future }` (a launcher's `f: Future<T>`, `downcast<Future<..>>`). No public constructor or user-writable members — the compiler mints it through core's private `from_frame` |
| `RunContext` | a source class — `checkpoint() -> u32`, `cancelled() -> bool`, host calls over the frame token | the cx the weave INJECTS into every async body; **import-gated** — `use core::{ RunContext }` (a `cx` probe's type). No public constructor — the compiler mints it per async call |

The ENGINE weaves without any of them — async frames, the minted cx,
and the fused `for..of` loops never consult user scope: a module that
imports nothing still iterates the built-in sequences, awaits, and launches.

### Numeric methods (per integer width `i8`–`u64`)

```
wrapping_add/sub/mul/shl   — modular, no trap
saturating_add/sub/mul     — clamped at the width's ends
checked_add/sub/mul        — the tuple (value, ok); ok is false exactly
                             when the mathematical result escaped the width
```

Ambient like the primitives themselves: `x.wrapping_add(y)` needs no
`use`. The trap-on-overflow `+`/`-`/`*`/`<<` stay the default operators.

### Constants

`NAN` (f64) — core's one constant, a declared `pub const NAN: f64 = nan;`,
behind `use core::{NAN}`. All other float
constants are `calc_host`'s.

## The swappable set

A **rut pkg** below is an ordinary source package — every module
links, and the published bundle form is compiled (there is no inline
lane; see [the compiler pipeline](compiler.md)). A **host pkg** is the
declaration surface whose bodies the embedder binds.

| package | kind | surface |
|---|---|---|
| `ink_host` | host pkg | `create_logger(name: str) -> opaque`, `logger_log(log: opaque, level: i32, msg: str)` |
| `ink` | rut pkg (over `ink_host`) | the `Logger` class |
| `flow` | rut pkg (`nmapset` as a dep) | the push pipeline (`Flow<E>`, the wrappers) |
| `nmap_host` / `nmapset` | host pkg + rut pkg | the native key table; `HashMap`/`HashSet` |
| `json` | rut pkg (`strbuild` + `nmapset` as deps) | `encode_json` / `decode_json` / `decode_json_bytes` + the serde interfaces and the wrapper families |
| `strbuild_host` / `strbuild` | host pkg + rut pkg | the builder rows; the `StringBuilder` class |
| `calc` | rut pkg (over `calc_host`) | the generic float surface — the `math` module (`sqrt<T requires f32 \| f64>`, the width falls out of the argument) |
| `calc_host` | host pkg | the math rows + the `PI` constants (bound bare at its root, re-exported through `calc`'s `math`) |
| `async_host` / `futures` | host pkg + rut pkg | the launcher rows; `launch_future` / `sleep` |
| `http_host` / `http` | host pkg (a mod-tree surface: `net/` + `stream/`) + rut pkg | the std HTTP lanes |
| `sse` | rut pkg (over `http` + `futures`) | the WHATWG `text/event-stream` surface — `EventSource` reconnects + `SseParser` |
| `bench-cross` | host pkg | the crossing-tax benchmark rows |

### `ink_host` and `ink` — logging

There is no global output built-in. All logging goes through a
used logger; the host owns the sink, and an uninstalled sink is a silent
no-op — a script cannot accidentally spam an embedded host's stdout.

```rut
use ink::{ Logger };

entry fn main() {
    let log = Logger("app");
    log.info(f"started");
}
```

```text
started
```

`Logger("app")` constructs through the class's `[constructor]` member —
the call form spells the construction.

| method | level passed to `ink_host` |
|---|---|
| `debug(msg)` | 0 |
| `info(msg)` / `log(msg)` | 1 |
| `warn(msg)` | 2 |
| `error(msg)` | 3 |

Embedder side: `.pkg(rut_std::logger::pkg(|s| println!("{s}")))`
on the run chain ([embedding](embedding.md)). Offering `ink` pulls
`ink_host` along (`deps`).

### `[T]` — the builtin sequence

`[T]` is not a package: it is the one builtin sequence, growable in
place ([Built-in generic types](builtin-generic-types.md)).

| member | meaning |
|---|---|
| literal `[a, b, c]`, repeat `[v; n]`, empty `let xs: [T] = [];` + `push` | construction |
| `push(v) -> nil` / `pop() -> T` | append; `pop` returns the removed element and **traps on empty** |
| `get`/`set` via `v[i]`, `for (x of v)` | compiler-lowered; element reads/writes are plain `T`, and `for` snapshots the length at entry |
| `len() -> i32` | the live element count |
| `slice(from, to) -> ?[T]` | compiler-lowered O(1) fixed-length window; stays attached on parent growth, and `push`/`pop` through it trap |

`[u8]` is the mutable byte builder: `bytes::from(a)` copies exactly the
live octets into the immutable `bytes`; `bytes::zeroed(n)` allocates a
zeroed buffer. `[T]` has no declared members, so it never satisfies an
interface — `ArrFlow<T>` and `JsonArr<T>` are its member-bearing
wrappers.

### `flow` — the push pipeline

`Flow<E>` chains the push contract: a type is iterable when it marks
an `[iterable]` member, and a Flow wraps one drive in
adapter stages — a closure per STAGE, never per element. Pipelines are
the clarity tier; the fused built-in loops stay the perf tier.

Entry and sink are **interfaces, satisfied structurally**:
`IntoFlow<E>` is `fn into_flow(self) -> Flow<E>` — `Flow` itself
carries the identity member (a chain re-enters as a source), and the
built-in structural targets (which can never carry members) enter
through the spelled adapter wrappers `ArrFlow<T>`, `StrFlow`, and
`BytesFlow`. `FromFlow<E>` is the no-self sink member
`fn from_flow(it: Flow<E>) -> Self` — carried by the wrappers
`ArrFlow<T>` (with `collected()` unwrapping the `[T]`) and `SetFlow<T>`
(with `items()`). Nothing is auto-inserted: the call site spells the
wrapper, every time.

```rut
use flow::{ Flow, IntoFlow, FromFlow, ArrFlow };
use ink::{ Logger };

entry fn main() -> nil {
    let log = Logger("flow");
    let nums: [i32] = [];
    nums.push(1); nums.push(2); nums.push(3); nums.push(4);
    let src: ArrFlow<i32> = ArrFlow(nums);       // the spelled manufacture
    // entry → adapters → consumers: one drive, stage by stage
    let picked: Flow<i32> = src.into_flow()
        .map(fn(x: i32) -> i32 { return x * 10; })
        .filter(fn(x: i32) -> bool { return x > 15; });
    log.info(f"picked={picked.count()}");
}
```

```text
picked=3
```

| surface | meaning |
|---|---|
| `x.into_flow() -> Flow<E>` | the entry — `IntoFlow<E>`'s member; `Flow` carries the identity row, the wrappers `ArrFlow<T>` / `StrFlow` / `BytesFlow` carry the rest |
| `ArrFlow<T>(arr)` / `StrFlow(s)` / `BytesFlow(b)` | the adapters — newtype wrappers manufactured at the call site; a primitive or bare container cannot carry members, the wrapper does |
| `map<R>(f: fn(E) -> R) -> Flow<R>` | transform — introduces a new type variable, so annotate the lambda or spell the type argument; a fn path infers |
| `filter(p: fn(E) -> bool) -> Self` | keep the elements the predicate admits |
| `take(n)` / `skip(n)` | the first `n` / everything after the first `n` — the counter is a record the drive mutates, so a drained stage stays drained |
| `count() -> i32` / `for_each(f)` / `fold<R>(init, f) -> R` / `enumerate() -> Flow<(i32, E)>` | the one-drive consumers |
| `W<T>::from_flow(it: Flow<E>) -> W<T>` | the sink — `FromFlow<E>`'s no-self member, carried by `ArrFlow<T>` and `SetFlow<T>`; `collected()` / `items()` unwrap the materialized container |
| `for (x of chain)` | chains are iterable — the `[iterable]` member on `Flow<E>` feeds the ordinary desugar |

**Import the interfaces you spell and the pipeline type**: `use flow::{
Flow, IntoFlow, FromFlow }` — the use-both law names each one.

**Deferred, documented**: `IntoFlow` for the mapset — nmapset HAS the
walk (its `[iterable] iterate` on both classes), but no `into_flow`
member; the wrapper law puts that member in the type's own body, and
growing it nmapset-side would point nmapset back at flow
(inverting the flow → nmapset dependency direction). Until that call is
made, a set is materialized from a pipeline only through the sink
(`SetFlow<T>::from_flow`). A map sink is also absent (nmapset's
`HashMap` has no wrapper family in flow yet — json's decode-only
`JMap*` wrappers are the precedent such a family would follow).

### `nmapset` — `HashMap`/`HashSet`

Thin wrappers over the native key table (`nmap_host` rows): the whole
state is one `opaque` handle, every method one host call.

```rut
pub class HashMap<K requires i8 | i16 | i32 | i64 | u8 | u16 | u32 | u64 | bool | str | bytes, V> {
    [constructor] pub fn new() -> Self;
    pub fn with_capacity(n: i32) -> Self;
    pub fn put(self, k: K, v: V) -> bool;      // true = newly inserted
    pub fn get(self, k: K) -> ?V;                  // the STORED cell, not a copy
    pub fn has(self, k: K) -> bool;
    pub fn remove(self, k: K) -> bool;
    pub fn len(self) -> i32;
}
pub class HashSet<T requires ..same key set..> { new, with_capacity, put, has, remove, len }
```

Both classes designate `new` — `HashMap()` / `HashSet()` spell the
construction; `with_capacity` stays a named constructor.

Laws: the key set is closed (no floats — no stable equality; encode a
custom key canonically to `bytes`); `get` answers the stored cell, so two
gets of one key name one value until a replace; values release host-side.
`str` keys hash by content; `str` keys also carry `*_range(parent, off,
len)` members keyed by a byte range of the parent string — a range key is
the same key as its content, with no key cell minted on a probe
([string views](string-views.md)).

### `calc` — the generic float surface

```rut
use calc::{ math };
use ink::{ Logger };

entry fn main() {
    let log = Logger("t");
    let x = 3.0f64;
    let y = 4.0f64;
    let d = math::sqrt(x * x + y * y);
    let a = math::abs(x);
    let hf = math::sqrt(2.0);              // f32 — the width falls out of the argument
    log.info(f"{d} {a} {hf}");
}
```

```text
5 3 1.4142135
```

The surface is `calc`'s `math` module — bind it (`use calc::{ math }`)
and reach the members qualified (`math::sqrt(x)`), or spell the path
fully qualified off the package name (`calc::math::sqrt(x)`, no `use`).
Functions (each a closed-union generic over `f32 | f64` — the width is
inferred from the arguments, or spelled `math::sqrt<f32>(x)`): `sqrt`,
`floor`, `ceil`, `round`, `trunc`, `exp`, `ln`, `log2`, `log10`, `sin`,
`cos`, `tan`, `asin`, `acos`, `atan`, `sinh`, `cosh`, `tanh`, `pow`,
`atan2`, `hypot`, `copysign`, `fma`, plus the float helpers `abs`,
`min`, `max`, `signum`. Constants: `math::PI`, `TAU`, `E`, `SQRT_2`,
`LN_2`, `LN_10`, `LOG2_E`, `LOG10_E`, `INFINITY`, `NEG_INFINITY`,
`EPSILON`, `MAX`, `MIN`, `MIN_POSITIVE` — `calc_host`'s SURFACE CONSTS
(`pub const PI: f64 = 3.141592653589793;` rows in its declaration file,
`inf`/`-inf` for the non-finite pair) re-exported through the module's
`pub use` (callers never touch the host package). Integer numeric
methods are core's, not `calc`'s.

### `json` — the serde package

Pure rut, zero host fns — offering json adds no host bindings. Its
container wrapper families are json's OWN source, and `strbuild` and
`nmapset` are plain `deps` that ride along transitively
([dependency kinds](dependency-kinds.md)).

```rut
fn encode_json<T requires JsonSerialize>(v: T) -> (?str, ?EncodeJsonError);
fn decode_json<T requires JsonDeserialize>(s: str) -> (?T, ?DecodeJsonError);
fn decode_json_bytes<T requires JsonDeserialize>(b: bytes) -> (?T, ?DecodeJsonError);

pub interface JsonSerialize   { fn encode(self, w: JsonWriter) -> nil; }
pub interface JsonDeserialize { fn decode(r: JsonReader) -> (?Self, ?DecodeJsonError); }
```

The cursor law: a cursor speaks JSON grammar, width lives in the schema
(the wrappers), and the entry owns the one terminal door. The reader and
writer share one name per production (`begin_object`, `begin_array`,
`key`, `string`, `number`/`int`/`float`, `boolean`, `null`, `end_object`,
`end_array`, `finish`, `error`); the advance owns the comma, and a
member/element after the first requires one.

- **The pair law**: `(?T, ?E)` with exactly one nil — success = `(value,
  nil)`, failure = `(nil, err)`. Encode reports through the sink:
  `fn encode(self, w: JsonWriter) -> nil`, and a member that must fail
  calls `w.fail(kind)`; the entry's `finish()` owns the terminal pair.
- **Direct decode**: no intermediate document; a type's `decode` reads its
  expectations straight off the cursor. A `JsonArr<Row>` decode grows one
  `[Row]` with `push` and mints exactly the program's values, once.
- **Satisfaction is structural**: your type satisfies
  `JsonSerialize`/`JsonDeserialize` by spelling the members in its own
  body — `pub fn encode(self, w: JsonWriter) -> nil { .. }` on `Row`.
  json owns the interfaces; user types satisfy them without asking.
- **The wrapper law**: primitives and bare containers never satisfy —
  no inherent members to have. The wrapper families are the spelled,
  per-call manufacture: `encode_json(JsonI64(64))`, never
  `encode_json(64)` — nothing is auto-inserted, forever.

  | wrapper | wraps | members |
  |---|---|---|
  | `JsonI64` / `JsonF64` / `JsonBool` / `JsonStr` | `i64` / `f64` / `bool` / `str` | both directions; `get()` unwraps |
  | `JsonU64` | `u64` | decode-only — satisfaction is per-interface, so it satisfies `JsonDeserialize` alone (an out-of-`i64`-range producer has no encode row); `get()` unwraps |
  | `SOpt<T requires JsonSerialize \| JsonDeserialize>` | `?T` | both; `nil` → `null`, `null` → `nil`; `get()` unwraps (admission needs ANY union member — `SOpt<JsonU64>` admits through `JsonDeserialize` — while the `encode` member is the one a decode-only `T` cannot satisfy: `` `JsonU64` has no method `encode` ``) |
  | `JsonArr<T requires JsonSerialize \| JsonDeserialize>` | `[T]` | both; `to_arr()` unwraps |
  | `JMapStr<V>` / `JMapI64<V>` / `JMapBool<V>` / `JMapU64<V>` / `JMapBytes<V>` | `HashMap<K, V>` per key shape | decode-only (over nmapset's `HashMap`); `to_map()` unwraps — `JMapBytes` answers the bytes-keys disclosure, and `{}` is a legal empty map |
  | `JSet<T requires JsonDeserialize>` | `HashSet<T>` | decode-only (over nmapset's `HashSet`); `to_set()` unwraps — **uninstantiable as declared**: nmapset's `HashSet<T>` requires a primitive key type, while this row requires `JsonDeserialize`, and no type satisfies both |

- **Numbers**: `i64` accepts integer lexemes only (overflow/decimal
  lexeme = `WrongType`, never a silent wrap); `f64` parses IEEE-exact in
  the common range, ±1 ulp beyond (disclosed); encode renders the
  shortest round-trip decimal through `w.number(f"{v}")`.
- **Depth**: capped at 128 both directions, recoverable
  (`DecodeErrorKind::Depth` / `EncodeErrorKind::Depth`).
- **Errors**: payloadless kind enums + fixed-field structs —
  `DecodeErrorKind { Unexpected, Truncated, InvalidUtf8, WrongType,
  Depth, Trailing }`, `EncodeErrorKind { Depth, NotFinite,
  KeyUnsupported, Misuse }`; decode details carry `at`/`got`/`expected`,
  encode details carry `at` and the lazily built `$.rows[3].name` path.
  `Misuse` is data, not a clamp: an unbalanced stack, a close of the
  wrong kind, a key outside an object, or a dangling key.
- `decode_json_bytes` is strict UTF-8 (`InvalidUtf8`), never lossy.
- **Ownership**: json owns everything — the interfaces AND the
  container wrapper families (json's own source); `nmapset` is a plain
  `dep`, so the wrappers' `use` heads resolve in every consumer's
  closure ([dependency kinds](dependency-kinds.md)).
- The writer accumulates through `strbuild`'s `StringBuilder`; the reader
  rides the core `code_at`/`starts_with` primitives and O(1) string
  views.

### `strbuild` — the builder

The builder is a host package now (the `ink`/`Logger` pattern): the
`strbuild_host` decl pkg declares the five rows (`sb_new` / `sb_push` /
`sb_push_code` / `sb_len` / `sb_finish`, registered under the
pkg-name scope), and the `strbuild` package wraps them in the
`StringBuilder` class. Core ships no string-building machinery; offering
strbuild pairs with the bodies:

```rut
use ink::{ Logger };
use strbuild::{ StringBuilder };

entry fn main() {
    let log = Logger("t");
    let k = "name";
    let b = StringBuilder::with_cap(1024);   // octet hint
    b.append(f"{k}=");
    b.append_code(0x21);
    let s = b.build();                          // the ONE materialization
    log.info(s);
}
```

```text
name=!
```

| member | meaning |
|---|---|
| `new()` | grow from small — the designated `[constructor]`: `StringBuilder()` spells it |
| `with_cap(cap: i32)` | pre-size to an octet hint (negative traps; the hint is advisory — identical behavior for every cap) |
| `append(self, value: str)` | amortized O(\|s\|), in place |
| `append_code(self, cp: u32)` | one codepoint; invalid scalars mint U+FFFD |
| `len() -> i32` | codepoints so far, O(1) |
| `build() -> str` | fresh immutable str; the builder keeps its buffer |

Sharing is the default: appends through an alias (or a parameter)
land in the caller's document; copies happen at exactly two engineered
points — `build`'s materialization and growth's prefix move. Growth
consults the embedder's heap budget BEFORE growing (the geometric
next-capacity is charged), so the wasm 4 MiB cap governs builder growth
exactly as it governs engine allocations.

Embedder side: `.pkg(rut_std::strbuild::pkg())` on the run chain.
Offering `strbuild` pulls `strbuild_host` along (`deps`); offering
`json` pulls both (its writer rides the builder).

For the common accumulator shape no builder is needed at all:
`out = f"{out}{t}"` appends in place, linear in the total output
([f-strings](literals-and-inference.md)).

### `calc`'s company: `async`, `http`, and `sse`

- `async_host` declares the engine rows (`__launch`, `__abort`,
  `__sleep`, `__sleep_yield`); `futures` restores the typed surface:
  `launch_future(f: Future<T>) -> LaunchedFutureHandle<T>`,
  `LaunchedFutureHandle::abort() -> bool`, `sleep(ms: u32) -> Future<nil>`.
  Each embedder offers `rut/futures` (a `rut_native::tree_pkg` walk) and
  installs `rut_std::async_host::pkg()` on the chain; a world that
  offers neither has no launcher
  ([launched futures](launched-futures.md), [host futures](host-futures.md)).
- `http_host` declares the transport rows (three async, five sync
  readbacks) as a surface tree — `net/` carries the send + the
  response readbacks, `stream/` the body lanes ([project
  structure](project-structure.md)); `http` wraps them in `HttpClient`
  / `RequestBuilder` / `Request` / `Response` / `ByteStream` (+ the
  `SendError` details struct beside the response class) — async
  only at the points that really wait, and `HttpClient()` constructs
  through the designated `new`:

  ```rut
  use http::{ HttpClient, ClientQueryMethod };

  let (resp, err) = await HttpClient().request()
      .method(ClientQueryMethod::Post)
      .url("https://example.com/api")
      .header("Accept", "application/json")
      .body(payload)
      .build()
      .send();
  if (err != nil) {
      let why: str = err!.reason;
      return 1;
  }
  ```

  `send` answers the **answer channel** — `(resp, err)`, exactly one
  side nil, always (json's law): success `(Response, nil)` — every
  status a program observes is real — and a transport failure
  `(nil, SendError)`, `err.reason` carrying the text (the host
  status field's reserved 0 stays the host protocol's internal
  encoding, never the face's signal). It resolves at headers;
  `body()` drains the remaining wire in one future; `byte_stream()`
  mints the reader and `next()` walks it one chunk per await; a
  mid-read wire death is data — the sticky
  `read_error()`/`error()` goes non-nil and stays. The reqwest
  lane is native-only; the browser rides `fetch` and any embedder can
  bind its own transport ([embedding](embedding.md)).

  **Body xor stream — the one-shot law.** Each response's body is
  taken by exactly one lane: `await resp.body()` (the drain) or
  `resp.byte_stream()` (the mint — instant, sync). A late or second
  taker degrades: the drain answers empty, a second mint answers a
  dead reader whose `next()` is an immediate EOF — never a trap.

  **Backpressure is real.** The stream lane is bounded: once ~1 MiB
  (64 × 16 KiB pump chunks) sits queued and unread, the producer
  parks — one chunk may land past the bound, the next stalls — the
  socket fills and the server feels it: TCP flow control end to end.
  One `await next()` per chunk IS the consumer pacing; nothing reads
  ahead. The drain is exempt by law — its answer IS the whole body,
  gating buys nothing.

  **Cancel is the wire-abort.** Cancelling the frame parked on a row
  future — a `select2`/`select_all` loser, or
  `LaunchedFutureHandle::abort()`
  ([launched futures](launched-futures.md)) — marks the response's
  chunk source: the budget-parked pump releases and stops between
  chunks, the connection closes, and remaining readers degrade to
  `nil` with `read_error() == "cancelled"` — never a trap. Disclosed
  edges:

  - cancel lands BETWEEN chunks — a blocking read already in flight
    still completes, and its bytes arrive as data;
  - a cancel before the headers (`send` still waiting) is
    best-effort: the worker runs to its blocking completion and the
    late response is simply never taken;
  - only the frame parked directly on the row future carries the
    abort — a user wrapper cancelled above its `await` clears only
    its own pending edge; the row frame (the wire) runs on
    ([the host futures bridge](host-futures.md));
  - an abandoned stream — minted, never drained, never cancelled —
    parks its pump at the budget plateau: the connection and the
    ~1 MiB queue stay until the read frame is cancelled or the
    session ends. Bounded, but not free: cancel what you stop
    reading.
- `sse` is pure rut over the bytes pair — no host rows of its own —
  with two deps: `http` (the client, for `EventSource`'s reconnects)
  and `futures` (`sleep`, for the delay). It owns the WHATWG
  `text/event-stream` processing model in one place: `\r\n` and lone
  `\r` are one terminator each (a trailing `\r` at a chunk boundary
  stays undecided until the next byte); one leading BOM stripped at
  stream start (mid-stream BOMs are data); `:`-prefixed lines are
  dropped; dispatch happens only on a blank line and only when at
  least one `data:` line was seen (an empty `data:` value still
  dispatches); `event` defaults to `"message"`; multi-`data` joins
  with `\n`; an `id:` with a NUL is ignored and an empty value CLEARS
  the carried buffer (no `Last-Event-ID` on the next reconnect);
  `retry` parses only all-ASCII-digits and saturates at `u32`'s max;
  unknown fields are ignored; a pending frame at stream end is never
  dispatched. **Reconnect is the pkg's — `close()` is your one knob.**
  `EventSource::follow(client, url)` + `.header(name, value)` chains,
  `await src.next()` answers `?SseEvent`:

  ```rut
  let src = EventSource::follow(client, url)
      .header("Accept", "text/event-stream");
  while (true) {
      let ev = await src.next();   // nil = closed, or the server said stop
      if (ev == nil) { break; }
      let e = ev!;
      log.info(f"[{e.event}] {e.data}");
  }
  ```

  The door laws: the reconnect delay is the last `retry:` seen, else
  the 3000 ms default; a reconnect that answers a status other than
  200 ENDS the source (a 204 is the server's stop), one that fails at
  transport waits and retries; the re-sends carry `Last-Event-ID`
  from the carried buffer (no header when nil); `close()` is
  best-effort — a parked `next()` applies it at its next checkpoint.
  `last_event_id()`/`retry_hint()` are observability readbacks of the
  spec's buffer and reconnection time. For non-http byte sources,
  `SseParser` is the sync engine — `feed(chunk)` / `next()` — the
  same grammar, no connection.

## Offering

- `core` is auto-offered — every compilation unit is offered core's compiled
  surface, and `core`'s own manifest declares its `core_host` dep. `calc`
  and the async pair are
  ordinary tree packages: the host offers them
  (`rut_native::tree_pkg(..)`) when the program's surface names them,
  and binds the bodies (`rut_std::math::pkg()`,
  `rut_std::async_host::pkg()`) on the chain ([embedding](embedding.md)).
  The `rut` CLI offers the tree packages a loose file names by `use`
  ([the rut CLI](cli.md)).
- The rut packages over host rows (`ink`, `strbuild`, `nmapset`,
  `futures`, `http`) pull their decl pkg along (`deps`) — the embedder
  pairs the mount with the bodies (`rut_std::logger::pkg()` et al),
  exactly ink + `logger::pkg`. `json`, `flow`, and `sse` pull their
  own wrapper-deps the same way (`sse` is pure rut — `http` +
  `futures` are its deps); there is no special compilation lane —
  every module links ([the compiler pipeline](compiler.md)).
- Generic exports link on their own: instantiation happens where the
  body lives, consumers request it, and `[i64]` is one type
  program-wide ([the compiler pipeline](compiler.md)).
