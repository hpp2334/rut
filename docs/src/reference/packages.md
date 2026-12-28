# builtin and the packages

The packages split in two:

- **`builtin`** — the language's one engine surface. A single package,
  embedded in the toolchain, mounted into every package compile, and
  mirrored to the store (`$RUT_HOME/builtin/`). Its source IS its
  surface: the boot primitives, the three intrinsic structs, the
  engine's `Future<T>` and its typed async surface, the
  intrinsic functions, `NAN`, and the math constants. The compiler is their
  implementer; there is no second signature table and no second host
  package. A user manifest may not name or depend on `builtin` — the
  package name is reserved, and a package staged under the
  name is admitted only as the engine's own bytes.
- **the packages** — the repo's `pkgs/<name>/` directories. One
  package is ONE directory whose `rut/` is an ordinary package
  directory (`rut.jsonc` naming itself + `src/`) that a module
  declares in its manifest `deps` ([project
  structure](project-structure.md)). A package that declares `host
  function` rows either declares **package-local provider artifacts**
  in `host.providers` (committed under `rut/host/<channel>/…`, with a
  `rut-provider` source crate beside it — `pkgs/<name>/host/`, or
  `<dir>/provider/` for other package directories — built by `rut
  provider build`: a portable WASI 0.3 component implementing
  `rut:provider@1.0.0` for `wasi`, or the core ABI v1 lane for
  `native`/`web-wasm`, [providers](providers.md)), or
  declares the exact in-process Rust row `{ "kind": "rust", "abi": 1 }`
  whose implementation is supplied by the embedding Rust binary through
  `rut_host::rust::RustProvider` ([host functions](host-fns.md),
  [embedding](embedding.md)). A `rust` row is declaration-only: no file
  under `host/`, no artifact bytes in the zip/`Spec` (its manifest bytes
  still enter `Spec` and the zip digest), no `provider.lock` entry, and
  no provider crate shipped in the package zip; `rut provider build`/
  `--check` skip rust rows (rust-only clean no-op; mixed rust +
  `web-wasm` builds/checks only the web-wasm row). A pure-rut
  package declares no row and carries no crate — it is source, mounted
  the way every source package is: through a manifest row and the walk.
  Each one is replaceable wholesale; nothing in the engine knows their
  names.

  ```
  pkgs/
  ├── ink/
  │   ├── host/                  # provider source crate (rut-ink)
  │   └── rut/                   # rut.jsonc (host.providers) + src/
  │       └── host/wasi/… + host/web-wasm/…   # committed artifacts
  ├── json/        └── rut/      # pure rut: rut.jsonc ("name": "json") + src/
  └── …
  ```

  There is no package-crate `ZIP`/`pkg()` door and no static host
  injection: a package is source + (when it has external host rows) its
  declared provider artifacts, or source + a `kind: "rust"` manifest
  declaration. The run chain composes the manifest and compiles it; the
  engine selects and binds external provider artifacts by exact `Spec`
  under `ProviderPolicy`, while native wasmtime joins explicit
  `rust_provider`/`rust_provider_for` registrations to `kind: "rust"`
  declarations for the exact `Spec` (the browser ignores rust
  declarations and uses a declared `web-wasm` row).

  | package | provider artifacts | bodies |
  |---|---|---|
  | `ink` | `wasi` (WASI 0.3 component) + `web-wasm` | logger rows (`create_logger`/`logger_log`) over `wasi:cli` stdio / browser console |
  | `http` | `wasi` (WASI 0.3 component) + `web-wasm` | the `net/` + `stream/` rows over `wasi:http` outgoing handler / browser fetch |
  | `flow`, `json`, `sse` | none — pure rut | — |

  `pkgs/` holds production packages only; a test-only package is a
  fixture under `crates/<crate>/tests/data/` (or the shared
  `crates/rut-testkit/tests/data/provider-fixtures/<pkg>/` seam with its
  provider crate — the `rust-host` fixture is a `kind: "rust"` package
  with a Rust provider crate beside it and no artifact file). The
  in-tree `examples/rust-embed-host` example shows a Rust binary wrapping
  a local `rust_host` package whose manifest declares `{ "kind": "rust",
  "abi": 1 }`.

