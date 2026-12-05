# rut examples — the runnable projects

Six Cargo projects, six workspace members — six runnable end to end
(five on the console, one in a browser), plus one parse-only corpus
example:

| Project | Run | Demonstrates |
|---|---|---|
| [`00-todolist/`](00-todolist/) | `cargo run -p todolist` | an `entry fn` surface over a rut `struct` — the host drives CRUD through `opaque` handles, and the list is a builtin `[Todo]` |
| [`01-sort/`](01-sort/) | `cargo run -p sort` | a sorting library behind one dispatcher entry; `Result` at the boundary, known-input gates |
| [`02-digest/`](02-digest/) | `cargo run -p digests` | byte-level codecs and hashes (MD5/SHA/base64/CRC/FNV), the host as test oracle |
| [`03-plugin/`](03-plugin/) | `cargo run -p plugin` | a module directory + [`.rutbundle`](../docs/src/reference/bundles.md) chat-moderator plugin; re-entrant `vm.call`, both `opaque` directions; the moderator's muted list is a builtin `[str]`, and the pack carries its own closure inside the published bundle |
| [`04-custom-async/`](04-custom-async/) | parse-only — no runnable harness yet (the disclosed follow-up); the dir carries its `rut.jsonc` for the shape law | a user-written launcher (`launch_custom`) over the CLOSED builtin `Future` struct — per-checkpoint stats, cancellation probes read as data inside the async body (`cx.cancelled()`), resume state at each checkpoint (`cx.checkpoint()`). The engine mints every future (`async fn`/`async {}`/`sleep`); a user type cannot BE a future. `await` targets engine-woven futures — `select2`/`select_all` are the competition surface (`join` on a launched receipt is compile-gated in this build) |
| [`05-todolist-web/`](05-todolist-web/) | `cargo test -p todolist-web` + `node tests/e2e-browser.mjs` | the full page app: a todolist with a simulated server (request table + per-kind `tim_after` latency) whose brain is pure rut — ten DOM/timer crossings over web_sys on wasm32, the fake-DOM twin as the cargo gate, a through-the-artifact e2e in node and Firefox headless; the wasm mirror takes the std source zips (`mount_bundle_bytes` over `include_bytes!` — the keyed table is the VM's primitive `map`, so no host group rides) |
| [`06-github-viewer-cli/`](06-github-viewer-cli/) | `cargo run -p rgh -- --repo=… --ref=… list` | `rgh` — a GitHub viewer over the jsDelivr CDN whose brain is rut (`mod.rut`, an ASYNC free fn over the redesigned std `rut/http` lane): argv carving, the tree JSON decode, and the human-size formatter run in the VM; `send` resolves at headers, the list drains in one body await, the download walks the byte stream chunk by chunk through the sync `append_file` row; the embedder launches the brain (`boot` + `launch_future`), rides the engine's driving loop to idle, exits with the brain's i32; the offline suite rides the fixture lane keyed on method+URL with virtual-clock chunk arrival; the std closure mounts through the project manifest (`rut.jsonc` — the url carrier), with `http` riding the committed source zip (sha256-pinned) and the generic owners on path rows (the tree checkout is this example's hermetic test input; their zips would serve the shapes the same way — the source carries the template bodies) |

Every rut program here is a module dir with a `rut.jsonc` — the
manifest is the deps carrier, and since the nameability law it is the
declaration table too: a pkg may `use` exactly the heads its own
manifest names (mounting stays transitive, but a head riding someone
else's `deps` is mounted-not-nameable — the D5 diagnostic names the
mount edge and the row to add; the old ambient tier is gone).
`02` declares its third-party pkg as a URL row pinned to the
committed artifact (`json` — a generic owner, served from the committed
source zip and monomorphizing at the link); `00` and `01` declare no
deps. Their embedders (`src/main.rs`,
`tests/session.rs`) mount through the manifest lane
(the packer over the primed depot — the committed artifacts ARE the
depot, the gates never touch the network) instead of in-code
`mount_dir` calls — same host half, new mount lane. `03`'s plugin
rides no third-party row: its `[str]` and pack closure are its own,
and its pack lane reads the same primed depot, carrying that closure
inside the plugin's own published bundle. `04`'s manifest is the
shape law alone: parse-only, nothing loads that dir yet.

Short, self-contained programs — the classics — live in
[`demo/src/examples/`](../demo/src/examples/): the playground imports
them raw, and `crates/rut-cli/tests/playground.rs` compiles and runs
every one against its `.expected` sidecar. The parser conformance suite
([the frontend](../docs/src/reference/frontend.md)) walks both trees.

## Std from a CDN — what a url row delivers

The std tree ships as committed per-package source zips
(`dist/std/<pkg>.zip`, cut + freshness-gated by
`scripts/pack-std.cjs`), served by jsDelivr at an immutable
`@std-vNN` tag and pinned by sha256 — the pin is law at the mount door
on every load, offline or not (the committed artifact IS the cache; a
project manifest is the only url carrier, and the embedder seeds the
fetcher from it — [embedding](../docs/src/reference/embedding.md)).
Only the CURRENT cut is committed: the `dist/std/` working mirror plus
the `dist/std-vNN/` envelope of the latest tag. Old tags serve their
own immutable commits, but this toolchain reads wire 13 only — stale
bytes re-pack, they are never fetched back.
The delivery is the engine's instantiation law: a compiled bundle
carries its pack closure's instantiations in its ledger and its
generic bodies as templates inside the binaries — so the
CDN delivers **host surfaces**, **concrete-class
libs** (`http` — 06 rides it), **and the generic owners** (`flow`,
`json`, `futures` — the examples' `JsonArr<Todo>` and map
shapes monomorphize from the templates at the link). And every
bundle is CLOSED: a bundle-mounted json carries its `strbuild`
group inside, so its wrappers resolve wherever it
travels ([dependency kinds](../docs/src/reference/dependency-kinds.md),
[module bundles](../docs/src/reference/bundles.md)).

## Packages and manifests — the two dep tables

Every package carries a `rut.jsonc` (the
[project structure reference](../docs/src/reference/project-structure.md)
— `03-plugin`'s `plugin/` and `server/` are the in-tree examples). The
grammar is strict at the top level — two dep tables and nothing else:
**`[deps]`** — transitively mounted, and the declaration table (a pkg
may `use` exactly the heads it names); **`[dev-deps]`** — mounted only
while building the pkg itself, never in a consumer's world, `path`
rows only. Any other top-level key refuses naming the key — a retired
table (`peer-deps`) or flag (`inline`) is an unknown key now.

The motivating case is still json's wrapper families over other
builtin containers: json cannot grow members on `[T]` (a bare array has
no inherent members to extend), so the array shapes ride the WRAPPER
family in json's own source (`JsonArr<T>`), and the map shapes ride the
ambient `map<K, V>` primitive (`JMapStr<V>`, …); `strbuild` is the one
plain dep riding along transitively — the pinned grammar:

```jsonc
// rut/json/rut.jsonc
{
  "name": "json",

  "deps": {
    "strbuild": { "path": "../strbuild" }
  }
}
```

(every json consumer gets the whole surface; a packed json bundle is
CLOSED — its `deps/` carries the strbuild group, so
the wrappers' `use` heads resolve wherever json travels.)

Decisions this batch landed, visible in the examples:

- **Shared transitive deps compose** — two packages both riding a
  shared transitive pkg mount one body (first-mount-wins) instead of
  colliding, so
  [`05-todolist-web`](05-todolist-web/)'s `appkit` single-splice
  wrapper retires as a NECESSITY: it was the workaround for the
  duplicate-definition trap; it stays legal (one use, one leaf) and
  the example is untouched. (The retirement has since been EXECUTED by
  the todolist-restructure batch — the example's packages mount
  separately under the manifest route, appkit proven dead by
  P1/P2/P3.)
- **The pack door stamps the wire** — [`03-plugin`](03-plugin/)'s
  `plugin/rut.jsonc` is the plain directory grammar: no version pair
  (the pair retired from directory manifests — the version lives in
  the bundle container), and `rut pack` stamps
  `format_version = 13` into the packed manifest at the pack door
  ([bundles](../docs/src/reference/bundles.md)). Dep groups ride the
  archive under their identity dirs; the loader accepts exactly 13
  and refuses anything else.

Not here, on purpose: registry/index deps and version-range selection
— `[deps]` resolves by exact name, not a package manager.

## Capability is declared — the interface law

Capability is declared as an `interface` and adopted by naming it on a
type's head: a type implements an interface by spelling **`impl I` on
its own head** and keeping the required members in its own body — there
is no `impl Trait for Type` block, no pair placement rule, no orphan
rule (the
[interfaces reference](../docs/src/reference/interfaces.md), the
compiler's law). 02-digest's `Json` is the cross-pkg case: json owns
the `JsonSerialize` interface, `Json` is that file's, and `Json`'s head
names `impl JsonSerialize` while its body spells
`pub fn encode(self, w: JsonWriter) -> nil`.

The motivating case is still json's wrapper families over other
builtin containers: json cannot grow members on `[T]` (a bare array has
no inherent members to extend), so the array shapes ride the WRAPPER
family in json's own source (`JsonArr<T>`), and the map shapes ride the
ambient `map<K, V>` primitive (`JMapStr<V>`, …); `strbuild` is the one
plain dep riding along transitively — the pinned grammar:
- **The bounds are load-bearing** — `fn f<T requires Shape>` /
  `struct W<T requires Shape>` admit only declared conformers at every
  instantiation, and an interface-typed value (`a: Shape`) boxes
  through a per-type itable the compiler fills at the boundary the
  declaration admitted.
- **The declaration is auditable by grep** — "who implements
  `JsonSerialize`" is "whose head names `JsonSerialize`", one
  answer in the type's own module. Conformance attaches where the
  type lives: a third-party implementation over a used type does not
  exist (the type's members and its clause live where the type was
  declared).

The full law: [interfaces and
dispatch](../docs/src/reference/interfaces.md).

## The std `json` package — the surface, the rulings, the run recipe

`rut/json/` is a std pkg — pure rut, zero host
fns, the [stdlib rules](../docs/src/reference/stdlib.md) are its law.
Three entries and two interfaces:

```rut
fn encode_json<T requires JsonSerialize>(v: T) -> (?str, ?EncodeJsonError);
fn decode_json<T requires JsonDeserialize>(s: str) -> (?T, ?DecodeJsonError);
fn decode_json_bytes<T requires JsonDeserialize>(b: bytes) -> (?T, ?DecodeJsonError);

interface JsonSerialize   { fn encode(self, w: JsonWriter) -> nil; }
interface JsonDeserialize { fn decode(r: JsonReader) -> (?Self, ?DecodeJsonError); }
```

The motivating case is still json's wrapper families over other
builtin containers: json cannot grow members on `[T]` (a bare array has
no inherent members to extend), so the array shapes ride the WRAPPER
family in json's own source (`JsonArr<T>`), and the map shapes ride the
ambient `map<K, V>` primitive (`JMapStr<V>`, …); `strbuild` is the one
plain dep riding along transitively — the pinned grammar:

The cursor law: a cursor speaks JSON grammar, width lives in the schema
(the wrappers), and the entry owns the one terminal door. Both sides
share one name per production (`begin_object`, `begin_array`, `key`,
`string`, `number`/`int`/`float`, `boolean`, `null`, `end_object`,
`end_array`, `finish`, `error`); the advance owns the comma, and a
member/element after the first requires one.

The locked rulings, user-visible as spells:

- **`(?T, ?E)` with EXACTLY-ONE-NIL**: success is `(value, nil)`,
  failure is `(nil, err)` — never a non-nullable `E`, never both
  halves filled. Encode reports through the sink (`fn encode(self,
  w: JsonWriter) -> nil`; an impl that must fail calls `w.fail(kind)`),
  and the entry's `finish()` owns the terminal pair: `let (s, e) =
  encode_json(v);` then check `e == nil`.
- **`Self`, not a `<T>` param, on `JsonDeserialize`** — you cannot
  decode an A-reader into B; the decode member's `Self` IS the type.
- **The streams are never nilable** (`w: JsonWriter`, `r: JsonReader`): [by-reference](../docs/src/reference/by-reference-and-nullable.md)
  sharing is the default; `?` only where
  absence is a legitimate state.
- **`decode_json_bytes` is strict UTF-8** — `bytes::decode()` is lossy,
  so the bytes entry validates first (invalid octets → `InvalidUtf8`,
  never a silent U+FFFD). That is why there are two decode entries:
  [type aliases](../docs/src/reference/type-aliases.md) keep `str | bytes`
  params illegal.
- **The error shapes** are the kind/details split
  ([enums](../docs/src/reference/enums.md)):
  `DecodeJsonError { kind, at, got, expected }` and
  `EncodeJsonError { kind, at, path }` — `path` is the lazily-built
  `$.rows[3].name` spelling, assembled only on failure.
  `EncodeErrorKind::Misuse` is data, not a clamp: an unbalanced stack,
  a close of the wrong kind, a key outside an object, or a dangling
  key.

The fusion interplay: the happy path mints `(str, nil)` shaped
pairs — and in `return encode_json(v);` the pair never exists: the
return-position destructure (02ced3e) dissolves the mint. Every
consumer of this pkg rides that lowering, which makes json the
fusion's real-world proof (the bench row's fuel is the witness).

The honest scoreboard: json is the bench suite's weakest lane vs
QuickJS — `json-roundtrip` runs **23.1×** qjs net (930.9 vs 40.3 ms
on the same 204 KB document). The pkg's DIRECT decode mints only the
program's own values, but every classify/carve is interpreter
dispatch, while the qjs twin rides the engine's own `JSON.parse` +
`JSON.stringify`. The row is the baseline future json-side engine
phases measure against (`benches/README.md`'s performance log has the
full entry).

The run recipe:

- **A module dir** (the full world): `[deps]` json by path — json's
  own `deps` pull `strbuild` along, and the map wrapper
  families ride the ambient `map<K, V>` primitive, so the whole serde
  surface is always in the closure. `rut run <dir>` runs it.
- **The worked example**: `cargo run -p digests`
  ([`02-digest/`](02-digest/)) — its encode half is `Json`, whose head
  names json's `JsonSerialize` interface (the members are in its own
  body), golden-tested against serde_json (9/9).
- **The bench row**: `node benches/run.mjs --workload json-roundtrip`.

## The std `strbuild` package — the struct contract, the mut law, the row

`rut/strbuild/` is a std pkg — a rut struct over
the HOST builder (the `ink`/`Logger` pattern): the `strbuild_host`
decl pkg declares the five rows (`sb_new`/`sb_push`/`sb_push_code`/
`sb_len`/`sb_finish`, registered under the pkg-name scope), the
bodies live in `rut-std` (`strbuild::pkg()`), and core ships zero
string-building machinery. The whole rut contract is one struct:

```rut
pub struct StringBuilder {
    out: opaque;   // the host box — the whole pkg is this field
}

impl StringBuilder {
    fn new() -> Self;                   // grow from small
    fn with_cap(cap: i32) -> Self;      // pre-size to an octet HINT
    fn append(self, value: str);    // the one appender (in place,
                                        //   amortized O(|s|))
    fn append_code(self, cp: u32);  // one codepoint (invalid
                                        //   scalars mint U+FFFD)
    fn len(self) -> i32;                // codepoints so far, O(1)
    fn build(self) -> str;              // the ONE materialization —
}                                       //   the builder KEEPS its buffer
```

That is the whole surface, closed on the record:
`clear`/`reserve`/`capacity`/`append_char`/`append_i64` are ABSENT ON
RECORD — no host fn, no call site (adding one is a surface conversation
for zero need). The rulings, user-visible as spells:

- **The mut law is [by-reference sharing](../docs/src/reference/by-reference-and-nullable.md),
  not copying.** A binding shares
  the ONE instance cell, whose `out` slot shares the ONE host box:
  appends through an alias — or through a plain `b: StringBuilder`
  parameter — land in the CALLER's document, visible through the
  original. Copies happen at exactly two engineered points:
  `build()`'s materialization and `grow`'s prefix move. `build()`
  twice answers the same text; the built `str` is immune to later
  appends.
- **`with_cap` is a hint, not a promise** — honored as the mint
  allocation (the host struct-rounds it, engine-style), advisory as
  behavior: every cap answers identical content and `len`; a negative
  hint is the host fn's `Invalid` trap.
- **`append_code` inherits the engine's rule**: a surrogate mints
  U+FFFD at the host fn — the `str::from_code` rule, decided below the
  pkg.
- **Growth is budgeted**: every geometric grow consults the embedder's
  heap budget BEFORE it grows (`charge_public`), so the wasm cap
  governs builder growth exactly as it governs engine allocations.

json is the reference consumer: its writer's accumulator IS a
`StringBuilder` field (`[deps] strbuild` — the wrapper families never
touch the builder).

The scoreboard is the suite's surprise: on the pkg's own row,
**rut is AHEAD of QuickJS** — 0.42× net (352.6 vs 842.5 ms; node's
JIT leads at 233.1 ms). The JS idiom (`Array#push` + `Array#join("")`
per round) re-materializes the whole rope per round; the builder
appends in place and materializes once. Pins: fuel 162,285,165, VM
heap peak 22,028,108 B (`benches/README.md`'s strbuild sections have
the full entry + the optimization ledger).

The run recipe:

- **A module dir**: `[deps]` strbuild by path — `rut run <dir>`.
- **A taste in ten lines**:
  `let b = StringBuilder::with_cap(1024); b.append(f"..."); ...; let s = b.build();`
- **The bench row**: `node benches/run.mjs --workload strbuild`.

## The keyed collections — one primitive table

`map<K, V>` is the language's one keyed collection — a core boot
primitive, not a package: no host package, no crossing, no `opaque`
key/value box, and no embedder row. The key set is closed
(`i8 | … | bytes`, checked at every concrete formation); a read answers
`?V`, a hit returns the stored cell (two reads of one key name one cell
until a replace, and a held alias keeps the old cell alive), and
iteration yields the entry pair `(K, V)` in birth order. A set is the
unit map `map<K, nil>` — keys only. The literal/index/compound/pair
forms live on
[Primitive types](../docs/src/reference/primitive-types.md#keyed-tables--mapk-v).

The JSON wrapper family rides the same table: `JMapStr<V>` /
`JMapI64<V>` / `JMapBool<V>` / `JMapU64<V>` / `JMapBytes<V>` are
decode-only wrappers over `map<K, V>`. A `bytes`-keyed map still answers
the bytes-keys disclosure ("this key type has no JSON spelling") through
`JMapBytes::decode` — the wrapper exists so the law is testable (the
`dec_hm_bytes_key` pin holds verbatim).

Run recipe:

- **A module dir**: no keyed-collection dep — `map<K, V>` is ambient.
  `rut run <dir>`.
- **A taste in ten lines**:
  `let m = map<str, i64>{ "a": 1 }; m["b"] = 2; let v = m["a"];`
- **The bench rows**: `node benches/run.mjs --workload
  nmapset-int`, `--workload nmap-hashset`, `--workload
  nmap-knucleotide` (the workload NAMES are historical; the rows run the
  primitive table — the `nmap-primmap` twin was retired with the
  nmapset-hostops takeover, see `benches/README.md`'s section).

## The std `http` lane — two pkgs, one feature, an async-only face

`rut/http_host/` and `rut/http/` are a std pkg PAIR (grep
`rut/` — both count), redesigned around the host
future lane (`pub host async fn` + `register_async!`). They arrive
together:

- **`http_host`** — the pure declaration surface, organized as a MOD
  TREE (the host-surface pilot): `pub mod net;` + `pub mod stream;`
  in the root `.d.rut`, the rows in `net/mod.d.rut` and
  `stream/mod.d.rut` beside it. THREE async rows (the request, the
  drain, the stream read — each expands into its
  `__start`/`__yield`/`__take`/`__cancel` family the weave drives)
  and FIVE sync readbacks, all concrete over the crossing set:

  ```rut
  // net/mod.d.rut — the request lane + the readbacks
  pub host async fn http_send(c: opaque, method: str, url: str,
                              headers: str, body: bytes) -> opaque;
  pub host fn http_status(r: opaque) -> i32;      // 0 = transport error
  pub host fn http_err(r: opaque) -> ?str;        // nil unless status 0
  pub host fn http_read_err(r: opaque) -> ?str;   // sticky mid-read failure
  pub host fn http_resp_stream(r: opaque) -> opaque; // mints the reader

  // stream/mod.d.rut — the body lanes
  pub host async fn http_body(r: opaque) -> bytes;
  pub host async fn http_stream_next(s: opaque) -> ?bytes;
  ```

  The tree changes the naming: the rows register path-qualified
  (`http_host::net::http_send__start` et al), consumers spell the
  paths in their uses (`use http_host::net::{ .. }` /
  `use http_host::stream::{ .. }` — as `rut/http` does), and the
  embedder registers the bodies scope-relatively (`"net::http_send"`,
  `"stream::http_body"`).

  The response handle is an `opaque` payload owning
  `{ status, err, chunk source }`; status **0 is RESERVED for
  transport failure** (0 is never a real HTTP status) — an HTTP
  status, any 4xx/5xx included, is not a transport failure, so `err`
  stays nil. `http_send` resolves at HEADERS (the wire body stays
  UNREAD); the chunk source is the sequenced-Completer sibling — a
  shared queue plus one pending completer slot per read — so the
  stream lane walks the body chunk by chunk with bounded memory end
  to end. THE ONE-SHOT LAW: `body()` (one future, the whole drain)
  xor `byte_stream()` per response — a late/second taker DEGRADES
  (empty drain / a dead reader whose `next` is an immediate EOF),
  never traps, disclosed. A mid-read wire death is DATA: `next`
  answers nil, `body` the short drain, `http_read_err` goes non-nil
  and stays (sticky) — never a trap; a failed completer is NOT the
  mid-read path.
- **`http`** — the rut face over the handles (the ink pattern — a
  rut struct over host rows, published compiled), ASYNC-ONLY and
  unsuffixed: only the operations that really wait are async points;
  everything else is sync construction sugar. `HttpClient()`
  with the five verbs as BUILD sugars (`get`/`post`/`put`/`patch`/
  `del` — sync, no I/O, each a one-step `RequestBuilder`), the
  chainable builder (`method`/`url`/`header` — repeatable —
  /`body`), `build()` freezing a re-sendable `Request`, and the
  async points: `send() -> Response` (THE one — resolves at
  headers), `body() -> bytes` (the drain), and on the minted
  `ByteStream`: `next() -> ?bytes` (nil = EOF-or-failed;
  `error()` reads the same sticky fact). NO `text()` — callers
  await `body()` then `.decode()`; NO query/params struct; NO
  `_async` suffixes anywhere. The plan's usage chain compiles
  verbatim:

  ```rut
  let client = HttpClient();
  let resp = await client.request()
      .method(ClientQueryMethod::Post)
      .url("https://example.com/api")
      .header("Accept", "application/json")
      .body(payload)
      .build()
      .send();
  // terse: await client.get(u).build().send()
  ```

  One engine adaptation, disclosed: async METHODS are not woven in
  this build (the v1 diagnostic — the loop's tasks are async free
  fns), so each async point is a sync method whose body calls the
  private async free fn below it — the call mints the engine frame
  inside the method and the method returns it typed `Future<T>`; the
  caller's `await` consumes it (the `sleep` surface's exact
  crossing). The face the caller sees is the async-only one. And the
  DELETE verb is spelled `del`: `delete` is a REMOVED word in rut's
  grammar (the dynamic-property statement; the `out`-not-`print`
  precedent) — the same crossing under an honest name, the wire
  still sees the canonical `DELETE`.

The bodies live in rut-std, behind the DEFAULT-OFF `http` cargo
feature: `reqwest` 0.12 (blocking, rustls-tls, gzip, brotli —
redirects on) folds into `rut_std::http`, and the feature appears in
NO default graph — reqwest-blocking does not build on
wasm32-unknown-unknown, so rut-driver and rut-wasm stay clean. The
reqwest lane is ONE worker thread per request over the shared
blocking client: the thread sends, completes the send completer at
HEADERS, then keeps reading the body into the chunk source through a
fixed 16 KiB buffer (bounded memory; each read lands as one stream
chunk). Cancellation rides the cancel arms as the disclosed
best-effort: the thread finishes its blocking read and the late
result is simply never taken. The async rows register through
`rut_vm::register_async!` (the ONE closure law): the embedder's
whole side is one closure answering a `Completer` per row family —
the sync readbacks stay plain `register!`. An embedder that wants
its own transport — tests above all — calls
`http::pkg_with(f)` where `f: Fn(&str, &str, &str,
&[u8]) -> Result<FixtureReply, String>` maps (method, url, headers,
body) to a recorded reply — status + the CHUNK PLAN (deterministic
small chunks) — or `Err(message)` (the status-0 lane): the fixture
map's keys ARE the assertions, and the returned `HttpFixture` handle
is the virtual clock (the test loop settles the dues and advances to
`next_due()` — the send at tick 0, chunk i at tick i+1). Zero
network.

The run recipes:

- **A module dir**: `[deps] http = { path = ".../rut/http" }` —
  `rut run <dir>`; http's own `[deps]` pulls http_host AND strbuild
  (the builder's header accumulator). The fetch sites `await`, so
  the program's entry runs under the launcher (`use futures::
  launch_future`).
- **The worked example**: [`06-github-viewer-cli/`](06-github-viewer-cli/)
  — `rgh` consumes the pair from an embedder (`http::pkg()`, the
  reqwest lane) plus example-local CLI-I/O rows, its brain an async
  free fn launched through `boot` + `launch_future`, with the fixture
  lane (`http::pkg_with`, keyed on method+URL) as its offline
  test gate. See that example's README for the division of labor and
  the laws.

```rut
use http::HttpClient;
use futures::launch_future;
use ink::Logger;

async fn fetch(log: Logger, url: str) -> nil {
    let client = HttpClient();
    let (r, err) = await client.get(url).build().send();
    if (err != nil) {
        let why: str = err!.reason;
        log.error(why);
        return;
    }
    let b = await r!.body();
    log.info(f"status={r!.status()} ok={r!.ok()} len={b.len()}");
}

entry fn main() {
    let log = Logger("demo");
    launch_future(fetch(log, "https://example.com"));
}
```

The earlier parse-only design corpus (`basic/`, `concurrency/`,
`workers/`, `network/`, `memory/`, `json/`, `gui/`, `host/`) was
removed: its implemented parts moved to the playground classics, and
git history keeps the rest.
