# Host functions

Each surface declaration has one implementer:

| keyword | implementation lives in | bound at boot against |
|---|---|---|
| `host function` / `host async function` | the **embedding Rust** — a typed registration | the load-time contract (below) |
| `offer function` | a **lib's own rut source** — a body | nothing; the embedder looks the name up |
| `intrinsic primitive <boot> { .. }` | the **compiler** — the ambient boot vocabulary | nothing; the decl is the primitive's member contract |
| `intrinsic function` / `intrinsic struct` | the **compiler** — a lowered intrinsic, legal only in `builtin` | nothing; the gate is the import line |

rut→rut names resolve through import edges
([modules and visibility](modules-and-visibility.md)); host→rut offer
functions are `offer function` ([loading and the embed loop](loading.md)).

## Host rows live in ordinary packages

A host row is a **bodiless signature the embedding Rust binds** — and
it lives beside ordinary source, in the module tree of any package:

```jsonc
// server/rut.jsonc — one package kind; there is no type key
{
  "name": "server"
}
```

```rut
// server/src/index.rut — the rows ride the module tree like any decl
export host function subscribe(bus: opaque, topic: str, handler: str) -> nil;
export host function emit(bus: opaque, topic: str, payload: str) -> nil;
```

Any file of any package may declare `host function` / `host async function`
rows — a root row registers as `pkg::name`, a row under a `mod` tree
registers path-qualified (`pkg::net::name`). The **scope is the
package's own name** — one name, spelled in the manifest, and the same
name the embedding Rust opens its builder with (below).

Consumers reach such a package the ordinary ways:

- declared in the manifest's `deps`
  ([project structure](project-structure.md), [dependency kinds](dependency-kinds.md));
  resolution is recursive, **first mount wins**;
- offered programmatically: a DIRECTORY becomes a program through the
  packer's one door — `rut_driver::Packer::builder(&fs, &depot)`
  packed and parsed back ([embedding](embedding.md)); the offer lane
  (`rut_native::dir_pkgs(dir)` for a walked closure,
  `rut_native::tree_pkg(name)` for a toolchain-tree package) mounts
  hand lanes beside it
  ([embedding and native modules](embedding.md)).

The rows compile in the owning package's own compile, like every other
decl it owns: each row lays one bodyless thunk whose registration name
is the path-qualified `pkg::path::name`, and an `export` row joins the
package's exports (the spelled visibility gates the export exactly as
it gates any decl — a narrower row stays intra-package, still declared,
its thunk still present for the package's own calls). A consumer's
compile type-checks calls against the declared signatures; the bodies
bind at boot, from the embedding Rust. The package packs into a source
zip like any dep — its rows are source rows under `src/`
([source packages and the source zip](source-zip.md)).

The engine's own surface does not spell `host`: `builtin` is one
package of `intrinsic` declarations — `intrinsic function`, `intrinsic
struct`, and `intrinsic primitive` — that the compiler implements.
`host` stays the embedder's linkage; it is never used for the
language's own rows ([builtin and the swappable packages](stdlib.md)).

## The surface grammar

```rut
host function name(params) -> T;            // concrete signature; generics are a
                                      // compile error — a generic parameter
                                      // has no shape the boundary checks
host async function name(params) -> T;      // the async twin — a five-row family
                                      // the driving loop joins (below)

// builtin's source only — the engine surface
intrinsic function panic(msg: str) -> nil;  // compiler-lowered; no body
intrinsic primitive str {             // a top-level item; no visibility, and
    function len(self) -> i32;              // the name binds in every package
    function join(parts: [str]) -> str;     // a type-method (no `self`)
}
```

Rules:

- **The crossing set** — a host signature crosses iff **every leaf is
  a crossing element**: one of the primitives, `str`, `bytes`, or
  `opaque`. `?` may wrap an element or a whole tuple, one level deep,
  in either position (`-> ?i32`, `p: ?str`, `-> ?(i32, str)`), and a
  tuple has 1..=8 elements — `(i32, i64)` and `p: (f64, f64)` are
  host-row spellings ([value boundary](value-boundary.md)). The whole
  shape is at most 16 nodes — a longer one (deeply nested tuples can
  spell it) refuses on the declaration —, `?` is never over `nil` (no
  `?nil` lane), and named records, `[T]`, interface-typed values, and
  closures are compile errors on the declaration.