Anything else — `gfx`, `imaging`, your own `my_map` — is an **embedder
package**: an ordinary package whose `host function` rows a package-local
provider artifact implements through manifest `host.providers`
([providers](providers.md)) or the embedding Rust binary implements
in-process through `{ "kind": "rust", "abi": 1 }` and
`rut_host::rust::RustProvider` ([embedding and native
modules](embedding.md), [host functions](host-fns.md)).

## builtin — the primitive set and its source

`builtin` is ONE package, embedded in the toolchain and mirrored to the
store (`$RUT_HOME/builtin/`). Its source lives at
`crates/rut-driver/builtin/` (`rut.jsonc` + `src/`), beside the crate
that embeds it (`crates/rut-driver/src/builtin.rs`); it has no crate, is
never offered as a package or published, and `pkgs/` holds only
production user packages.

| package | kind | carries |
|---|---|---|
| `builtin` | engine surface (rut source) | the primitives, the three intrinsic structs (`DisposalContext`, `StackTrace`, `Weak<T>`) beside the engine's `Future<T>` and its typed async surface (`LaunchedFutureHandle`, `launch_future`, `sleep`, `Either2`, `select2`, `select_all`, `Completer`, `completer`), the intrinsic functions, and the constants (`NAN` + the `math` family); auto-mounted into every package compile |

The **name prelude is exactly the primitive items**: `intrinsic
primitive str`, `intrinsic primitive bytes`, `intrinsic primitive
opaque`, and the integer and float widths' bodies are top-level items
in builtin's source, ambient by kind, in scope in every package
compile with no `use` needed — their member contracts included. (`typeid T`
and `str(x)` are compiler syntax folded before name resolution — not
prelude names.) Everything a program *calls* is builtin's exported
surface and resolves only through `import { .. } from "builtin"` — the
import-gated spellings: `panic`, the codec family
(`encode_utf8`/`decode_utf8`/`decode_utf8_lossy`), `StackTrace` (whose
`StackTrace::capture()` is the capture entry), and the constant `NAN`,
plus every opt-in struct — the stack snapshot `StackTrace`, the
disposal context `DisposalContext`, the weak reference `Weak<T>`, the
engine's `Future<T>`, and the typed async surface laid beside it
(`LaunchedFutureHandle`, `launch_future`, `sleep`, `Either2`,
`select2`, `select_all`, `Completer`, `completer`). The engine mints
futures itself — only source that spells `Future` needs the import;
the typed async names ride `builtin`'s root exports with no package
offer and no `deps` row.
The `[disposal]` marker needs
NO import — the marker word is the designation, not a name. The
ambient/gated split is documented in
[Host functions](host-fns.md) and
[Modules and visibility](modules-and-visibility.md).

### Functions

All import-gated — `import { .. } from "builtin"` names them:

| signature | meaning |
|---|---|
| `panic(msg: str) -> nil` | abort with the message |
| `encode_utf8(s: str) -> bytes` | the UTF-8 octets of `s` |
| `decode_utf8(b: bytes) -> (?str, ?str)` | STRICT decode: success `(str, nil)`, failure `(nil, "invalid UTF-8 at octet {i}")` — exactly one leg non-nil |
| `decode_utf8_lossy(b: bytes) -> str` | the lossy decode — invalid bytes yield U+FFFD |
| `str::from_code(n: u32) -> str` | the 1-codepoint string |

