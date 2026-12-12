# builtin and the swappable packages

The standard library splits in two:

- **`builtin`** — the language's one engine surface. A single package,
  embedded in the toolchain, mounted into every compilation unit, and
  mirrored to the store (`$RUT_HOME/builtin/`). Its source IS its
  surface: the boot primitives, the five intrinsic structs, the
  intrinsic fns, `NAN`, and the math constants. The compiler is their
  implementer; there is no second signature table and no second host
  package. A user manifest may not name or depend on `builtin` — the
  package name is reserved.
- **the swappable packages** — in-tree rut/host packages that a module
  declares in its manifest `deps`
  ([project structure](project-structure.md)). The community may replace
  any of them wholesale; nothing in the engine knows their names.

Anything else — `gfx`, `imaging`, your own `my_map` — is an **embedder
package**: a declaration file plus Rust bodies registered the same way
([embedding and native modules](embedding.md)).

## builtin — the primitive set and its source

`builtin` is ONE package, embedded in the toolchain and mirrored to the
store (`$RUT_HOME/builtin/`):

| package | kind | carries |
|---|---|---|
| `builtin` | engine surface (rut source) | the primitives, the five intrinsic structs (`Future<T>`, `RunContext`, `DisposalContext`, `StackTrace`, `Weak<T>`), the intrinsic fns, and the constants (`NAN` + the `math` family); auto-mounted into every compilation unit |