- **Shapes, not ids** — the row's annotation lowers to a *shape* (an
  element, `?` of a shape, a tuple of shapes), and the Rust binding's
  own shape derives the same structure; the boot join compares
  shapes. No host signature ever names an anonymous type by its
  runtime id — a tuple's id is one row per program, not a constant.
- **No consts on a host row** — a host row is a function row; constants
  live beside it as ordinary module consts. builtin's `NAN` and the
  `math` family are the shape — declared `export const` in a file, bound
  through `import { NAN } from "builtin"` ([builtin and the swappable packages](stdlib.md)). The
  manifest's old `consts` table is retired too: the key refuses loudly
  on the ONE grammar, every lane (directory door, source-zip reader,
  zip boundary — nothing old mounts; stale bytes re-pack).
- **`any` is not in the language.** An `any` spelling fails at
  resolution as an unknown type — there is no `any` type to write.
  Seal polymorphic values with `opaque(v)` / `opaque::downcast<T>(v)`
  ([opaque](opaque.md)).
- **`intrinsic primitive` is builtin's boot vocabulary** — the one item
  only `builtin` spells: `intrinsic primitive str { .. }`,
  `intrinsic primitive i32 { .. }`. It is a top-level item, takes no
  visibility and no modifier, and its names are ambient by kind. A bare
  `primitive` or an `intrinsic primitive` outside `builtin` is a
  compile error.
- **An `intrinsic function` in builtin is a compiler-lowered intrinsic** —
  `panic` and the codec family (`encode_utf8`, `decode_utf8`,
  `decode_utf8_lossy`) are builtin source with no body; the compiler
  lowers them and the gate is the import line. Outside `builtin` an
  `intrinsic` declaration is a compile error, and an ordinary bodyless
  function is a compile error too: *a bodyless function is the engine's — declare it
  `intrinsic`, or spell a body*. The engine's
  stateful members are the intrinsic structs' bodiless methods
  (`StackTrace::capture`, `Weak::upgrade`) —
  the compiler-owned lowering table implements them; no host row is
  declared for the language's own surface. (their bodies are the VM's,
  registered under the pre-bound `builtin` scope — see
  [Embedding and native modules](embedding.md)).
- **`opaque` wraps native state; wrapper structs are the one
  native-record shape.** Native state crosses as an `opaque` handle,
  and rut wraps the handle in a struct of its own — the wrapper-struct
  pattern ([native containers API surface](native-containers.md)).
  Destructors still run deterministically: when a box's rc hits 0, the
  payload's finalize hook runs, then Rust `Drop`
  ([the Rc heap](rc-heap.md)).

builtin's exported names — the intrinsics and the structs — are
**import-gated**: they resolve only through `import { .. } from "builtin"`, the
way a package's names do. Using one without the use line is a
resolution miss that names the fix, never a bare "unknown name":

```text
`Future` is not in scope — `import { Future } from "builtin"`
```

The engine's weave never consults the gate — it keys on builtin's
well-known symbols — so a module with no imports still iterates,
awaits, and launches; only spelling a name in source gates. The
ambient names (the primitive items) are the other set: vocabulary by
kind, no import ever, and an unused name in an import from "builtin" stays a
lint, not an error ([builtin and the swappable packages](stdlib.md)).

## Signatures are derived, not hand-written