`StackTrace::capture() -> StackTrace` is the `StackTrace` struct's own
capture entry — import the struct (`import { StackTrace } from "builtin"`) and
call the associated function: raw frames only, symbols resolved lazily per
access (see [Classes](#classes)).

`str::join(parts: [str]) -> str` is a `str` **type-method** — ambient
with the primitive, no `use` needed — joining the elements in one pass.

### Primitives and their members

```rut
intrinsic primitive str {
    function len(self) -> i32;                     // codepoints
    function code_at(self, i: i32) -> u32;         // the codepoint at index i
                                             // (traps out of bounds)
    function slice(self, from: i32, to: i32) -> str; // O(1) share, codepoint bounds
    function starts_with(self, head: str) -> bool; // the prefix test; offset cases
                                             // spell `slice(pos, len)` and
                                             // test the window
}

intrinsic primitive bytes {
    function len(self) -> i32;                     // octets
    function slice(self, from: i32, to: i32) -> bytes; // O(1) view [from, to),
                                             // OCTET bounds — the result is
                                             // an ordinary `bytes` cell
}
// type-methods: bytes::zeroed(n) -> bytes, bytes::from(a: [u8]) -> bytes,
// bytes::concat(a: bytes, b: bytes) -> bytes (the fresh owned join —
// the ONE materializer: bytes is immutable, no copy member).
// The str↔bytes conversions are the GATED codec functions:
// encode_utf8(s) -> bytes, decode_utf8(b) -> (?str, ?str) (strict),
// decode_utf8_lossy(b) -> str — `import { .. } from "builtin"` resolves them.

intrinsic primitive opaque {
    function downcast<T>(o: Self) -> ?T;           // nil on mismatch; the checked recovery
}
```

Construction keeps its forms: `opaque(v)` seals, `Weak::new(v)`
wraps (the struct-method construction; the `Weak` name itself is
import-gated — `import { Weak } from "builtin"`) ([opaque](opaque.md),
[weak references](weak-refs.md)).

### Classes

The four are `intrinsic struct`s in `builtin`: the source declares no
field and no public constructor, every member is bodiless
(`public function ..;`), and the compiler lowers each member. The layout is the
engine's — the compiler synthesizes exactly one private `opaque` slot
(field 0) into the compiled type and the descriptor its exports carry,
so the source shows no field. The engine mints each struct by its type name + slot 0.

| struct | members |
|---|---|
| `StackTrace` | `StackTrace::capture()` plus `len() -> i32`, `name(i) -> str`, `line(i) -> i32`, `col(i) -> i32`, `render() -> str` — **import-gated**: `import { StackTrace } from "builtin"` |
| `Weak<T>` | `Weak::new(v)` (traps at runtime on nil and on a non-reference `T`), `upgrade() -> ?T` — `nil` once the referent died. **import-gated** — `import { Weak } from "builtin"` |
| `DisposalContext` | no public members — the engine-minted parameter of a `[disposal]` member; it exists so the context can grow without touching the marker's signature |

### Engine contracts — the marker and the future

The engine's contracts are spellings on types, standing alone — no
interface machinery behind them:

| contract | spelling | notes |
|---|---|---|
| `[disposal]` | `function <free>(self, cx: DisposalContext)` in the type's body | the cell-death contract: the engine calls it at refcount zero ([the Rc heap](rc-heap.md)); `DisposalContext` is **import-gated** — `import { DisposalContext } from "builtin"`. The one marker — every other bracket word refuses: "`[fragile]` is not a designated surface — the only marker is `[disposal]`" |
| `Future<T>` | the engine's own type kind — one cell: a source (guest poll function/state record, host future, timer, race, completer), its settled answer or trap, its waiter registrations | every async producer's answer ([async and await](async.md)); **import-gated** — `import { Future } from "builtin"`. The typed async names (`launch_future`, `sleep`, `select2`, `select_all`, `completer`, `Completer`, `Either2`, `LaunchedFutureHandle`) ride the same `builtin` exports. No source field, no source constructor — the engine mints the cell |

The ENGINE runs without any of them — async tasks and the fused
`for..of` loops never consult user scope: a module that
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
behind `import { NAN } from "builtin"`; the `math` family rides its
namespace — `import { math } from "builtin"`, then qualified `math::PI`.
The family is f64-only: the width falls out of the float members
(`x.sqrt()`), never the constants (the full list lives in
[the float math surface](#the-float-math-surface)).

## The packages

Every package below is an ordinary source package — every module
compiles into the one program ([the compiler pipeline](compiler.md)). A package may carry
`host function` rows beside its structs: the rows are part of the package's
own module tree, and the package's declared provider artifacts (or an
in-process `kind: "rust"` declaration) implement them
([providers](providers.md), [host functions](host-fns.md)).

| package | surface |
|---|---|
| `ink` | the logger — the `create_logger`/`logger_log` host rows beside the `Logger` struct |
| `flow` | the push pipeline (`Flow<E>`, the wrappers — no container dep) |
| `json` | `encode_json` / `decode_json` / `decode_json_bytes` + the serde interfaces and the wrapper families (the keyed table is the `map` primitive) |
| `http` | the HTTP lanes — the host rows in the pkg's own `net/` + `stream/` mods, the `HttpClient` face over them |
| `sse` | the WHATWG `text/event-stream` surface — `EventSource` reconnects + `SseParser` |

The async surface is not a package: `Future<T>` and the typed async
names (`LaunchedFutureHandle`, `launch_future`, `sleep`, `Either2`,
`select2`, `select_all`, `Completer`, `completer`) are `builtin`'s root
exports — auto-mounted into every package compile with no package offer
and no `deps` row ([async and await](async.md), [launched
futures](launched-futures.md), [host futures](host-futures.md)). The
seven raw launcher rows (`launch`, `abort`, `sleep`, `race2`,
`race_all`, `completer`, `resolve`) are `builtin`'s package-private
implementation rows: not exported, with no `builtin::launcher`
namespace, no `builtin.launcher` capability, and no mount or offer step.

Keyed collections are **not** a package: `map<K, V>` is a builtin boot
primitive — the literal/index/compound/pair forms, the closed key set,
and the "a set is `map<K, nil>`" rule live on
[Primitive types](primitive-types.md#keyed-tables--mapk-v).

### `ink` — logging

There is no global output built-in. All logging goes through a
used logger; the host owns the sink, and an uninstalled sink is a silent
no-op — a script cannot accidentally spam an embedded host's stdout.

```rut
import { Logger } from "ink";

offer function main() {
    let log = Logger::new("app");
    log.info(f"started");
}
```

```text
started
```

`Logger::new("app")` constructs through the struct's `new` struct
method — construction is a method call.

| method | level passed to `logger_log` |
|---|---|
| `debug(msg)` | 0 |
| `info(msg)` / `log(msg)` | 1 |
| `warn(msg)` | 2 |
| `error(msg)` | 3 |

Embedder side: nothing to code — `ink` declares its `wasi` 0.3
component (`wasi:cli`/`wasi:clocks`/`wasi:random`) and `web-wasm`
(console) provider artifacts in its manifest; the native engine's
`ProviderPolicy::new()` grants the catalog v2 `wasi:cli` capability by
default, and output lines arrive through `HostEngine::take_output_lines`
(the browser's console capability appends to `RunResult.lines`). See
[providers](providers.md).

### `[T]` — the builtin sequence

`[T]` is not a package: it is the one builtin sequence, growable in
place ([Built-in generic types](builtin-generic-types.md)).

| member | meaning |
|---|---|
| literal `[a, b, c]`, repeat `[v; n]`, empty `let xs: [T] = [];` + `push` | construction |
| `push(v) -> nil` / `pop() -> T` | append; `pop` returns the removed element and **traps on empty** |
| `get`/`set` via `v[i]`, `for (x of v)` | compiler-lowered; element reads/writes are plain `T`, and `for` snapshots the length at entry |
| `len() -> i32` | the live element count |
| `slice(from, to) -> [T]` | compiler-lowered O(1) share of the receiver's block; a copy paid on first write |

`[u8]` is the mutable byte builder: `bytes::from(a)` shares the array's
live window as the immutable `bytes` (the array's first write copies);
`bytes::zeroed(n)` allocates a zeroed buffer. `[T]` has no declared members, so it never satisfies an
interface — `ArrFlow<T>` and `JsonArr<T>` are its member-bearing
wrappers.

### `flow` — the push pipeline

`Flow<E>` chains the push contract: a drive is an `iterate`-shaped
member (`public function iterate(self, emit: function(E) -> bool)`), and a Flow
wraps one drive in adapter stages — a closure per STAGE, never per
element. Pipelines are
the clarity tier; the fused built-in loops stay the perf tier.

Entry and sink are **interfaces, adopted by naming them in the
wrapping type's head `implement` list** (`struct VecFlow<T> implement
IntoFlow<T>, FromFlow<T>` — conformance is declared, never inferred):
`IntoFlow<E>` is `function into_flow(self) -> Flow<E>`
— `Flow` itself carries the identity member (a chain re-enters as a
source), and the built-in targets (which can never carry an `implement`
clause) enter through the spelled adapter wrappers `ArrFlow<T>`,
`StrFlow`, and `BytesFlow`, each naming `IntoFlow` on its own head.
`FromFlow<E>` is the no-self sink member
`function from_flow(it: Flow<E>) -> Self` — carried by the wrapper
`ArrFlow<T>` (with `collected()` unwrapping the `[T]`; a set is
`map<T, nil>` — there is no set wrapper). Nothing is auto-inserted: the
entry is spelled — `Flow::new`, or your value's own `into_flow` — every
time.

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
    nums.push(1); nums.push(2); nums.push(3); nums.push(4);
    // entry → adapters → consumers: one drive, stage by stage
    let picked: Flow<i32> = src(nums)
        .map(function(x: i32) -> i32 { return x * 10; })
        .filter(function(x: i32) -> bool { return x > 15; });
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
| `map<R>(f: function(E) -> R) -> Flow<R>` | transform — introduces a new type variable, so annotate the lambda or spell the type argument; a function path infers |
| `filter(p: function(E) -> bool) -> Self` | keep the elements the predicate admits |
| `take(n)` / `skip(n)` | the first `n` / everything after the first `n` — the counter is a record the drive mutates, so a drained stage stays drained |
| `count() -> i32` / `for_each(f)` / `fold<R>(init, f) -> R` / `enumerate() -> Flow<(i32, E)>` | the one-drive consumers |
| `W<T>::from_flow(it: Flow<E>) -> W<T>` | the sink — `FromFlow<E>`'s no-self member, carried by `ArrFlow<T>`; `collected()` unwraps the materialized container |
| `iterate(emit: function(E) -> bool)` | the raw drive — a plain `public function` member; `emit` returning `false` stops. Not a for-of target: `for..of` takes a sequence only — materialize the `[T]` (`ArrFlow::from_flow(pipe).collected()`) and loop that |

**Import the interfaces you spell and the pipeline type**: `import {
Flow, IntoFlow, FromFlow } from "flow"` — the edge names each one.

**Deferred, documented**: a map sink is absent — a map is a primitive
with no flow wrapper family (json's decode-only `JMap*` wrappers are the
precedent such a family would follow), and the primitive's own pair
iteration (`for (const (k, v) of m)`) is the walk. Pipelines carry
element streams; keyed tables are not drained through them.

### The float math surface

```rut
import { Logger } from "ink";

offer function main() {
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
is no package, no `use`, and no host row anywhere. The members are
declared on `intrinsic primitive f32` / `intrinsic primitive f64` in
builtin's own source, the compiler lowers every call to a per-width
runtime helper — the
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
builtin's, spelled `import { math } from "builtin"` and qualified `math::PI`
— f64-only, 14 rows (`PI`, `TAU`, `E`, `SQRT_2`, `LN_2`, `LN_10`,
`LOG2_E`, `LOG10_E`, `INFINITY`, `NEG_INFINITY`, `EPSILON`, `MAX`,
`MIN`, `MIN_POSITIVE` — `inf`/`-inf` for the non-finite pair; no f32
constants exist). Integer numeric methods are builtin's too — every
primitive's members live on the primitive's own body.

### `json` — the serde package

Pure rut, zero host functions and zero deps — offering json adds no
host rows or provider artifacts. Its container wrapper families are json's OWN source
([dependency kinds](dependency-kinds.md)).

```rut
function encode_json<T requires JsonSerialize>(v: T) -> (?str, ?EncodeJsonError);
function decode_json<T requires JsonDeserialize>(s: str) -> (?T, ?DecodeJsonError);
function decode_json_bytes<T requires JsonDeserialize>(b: bytes) -> (?T, ?DecodeJsonError);

export interface JsonSerialize   { function encode(self, w: JsonWriter) -> nil; }
export interface JsonDeserialize { function decode(r: JsonReader) -> (?Self, ?DecodeJsonError); }
```

The cursor law: a cursor speaks JSON grammar, width lives in the schema
(the wrappers), and the entry owns the one terminal door. The reader and
writer share one name per production (`begin_object`, `begin_array`,
`key`, `string`, `number`/`int`/`float`, `boolean`, `null`, `end_object`,
`end_array`, `finish`, `error`); the advance owns the comma, and a
member/element after the first requires one.

- **The pair law**: `(?T, ?E)` with exactly one nil — success = `(value,
  nil)`, failure = `(nil, err)`. Encode reports through the sink:
  `function encode(self, w: JsonWriter) -> nil`, and a member that must fail
  calls `w.fail(kind)`; the entry's `finish()` owns the terminal pair.
- **Direct decode**: no intermediate document; a type's `decode` reads its
  expectations straight off the cursor. A `JsonArr<Row>` decode grows one
  `[Row]` with `push` and mints exactly the program's values, once.
- **Conformance is declared**: your type implements
  `JsonSerialize`/`JsonDeserialize` by naming the interface on its own
  head and spelling the members in its body —
  `struct Row implement JsonSerialize { public function encode(self, w: JsonWriter) ->
  nil { .. } }`. json owns the interfaces; a user type must `use` them
  and name them. The declaration is proved once; the entry's
  `T requires JsonSerialize` bound reads it.
- **The wrapper law**: primitives and bare containers never carry an
  `implement` clause — they have no member home. The wrapper families are
  the spelled, per-call manufacture, each naming its interfaces on its
  head: `encode_json(JsonI64::new(64))`, never
  `encode_json(64)` — nothing is auto-inserted, forever.

  | wrapper | wraps | members |
  |---|---|---|
  | `JsonI64` / `JsonF64` / `JsonBool` / `JsonStr` | `i64` / `f64` / `bool` / `str` | both directions (`implement JsonSerialize, JsonDeserialize`); `get()` unwraps |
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
  container wrapper families (json's own source), with no plain
  `deps`; the keyed wrappers ride the ambient `map<K, V>` primitive, so
  the wrappers' `use` heads resolve in every consumer's closure
  ([dependency kinds](dependency-kinds.md)).
- The writer accumulates through a piece list (`[str]`, one piece per
  append) joined once at `finish()` with `str::join`; the reader rides
  the builtin `code_at`/`starts_with` primitives and O(1) string views.

### String accumulation

No string-builder package or struct is needed. Within one function the
local accumulator idiom `out = f"{out}{piece}"` is recognized by the
compiler and appends in place — amortized O(1) per piece, linear in the
total output ([f-strings](literals-and-inference.md)). Across calls (or
when a reusable piece list reads better), keep a `[str]` and join once
with the ambient `str::join(parts)`:

```rut
import { Logger } from "ink";

offer function main() {
    let log = Logger::new("accumulate");
    let out = "count:";
    for (let i of [1, 2, 3]) {
        out = f"{out} {i}";
    }
    let parts: [str] = ["rut", "runs"];
    log.info(f"out={out} joined={str::join(parts)}");
}
```

```text
out=count: 1 2 3 joined=rutruns
```

### `http` and `sse`

- `http` declares the transport rows (three async, five sync
  readbacks) in its own module tree — `net/` carries the send + the
  response readbacks, `stream/` the body lanes ([project
  structure](project-structure.md)); the same package wraps them in `HttpClient`
  / `RequestBuilder` / `Request` / `Response` / `ByteStream` (+ the
  `SendError` details struct beside the response struct) — async
  only at the points that really wait, and `HttpClient::new()`
  constructs:

  ```rut
  import { HttpClient, ClientQueryMethod } from "http";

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
  `read_error()`/`error()` goes non-nil and stays. The portable native
  lane is a WASI 0.3 component over `wasi:http` (its outgoing handler,
  driven by the host's `wasmtime-wasi-http` p3 host worker); the browser
  rides `browser:fetch`; no per-host native `http` artifact is shipped,
  and any embedder can bind its own transport
  ([embedding](embedding.md)).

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

  **Cancel is the wire-abort.** Cancelling the future waiting on a row
  future — a `select2`/`select_all` loser, or
  `LaunchedFutureHandle::abort()` ([launched futures](launched-futures.md)) — calls the host-future cancel hook, which
  reaches the provider's cancel barrier: the response's chunk source is
  marked, the pump stops between chunks, the connection closes, and
  remaining readers degrade to `nil` with `read_error() == "cancelled"`
  — never a trap. Disclosed edges:

  - cancel lands BETWEEN chunks — a blocking read already in flight
    still completes, and its bytes arrive as data;
  - a cancel before the headers (`send` still waiting) is best-effort:
    the worker runs to its blocking completion and the late response is
    simply never taken;
  - the abort reaches the wire only when the HOST future itself is
    cancelled (a `select2`/`select_all` loser, or `abort()` over the
    launched row future — [the host futures bridge](host-futures.md));
    a user wrapper cancelled above its `await` only cancels its own
    state record, so its host child runs to completion;
  - an abandoned stream — minted, never drained, never cancelled — holds
    its pump at the budget plateau: the connection and the ~1 MiB queue
    stay until the reading task is cancelled or the session ends.
    Bounded, but not free: cancel what you stop reading.
- `sse` is pure rut over the bytes pair — no host rows of its own —
  with one dep: `http` (the client, for `EventSource`'s reconnects); its
  delay uses `sleep` from auto-mounted `builtin`. It owns the WHATWG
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
  best-effort — a waiting `next()` task reaches its cancel check and
  unwinds through the queued disposal drain.
  `last_event_id()`/`retry_hint()` are observability readbacks of the
  spec's buffer and reconnection time. For non-http byte sources,
  `SseParser` is the sync engine — `feed(chunk)` / `next()` — the
  same grammar, no connection.

## Offering

- `builtin` is auto-mounted — every package compile is offered the
  engine's own compiled exports, and the package name is reserved
  against user packages. Float math needs no offer at all: the members
  live on the float primitives and the engine executes them
  ([the float math surface](#the-float-math-surface)). The typed async
  surface (`Future<T>`, `launch_future`, `sleep`, `select2`,
  `select_all`, `completer`, `Completer`, `Either2`,
  `LaunchedFutureHandle`) rides the same auto-mounted `builtin` root
  exports: no package offer, no crate door, no `deps` row
  ([launched futures](launched-futures.md), [embedding](embedding.md)).
  The `rut` CLI installs the bodies of the packages it links; a
  program's sources come from its manifest's own rows
  ([the rut CLI](cli.md)).
- The packages over host rows (`ink`, `http`) carry their rows in
  their own module trees and their implementations in manifest-declared
  external provider artifacts (`wasi` 0.3 component / `native` /
  `web-wasm`, committed under `rut/host/<channel>/…`); a package may
  instead declare the exact
  in-process Rust row `{ "kind": "rust", "abi": 1 }`, whose rows the
  embedding Rust supplies as `rut_host::rust::RustProvider` with no
  artifact file. Mounting the source zip (through a manifest row or
  `mount_package`) brings external artifacts too; the engine selects
  and binds them under `ProviderPolicy`, while native wasmtime joins
  explicit Rust registrations against the rust declarations. The
  browser ignores rust declarations and selects a declared `web-wasm`
  row; a package demanding rows covered only by rust fails browser boot
  loudly missing a `web-wasm` provider ([providers](providers.md),
  [host functions](host-fns.md), [embedding](embedding.md)).
  `flow` and `json` are pure rut with no plain deps; `sse` is pure rut
  over its `http` dep (its delay uses `builtin`'s `sleep`) — no
  artifacts and no crate: they are source, mounted through a manifest
  row; there is no special compilation lane — every module compiles into
  the one program ([the compiler pipeline](compiler.md)).
- Generic exports instantiate on their own: instantiation happens where
  the body lives, consumers request it, and `[i64]` is one type
  program-wide ([the compiler pipeline](compiler.md)).