The **name prelude is exactly the primitive items**: `intrinsic
primitive str`, `intrinsic primitive bytes`, `intrinsic primitive
opaque`, and the integer and float widths' bodies are top-level items
in builtin's source, ambient by kind, in scope in every compilation
unit with no `use` needed — their member contracts included. (`typeid T`
and `str(x)` are compiler syntax folded before name resolution — not
prelude names.) Everything a program *calls* is builtin's `pub`
surface and resolves only through `use builtin::{ .. }` — the
import-gated spellings: `panic`, the codec family
(`encode_utf8`/`decode_utf8`/`decode_utf8_lossy`), `StackTrace` (whose
`StackTrace::capture()` is the capture entry), and the constant `NAN`,
plus every opt-in struct — the stack snapshot `StackTrace`, the
disposal context `DisposalContext`, the weak reference `Weak<T>`, and
the async pair (`Future<T>`, `RunContext`). The engine's weave itself
never needs the import, only source that spells the names (a `cx: T`
parameter, a launcher's `f: Future<T>`, a `downcast<Future<..>>`).
The `[disposal]` marker needs
NO import — the marker word is the designation, not a name. The
ambient/gated split is documented in
[Host fns and declaration files](host-fns.md) and
[Modules and visibility](modules-and-visibility.md).

### Functions

All import-gated — `use builtin::{ .. }` names them:

| signature | meaning |
|---|---|
| `panic(msg: str) -> nil` | abort with the message |
| `encode_utf8(s: str) -> bytes` | the UTF-8 octets of `s` |
| `decode_utf8(b: bytes) -> (?str, ?str)` | STRICT decode: success `(str, nil)`, failure `(nil, "invalid UTF-8 at octet {i}")` — exactly one leg non-nil |
| `decode_utf8_lossy(b: bytes) -> str` | the lossy decode — invalid bytes yield U+FFFD |
| `str::from_code(n: u32) -> str` | the 1-codepoint string |

`StackTrace::capture() -> StackTrace` is the `StackTrace` struct's own
capture entry — import the struct (`use builtin::{ StackTrace }`) and
call the associated fn: raw frames only, symbols resolved lazily per
access (see [Classes](#classes)).

`str::join(parts: [str]) -> str` is a `str` **type-method** — ambient
with the primitive, no `use` needed — joining the elements in one pass.

### Primitives and their members

```rut
intrinsic primitive str {
    fn len(self) -> i32;                     // codepoints
    fn code_at(self, i: i32) -> u32;         // the codepoint at index i
                                             // (traps out of bounds)
    fn slice(self, from: i32, to: i32) -> str; // O(1) view, codepoint bounds
    fn starts_with(self, head: str) -> bool; // the prefix test; offset cases
                                             // spell `slice(pos, len)` and
                                             // test the window
}

intrinsic primitive bytes {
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
// decode_utf8_lossy(b) -> str — `use builtin::{ .. }` resolves them.

intrinsic primitive opaque {
    fn downcast<T>(o: Self) -> ?T;           // nil on mismatch; the checked recovery
}
```

Construction keeps its forms: `opaque(v)` seals, `Weak::new(v)`
wraps (the struct-method construction; the `Weak` name itself is
import-gated — `use builtin::{ Weak }`) ([opaque](opaque.md),
[weak references](weak-refs.md)).

### Classes

The five are `intrinsic struct`s in `builtin`: the source declares no
field and no public constructor, every member is bodiless
(`pub fn ..;`), and the compiler lowers each member. The layout is the
engine's — the compiler synthesizes exactly one private `opaque` slot
(field 0) into the compiled type and the descriptor its exports carry,
so the source shows no field. The engine mints each struct by its type name + slot 0.

| struct | members |
|---|---|
| `StackTrace` | `StackTrace::capture()` plus `len() -> i32`, `name(i) -> str`, `line(i) -> i32`, `col(i) -> i32`, `render() -> str` — **import-gated**: `use builtin::{ StackTrace }` |
| `Weak<T>` | `Weak::new(v)` (traps at runtime on nil and on a non-reference `T`), `upgrade() -> ?T` — `nil` once the referent died. **import-gated** — `use builtin::{ Weak }` |
| `DisposalContext` | no public members — the engine-minted parameter of a `[disposal]` member; it exists so the context can grow without touching the marker's signature |

### Engine contracts — the marker and the async pair

The engine's contracts are spellings on types, standing alone — no
interface machinery behind them:

| contract | spelling | notes |
|---|---|---|
| `[disposal]` | `fn <free>(self, cx: DisposalContext)` in the type's body | the cell-death contract: the engine calls it at refcount zero ([the Rc heap](rc-heap.md)); `DisposalContext` is **import-gated** — `use builtin::{ DisposalContext }`. The one marker — every other bracket word refuses: "`[fragile]` is not a designated surface — the only marker is `[disposal]`" |
| `Future<T>` | an `intrinsic struct` — the hidden slot holds the frame | every async producer's answer ([async and await](async.md)); **import-gated** — `use builtin::{ Future }` (a launcher's `f: Future<T>`, `downcast<Future<..>>`). No public constructor or user-writable members — the engine mints the struct by its type name + slot 0 |
| `RunContext` | an `intrinsic struct` — `checkpoint() -> u32`, `cancelled() -> bool`, compiler-lowered over the hidden slot | the cx the weave INJECTS into every async body; **import-gated** — `use builtin::{ RunContext }` (a `cx` probe's type). No public constructor — the engine mints it per async call |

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

The float constants are builtin's own — ordinary module consts over f64
literals, no second table anywhere. `NAN` rides builtin's root re-export,
behind `use builtin::{NAN}`; the `math` family rides its module path —
import-gated `use builtin::math::{ PI }` or qualified `builtin::math::PI`.
The family is f64-only: the width falls out of the float members
(`x.sqrt()`), never the constants (the full list lives in
[the float math surface](#the-float-math-surface)).

## The swappable set

A **rut pkg** below is an ordinary source package — every module
links, and the published bundle form is compiled (there is no inline
lane; see [the compiler pipeline](compiler.md)). A **host pkg** is the
declaration surface whose bodies the embedder binds.

| package | kind | surface |
|---|---|---|
| `ink_host` | host pkg | `create_logger(name: str) -> opaque`, `logger_log(log: opaque, level: i32, msg: str)` |
| `ink` | rut pkg (over `ink_host`) | the `Logger` struct |
| `flow` | rut pkg | the push pipeline (`Flow<E>`, the wrappers — no container dep) |
| `json` | rut pkg (`strbuild` as a dep) | `encode_json` / `decode_json` / `decode_json_bytes` + the serde interfaces and the wrapper families (the keyed table is the `map` primitive) |
| `strbuild_host` / `strbuild` | host pkg + rut pkg | the builder rows; the `StringBuilder` struct |
| `async_host` / `futures` | host pkg + rut pkg | the launcher rows; `launch_future` / `sleep` |
| `http_host` / `http` | host pkg (a mod-tree surface: `net/` + `stream/`) + rut pkg | the std HTTP lanes |
| `sse` | rut pkg (over `http` + `futures`) | the WHATWG `text/event-stream` surface — `EventSource` reconnects + `SseParser` |
| `bench-cross` | host pkg | the crossing-tax benchmark rows |

Keyed collections are **not** a package: `map<K, V>` is a builtin boot
primitive — the literal/index/compound/pair forms, the closed key set,
and the "a set is `map<K, nil>`" rule live on
[Primitive types](primitive-types.md#keyed-tables--mapk-v).

### `ink_host` and `ink` — logging

There is no global output built-in. All logging goes through a
used logger; the host owns the sink, and an uninstalled sink is a silent
no-op — a script cannot accidentally spam an embedded host's stdout.

```rut
use ink::{ Logger };

entry fn main() {
    let log = Logger::new("app");
    log.info(f"started");
}
```

```text
started
```

`Logger::new("app")` constructs through the struct's `new` struct
method — construction is a method call.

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

`Flow<E>` chains the push contract: a drive is an `iterate`-shaped
member (`pub fn iterate(self, emit: fn(E) -> bool)`), and a Flow
wraps one drive in adapter stages — a closure per STAGE, never per
element. Pipelines are
the clarity tier; the fused built-in loops stay the perf tier.

Entry and sink are **interfaces, adopted by naming them in the
wrapping type's head `impl` list** (`struct VecFlow<T> impl
IntoFlow<T>, FromFlow<T>` — conformance is declared, never inferred):
`IntoFlow<E>` is `fn into_flow(self) -> Flow<E>`
— `Flow` itself carries the identity member (a chain re-enters as a
source), and the built-in targets (which can never carry an `impl`
clause) enter through the spelled adapter wrappers `ArrFlow<T>`,
`StrFlow`, and `BytesFlow`, each naming `IntoFlow` on its own head.
`FromFlow<E>` is the no-self sink member
`fn from_flow(it: Flow<E>) -> Self` — carried by the wrapper
`ArrFlow<T>` (with `collected()` unwrapping the `[T]`; a set is
`map<T, nil>` — there is no set wrapper). Nothing is auto-inserted: the
entry is spelled — `Flow::new`, or your value's own `into_flow` — every
time.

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
    nums.push(1); nums.push(2); nums.push(3); nums.push(4);
    // entry → adapters → consumers: one drive, stage by stage
    let picked: Flow<i32> = src(nums)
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
| `ArrFlow<T>` / `StrFlow` / `BytesFlow` | the adapters — one-field wrappers over the container, the field module-private and minted inside `flow` (`from_flow` materializes the array one at the sink); a primitive or bare container cannot carry members, the wrapper does — external code enters through `into_flow()` / `FromFlow`, never by constructing a wrapper |
| `map<R>(f: fn(E) -> R) -> Flow<R>` | transform — introduces a new type variable, so annotate the lambda or spell the type argument; a fn path infers |
| `filter(p: fn(E) -> bool) -> Self` | keep the elements the predicate admits |
| `take(n)` / `skip(n)` | the first `n` / everything after the first `n` — the counter is a record the drive mutates, so a drained stage stays drained |
| `count() -> i32` / `for_each(f)` / `fold<R>(init, f) -> R` / `enumerate() -> Flow<(i32, E)>` | the one-drive consumers |
| `W<T>::from_flow(it: Flow<E>) -> W<T>` | the sink — `FromFlow<E>`'s no-self member, carried by `ArrFlow<T>`; `collected()` unwraps the materialized container |
| `iterate(emit: fn(E) -> bool)` | the raw drive — a plain `pub fn` member; `emit` returning `false` stops. Not a for-of target: `for..of` takes a sequence only — materialize the `[T]` (`ArrFlow::from_flow(pipe).collected()`) and loop that |

**Import the interfaces you spell and the pipeline type**: `use flow::{
Flow, IntoFlow, FromFlow }` — the use-both law names each one.

**Deferred, documented**: a map sink is absent — a map is a primitive
with no flow wrapper family (json's decode-only `JMap*` wrappers are the
precedent such a family would follow), and the primitive's own pair
iteration (`for (const (k, v) of m)`) is the walk. Pipelines carry
element streams; keyed tables are not drained through them.

### The float math surface

```rut
use ink::{ Logger };

entry fn main() {
    let log = Logger::new("t");
    let x = 3.0f64;
    let y = 4.0f64;
    let d = (x * x + y * y).sqrt();
    let a = x.abs();
    let hf = 2.0.sqrt();                   // f32 — unsuffixed literals default f32
    log.info(f"{d} {a} {hf}");
}
```

```text
5 3 1.4142135
```

Float math is the float primitives' own ambient member surface — there
is no package, no `use`, and no host binding anywhere. The members are
declared on `intrinsic primitive f32` / `intrinsic primitive f64` in
builtin's own source, the compiler lowers every call to a per-width
native (`CallNat`) — the
width is the RECEIVER's, so `2.0f64.sqrt()` is the f64 row and
`2.0.sqrt()` the f32 row (unsuffixed literals default f32) — and the
engine executes the row exactly like every other native member
(`s.len()`'s lane). The members (27 per width): `sqrt`,
`floor`, `ceil`, `round`, `trunc`, `exp`, `ln`, `log2`, `log10`, `sin`,
`cos`, `tan`, `asin`, `acos`, `atan`, `sinh`, `cosh`, `tanh`, `pow`,
`atan2`, `hypot`, `copysign`, `fma`, plus the float helpers `abs`,
`min`, `max`, `signum` — each taking the receiver's width for its
arguments and answer. `atan2`'s receiver is the `y` of `atan2(y, x)`;
`fma` is the fused multiply-add; `signum` keeps the JS `Math.sign` law
(`±0` stay `0`, NaN passes through). Constants: the `math` family is
builtin's, spelled `use builtin::math::{ PI }` or qualified `builtin::math::PI`
— f64-only, 14 rows (`PI`, `TAU`, `E`, `SQRT_2`, `LN_2`, `LN_10`,
`LOG2_E`, `LOG10_E`, `INFINITY`, `NEG_INFINITY`, `EPSILON`, `MAX`,
`MIN`, `MIN_POSITIVE` — `inf`/`-inf` for the non-finite pair; no f32
constants exist). Integer numeric methods are builtin's too — every
primitive's members live on the primitive's own body.

### `json` — the serde package

Pure rut, zero host fns — offering json adds no host bindings. Its
container wrapper families are json's OWN source, and `strbuild` is the
plain `dep` that rides along transitively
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
- **Conformance is declared**: your type implements
  `JsonSerialize`/`JsonDeserialize` by naming the interface on its own
  head and spelling the members in its body —
  `struct Row impl JsonSerialize { pub fn encode(self, w: JsonWriter) ->
  nil { .. } }`. json owns the interfaces; a user type must `use` them
  and name them. The declaration is proved once; the entry's
  `T requires JsonSerialize` bound reads it.
- **The wrapper law**: primitives and bare containers never carry an
  `impl` clause — they have no member home. The wrapper families are
  the spelled, per-call manufacture, each naming its interfaces on its
  head: `encode_json(JsonI64::new(64))`, never
  `encode_json(64)` — nothing is auto-inserted, forever.

  | wrapper | wraps | members |
  |---|---|---|
  | `JsonI64` / `JsonF64` / `JsonBool` / `JsonStr` | `i64` / `f64` / `bool` / `str` | both directions (`impl JsonSerialize, JsonDeserialize`); `get()` unwraps |
  | `JsonU64` | `u64` | decode-only — conformance is per-interface, so its head names `JsonDeserialize` alone (an out-of-`i64`-range producer has no encode row); `get()` unwraps |
  | `SOpt<T requires JsonSerialize \| JsonDeserialize>` | `?T` | both; `nil` → `null`, `null` → `nil`; `get()` unwraps (admission needs ANY union member — `SOpt<JsonU64>` admits through `JsonDeserialize` — while the `encode` member is the one a decode-only `T` cannot provide: `` `JsonU64` has no method `encode` ``) |
  | `JsonArr<T requires JsonSerialize \| JsonDeserialize>` | `[T]` | both; `to_arr()` unwraps |
  | `JMapStr<V>` / `JMapI64<V>` / `JMapBool<V>` / `JMapU64<V>` / `JMapBytes<V>` | the primitive `map<K, V>` per key shape | decode-only; `to_map()` unwraps — `JMapBytes` answers the bytes-keys disclosure, and `{}` is a legal empty map |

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
  container wrapper families (json's own source); `strbuild` is the
  plain `dep`, and the keyed wrappers ride the ambient `map<K, V>`
  primitive, so the wrappers' `use` heads resolve in every consumer's
  closure ([dependency kinds](dependency-kinds.md)).
- The writer accumulates through `strbuild`'s `StringBuilder`; the reader
  rides the builtin `code_at`/`starts_with` primitives and O(1) string
  views.

### `strbuild` — the builder

The builder is a host package now (the `ink`/`Logger` pattern): the
`strbuild_host` decl pkg declares the five rows (`sb_new` / `sb_push` /
`sb_push_code` / `sb_len` / `sb_finish`, registered under the
pkg-name scope), and the `strbuild` package wraps them in the
`StringBuilder` struct. builtin ships no string-building machinery; offering
strbuild pairs with the bodies:

```rut
use ink::{ Logger };
use strbuild::{ StringBuilder };

entry fn main() {
    let log = Logger::new("t");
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
| `new()` | grow from small — `StringBuilder::new()` spells it |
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

### `async`, `http`, and `sse`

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
  `SendError` details struct beside the response struct) — async
  only at the points that really wait, and `HttpClient::new()`
  constructs:

  ```rut
  use http::{ HttpClient, ClientQueryMethod };

  let (resp, err) = await HttpClient::new().request()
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

- `builtin` is auto-mounted — every compilation unit is offered the
  engine's own compiled exports, and the package name is reserved
  against user packages. Float math needs no offer at all: the members
  live on the float primitives and the engine executes them
  ([the float math surface](#the-float-math-surface)). `futures` is an
  ordinary tree package: the host offers it
  (`rut_native::tree_pkg(..)`) when the program's surface names it,
  and binds the bodies (`rut_std::async_host::pkg()`) on the chain
  ([embedding](embedding.md)).
  The `rut` CLI offers the tree packages a loose file names by `use`
  ([the rut CLI](cli.md)).
- The rut packages over host rows (`ink`, `strbuild`,
  `futures`, `http`) pull their decl pkg along (`deps`) — the embedder
  pairs the mount with the bodies (`rut_std::logger::pkg()` et al),
  exactly ink + `logger::pkg`. `json`, `flow`, and `sse` pull their
  own wrapper-deps the same way (`sse` is pure rut — `http` +
  `futures` are its deps); there is no special compilation lane —
  every module links ([the compiler pipeline](compiler.md)).
- Generic exports link on their own: instantiation happens where the
  body lives, consumers request it, and `[i64]` is one type
  program-wide ([the compiler pipeline](compiler.md)).