The registered callable's Rust shape **is** the rut row. The
**installer lane** is a `HostPkg` builder per package — rows under bare
names (or the mod path for a row under a `mod` tree), the scope (the
package's name) spelled once — handed to the chain with `.host(hp)`:

```rust
// one builder per package; the scope string appears exactly once
let mut server = rut_vm::HostPkg::new("server");
rut_vm::pkg_fn!(server, "subscribe", (OpaqueRef, &str, &str) -> (),
    |_vm, _bus, _topic, _handler| Ok(()));
rut_vm::pkg_fn!(server, "emit", (OpaqueRef, &str, &str) -> (),
    |_vm, _bus, _topic, _payload| Ok(()));

// the built pkg rides the run chain; .compile() installs it against
// the mounted rows snapshot
let compiled = rut_driver::Session::builder()
    /* ..bundles.. */
    .host(server.build())
    .build()
    .compile()?;
```

`pkg_async_fn!` is the async twin: one row spelling emits the five-row
family (`__start`/`__yield`/`__take`/`__cancel` + the decl-row trap),
the same expansion the ctx declares. The raw macros — `register!` /
`register_async!` on the bare registry (see
[embedding and native modules](embedding.md)) — remain the escape hatch
(hand-spelled `<scope>::<name>` strings, the flat table's own
responsibility); everything above them is the same derived-signature
machinery:

```rust
let mut hosts = rut_vm::interp::HostRegistry::new();
hosts.register::<_, (&str,), OpaqueRef, _>(
    "server::make", |vm: &mut Vm, name: &str| vm.alloc_opaque_str(name.to_string()),
);
```

- The signature is a fixed array of type ids derived from the closure's
  parameter and return types; a param type with no crossing implementation is a
  **compile error at the register site**.
- Both body shapes fit: `-> R` (infallible) and `-> Result<R, Trap>`
  (fallible). Errors travel an explicit trap channel — a trapped body
  propagates as `Err(Trap)` with a rut backtrace
  ([embedding and native modules](embedding.md)).
- `&str` / `&[u8]` params are zero-copy borrows scoped to exactly the
  call ([value boundary](value-boundary.md)).
- One installer per scope: a duplicate row name inside a builder
  panics, a second `.host(..)` pkg for the same scope panics (at the
  `.compile()` install), and a pkg
  cannot spell another pkg's rows — the scope comes solely from
  `HostPkg::new`.

## The load-time contract — asymmetric, by design

Offering a package that declares host rows **declares**; the embedding
Rust **binds**. The `.compile()` install checks the two sides against
each other, per pkg, against the mounted rows snapshot
(`program.host_pkg_ctx()` on the parsed program value — the same
snapshot exposed for hosts that bind outside the chain):

- **scope offered, a declared row never bound** — a panic naming the
  pkg (the installer left it out), and `.build()` refuses a boot
  naming it again when the installer never ran at all;
- **signature drift** on a declared row — a panic; this is the only
  drift gate on the boot path;
- **scope NOT offered** — the whole pkg merges **inert**: no panic, no
  gate. Blanket installs are legal (the CLI installs all of them; a
  program that offers a subset carries the rest as dead bindings), and
  rows the sources do not name ride as inert extras.

The raw lane's `verify_against(&program.expected_host_fns())`
re-checks the whole flat table and
panics on all three mismatch structs:

1. **declared but unbound** — a rut call would trap mid-run;
2. **bound but undeclared** — no source declares what the host installed;
3. **signature drift** — the row says `(opaque, str, str) -> nil`, the
   binding took `(opaque, i64, str)`.

The law follows the offer: **offer what you bind** — with the asymmetry
the offer law needs: rut-declares-but-host-never-binds is loud;
host-binds-but-rut-never-declares rides inert.

## Slots, not strings

Compiling the owning package lays every host row a **bodyless thunk**
whose registration name — the path-qualified `pkg::path::name` — is
the thunk's `host` key, and the `Program` carries the rows in its
exports. Calls compile to ordinary calls at the thunk; at boot the
join resolves each `host` key against the registry exactly once and
installs the body in a fixed slot. Names are binding-time labels,
resolved once at boot — never dispatch keys, never in IR. A typo'd
binding is a startup error, never a runtime one. IR cannot inline into
native bodies; if a body should be optimizable, it is rut source — the
wrapper struct is exactly that place.

## Async host functions

```rut
// http/src/net/index.rut — an async row expands into a five-row
// family on the path-qualified name
export host async function http_send(c: opaque, method: str, url: str,
                            headers: str, body: bytes) -> opaque;
```

The embedder binds the family with one spelling; the sugar mints the
wake-wired completer and hands it to the closure as its FIRST
parameter — the closure spawns the work, hands out a clone, and
returns (the cell is never minted by hand). On the installer
lane the row name is the scope-relative spelling — bare for a root
row, the mod path for a row under a module tree (`net::http_send`;
the scope itself prefixes once, at the install):

```rust
let mut http = rut_vm::HostPkg::new("http");
rut_vm::pkg_async_fn!(http, "net::http_send",
    (OpaqueRef, &str, &str, &str, &[u8]) -> OpaqueRef,
    |done: rut_vm::Completer<OpaqueRef>, c: OpaqueRef, method: &str,
     url: &str, headers: &str, body: &[u8]| {
        let w = done.clone();
        std::thread::spawn(move || {
            match do_request(c, method, url, headers, body) {
                Ok(r)  => w.complete(r),
                Err(e) => w.fail(e.to_string()),
            }
        });
    },
    /* optional abort hook: */ move |_c| { /* best-effort cancel */ },
);
// the built pkg rides the chain: Session::builder()...host(http.build())

// the raw lane (bare registry, full `scope::path::name` strings) — the
// escape hatch, same emitter:
// rut_vm::register_async!(hosts, "http::net::http_send", ...);
```

`pkg_async_fn!(pkg, name, (P…) -> R, start [, abort])` (and its raw
twin `register_async!(hosts, …)`) emits the
family the compiler's weave joins:

| emitted row | meaning |
|---|---|
| `<name>` | the decl row itself; calling it directly traps — the weave mints the future at the call site |
| `<name>__start(P…) -> opaque` | runs the closure, boxes the `Completer` as the future's state cell |
| `<name>__yield(state) -> i32` | resumption probe: `0` pending, `1` ready, `2` failed |
| `<name>__take(state) -> R` | marshals the answer onto the VM thread; a failed completer traps here |
| `<name>__cancel(state)` | the abort hook when given; otherwise the disclosed no-op |

| `Completer<T>` API | Meaning |
|---|---|
| `Completer::with_wake(wakes)` | the ONE mint — the row sugars call it and hand the body the cell; `clone()` shares it (one `Arc`) |
| `complete(v)` / `fail(msg)` | settle from **any thread** (atomics + mutex only) |
| `poll() -> i32` | the driving loop's probe |
| `take_result() -> Result<T, Trap>` | VM thread only; a `fail` message becomes the trap at the `await` |

Thread law: the VM stays single-threaded; workers touch only the
completer. Cancellation is best-effort — a worker runs to its blocking
completion and the late answer is discarded. See
[the host futures bridge](host-futures.md) and [async and await](async.md).

The abort hook is where cancel becomes REAL, and the std HTTP lane is
the worked example: its `__cancel` arms take the cancelled completer's
identity and mark the request's shared chunk source with the sticky
read failure `"cancelled"` — a body producer parked on the stream
budget releases and stops BETWEEN chunks, drops the response (the
connection closes — the wire-abort), and every remaining reader
degrades to nil + `read_error() == "cancelled"`, never a trap. A
cancel before the row ever parked (the send still waiting on its
headers) finds no slot: the disclosed best-effort law above. The
contract and the embedder-side doors are in
[embedding and native modules](embedding.md#the-std-http-lane--your-own-transport-pkg_over);
the rut-side disclosures are in
[builtin and the swappable packages](stdlib.md#futures-http-and-sse).

## Packages as artifacts

A published package ships source — one artifact kind:

| artifact | role |
|---|---|
| `src/**.rut` | the source — bodies and host rows alike, compiled by the consumer's own toolchain ([source packages and the source zip](source-zip.md)) |

- A package's exports are derived from its source at consumer
  compile: the declarations are the source's own `export` rows — host
  rows included — and a consumer's use, member set, and types validate
  there. There are no separately compiled exports to drift from what
  compiles.
- A package whose rows are all host rows compiles clean and complete:
  checking passes against the declared signatures; only running
  requires the bodies to be bound. `rut run` answers the ordinary
  `no `offer function` — nothing to run (declare one: `offer function main() { .. }`)` refusal — the rows are for the
  embedder to bind ([the rut CLI](cli.md)).
- Publishing is not encryption: a package is shared as source, and
  local names are visible by construction. What publishing guarantees is API
  discipline — the exports are the `export` set.

## End-to-end shape

The chat-bus plugin is the canonical walkthrough: a Rust server binds
`server::subscribe`/`server::emit` over its own `EventBus` box, the plugin
subscribes rut `offer function` names per topic, and every `emit` re-enters rut to
format the wire line — see [03 — Plugin](../examples/03-plugin.md). For a
full application host with mounted std packages and an async offer function, see
[06 — GitHub viewer CLI](../examples/06-github-viewer-cli.md).
