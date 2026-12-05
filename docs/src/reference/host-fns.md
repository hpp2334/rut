# Host fns and declaration files

Each surface declaration has one implementer:

| keyword | implementation lives in | bound at link against |
|---|---|---|
| `host fn` / `host struct` | the **embedding Rust** — a typed registration | the load-time contract (below) |
| `entry fn` | a **lib's own rut source** — a body | nothing; the embedder looks the name up |
| `primitive <boot> { .. }` | **core** — the ambient boot vocabulary, compiler-lowered | nothing; the decl is core's member contract |
| a bodyless `pub fn` in `core` | **core's compiler lane** — a lowered intrinsic | nothing; the gate is the `use` line |

rut→rut names resolve through use paths
([modules and visibility](modules-and-visibility.md)); host→rut entry
points are `entry fn` ([loading and the embed loop](loading.md)).

Surfaces live in **declaration files** — `.d.rut` — so compiling rut code
never requires any Rust, and a published package can ship its compiled
bodies plus a hand-written surface.

## Host pkgs

A package directory whose manifest declares `type = "host"` is a **host
pkg** — pure surface, no rut source:

```jsonc
// server/rut.jsonc
{
  "name": "server",
  "type": "host",
  "entry": { "type": "./server.d.rut" }
}
```

```rut
// server/src/server.d.rut
pub host fn subscribe(bus: opaque, topic: str, handler: str) -> nil;
pub host fn emit(bus: opaque, topic: str, payload: str) -> nil;
```

Consumers reach a host pkg two ways:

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

The loader lowers the declared signatures into the mounted surface at load
time; the compiler type-checks calls against them. A host pkg packs into a
`.rutbundle` like any dep ([module bundles](bundles.md)).

The engine itself is a host pkg: `core_host` carries the stateful rows
(stack capture, weak cells, the run-context probes, the disposal token),
and `core` beside it is an ordinary lib written over those rows
([core and the swappable packages](stdlib.md)).

## The surface grammar

```rut
host fn name(params) -> T;            // concrete signature; generics are a
                                      // compile error — a generic parameter
                                      // has no shape the boundary checks
host struct Name { fields }           // flat record; every field a crossing
                                      // type; no methods, no field
                                      // initializers — the shape IS the
                                      // whole surface
pub const NAME: f64 = <float literal>;  // a SURFACE CONST — f64 end-to-end, a
                                      // float literal (or its negation) only,
                                      // `inf`/`-inf`/`nan` included; the surface
                                      // computes nothing. Binds bare at the
                                      // pkg's root (`use calc_host::{ PI }`)

// core's source only — the ambient boot vocabulary
primitive str {                       // a top-level item; no visibility, and
    fn len(self) -> i32;              // the name binds in every unit
    fn join(parts: [str]) -> str;     // a type-method (no `self`)
}
```

Rules:

- **The crossing set** — `host fn` signatures are concrete over: nil, the
  primitives, `str`, `bytes`, and `opaque`. Returns may additionally use
  the answer optionals `?str` / `?bytes` / `?opaque`. Named records never
  cross — a `host struct` decl is surface, not a signature type — and the
  anonymous-tuple lane belongs to the `entry fn` surface
  ([value boundary](value-boundary.md)). Everything else (user structs,
  `[T]`, interface-typed values, closures) is a compile error on the
  declaration.
- **A surface const is a float literal** — the type must be `f64`
  (spelled or inferred off the literal), the initializer a float
  literal or its negation (`pub const INFINITY: f64 = inf;`, `pub const
  MIN: f64 = -1.7976931348623157e308;`). Anything else — a call,
  arithmetic, an `f32` literal, another type — refuses loudly at the
  lowering. One const, one name across the pkg: the rows bind bare at
  the root, so a name folded twice (here or in a sibling module) refuses.
  The surface `pub const` is the one spelling — the manifest's old
  `consts` table is retired: the key refuses loudly on the ONE grammar,
  every lane (directory door, bundle reader, zip boundary — nothing old
  mounts; stale bytes re-pack).
- **`any` is not in the language.** An `any` spelling fails at
  resolution as an unknown type — there is no `any` type to write.
  Seal polymorphic values with `opaque(v)` / `opaque::downcast<T>(v)`
  ([opaque](opaque.md)).
- **`primitive` is core's boot vocabulary** — the one item only `core`
  spells: `primitive str { .. }`, `primitive i32 { .. }`. It is a
  top-level item, takes no visibility and no modifier, and its names
  are ambient by kind. A `primitive` outside `core` is a compile error.
- **A bodyless `pub fn` in core is a compiler-lowered intrinsic** —
  `panic` and the codec family (`encode_utf8`, `decode_utf8`,
  `decode_utf8_lossy`) are core source with no body; the compiler
  lowers them and the gate is the `use` line. Outside `core` a
  bodyless fn is a compile error: *a bodyless fn is core's intrinsic
  surface — spell a body or declare a `host fn`*. Stateful engine
  objects are the other lane: `core_host`'s `host fn` rows.

Core's `pub` names — the intrinsics and the structs — are **import-gated**:
they resolve only through `use core::{ .. }`, the way a package's names
do. Using one without the use line is a resolution miss that names the
fix, never a bare "unknown name":

```text
`Future` is not in scope — `use core::{ Future }`
```

The engine's weave never consults the gate — it keys on core's
well-known symbols — so a module with no imports still iterates,
awaits, and launches; only spelling a name in source gates. The
ambient names (the primitive items) are the other set: vocabulary by
kind, no `use` ever, and an unused name in a `use core` line stays a
lint, not an error ([core and the swappable packages](stdlib.md)).

- **`opaque` wraps native state; `host struct` is a record surface.**
  Native state crosses as an `opaque` handle, and rut wraps the handle in
  a struct of its own — the wrapper-struct pattern
  ([native containers API surface](native-containers.md)). A `host struct`
  is the flat crossing record itself, not a behavior surface. Destructors
  still run deterministically: when a box's rc hits 0, the payload's
  finalize hook runs, then Rust `Drop` ([the Rc heap](rc-heap.md)).

## Declaration mode

A `.d.rut` is parsed in **declaration mode**: declarations only, each
complete as a surface.

| allowed | notes |
|---|---|
| `use` / `pub` | visibility exactly as in a module; non-exported decls are known inside the file, nameable nowhere else |
| `const` | the surface `pub const`, with load-time constant initializers |
| `enum` | the member list is the whole definition |
| `interface` | member signatures are the whole definition — signatures-only fits the surface model |
| `struct` | fields (no field initializers — a declaration file computes nothing), then bodiless `fn ..;` signatures; no bracket markers |
| `host fn` / `host struct` | `host fn`: signatures only, concrete over the crossing set; `host struct`: fields only, all public by the crossing law (methods stay separate `host fn` rows) |

A declaration file declares structs, host fns, host structs, enums,
interfaces, and consts. A plain `struct` in a `.d.rut` is the
declaration-file type row: fields and bodiless method signatures, no
initializers, no bodies, no bracket markers. `host struct` is the
host-linked record surface — fields only, all public by the crossing
law, with methods as separate `host fn` rows. An initializer there
diagnoses *"a declaration file computes nothing — struct fields carry no
initializers"*, and a bracket marker diagnoses *"a declaration file
designates no construction surface — bracket markers ride a source
struct's body"*. A `host struct` carrying a method, a visibility, or an
initializer diagnoses in kind: *"host structs declare fields only —
methods live in rut wrapper structs"*, *"host struct fields carry no
visibility — all fields are public"*, and *"host struct fields have no
initializers — the host constructs the record"*. Forbidden — the parser
errors *"implementation in a declaration file"*: any braced fn body,
statements. A declaration struct body carries bodiless method
signatures. Symmetrically, a `.rut` file that spells `host` errors
*"belongs in a `.d.rut`"*.

## Signatures are derived, not hand-written

The registered callable's Rust shape **is** the `.d.rut` row. The
**installer lane** is a `HostPkg` builder per pkg — rows under bare
names, the scope (the pkg's name) spelled once — handed to the chain
with `.host(hp)`:

```rust
// one builder per host pkg; the scope string appears exactly once
let mut logger = rut_vm::HostPkg::new("server");
rut_vm::pkg_fn!(logger, "make", (&str,) -> OpaqueRef,
    |vm: &mut Vm, name: &str| vm.alloc_opaque_str(name::to_string()));
rut_vm::pkg_fn!(logger, "emit", (OpaqueRef, &str, &str) -> (),
    |_vm, _bus, _topic, _payload| Ok(()));

// the built pkg rides the run chain; .compile() installs it against
// the mounted rows snapshot
let compiled = rut_driver::Session::builder()
    /* ..bundles.. */
    .host(logger.build())
    .entrypoint("app")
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
    "server::make", |vm: &mut Vm, name: &str| vm.alloc_opaque_str(name::to_string()),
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
- One installer per pkg: a duplicate row name inside a builder panics,
  a second `.host(..)` pkg for the same scope panics (at the
  `.compile()` install), and a pkg
  cannot spell another pkg's rows — the scope comes solely from
  `HostPkg::new`.

## The load-time contract — asymmetric, by design

Offering a host pkg **declares**; the embedding Rust **binds**. The
`.compile()` install checks the two sides against each other, per
pkg, against the mounted rows snapshot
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
  rows the decl does not name ride as inert extras.

The raw lane's `verify_against(&program.expected_host_fns())`
re-checks the whole flat table and
panics on all three mismatch structs:

1. **declared but unbound** — a rut call would trap mid-run;
2. **bound but undeclared** — no surface declares what the host installed;
3. **signature drift** — the decl says `(opaque, str, str) -> nil`, the
   binding took `(opaque, i64, str)`.

The law follows the offer: **offer what you bind** — with the asymmetry
the offer law needs: rut-declares-but-host-never-binds is loud;
host-binds-but-rut-never-declares rides inert.

## Slots, not strings

Compiling a declaration file assigns every host fn a **stable slot id** in
declaration order; the module binary carries the slot table. Calls compile
to `callnat { slot }` — names are binding-time labels, resolved once at
boot, never dispatch keys, never in IR. A typo'd binding is a startup
error, never a runtime one. IR cannot inline into native bodies; if a body
should be optimizable, it is rut source — the wrapper struct is exactly
that place.

## Async host fns

```rut
// http_host/src/net/mod.d.rut — an async row expands into a five-row
// family on the path-qualified name
pub host async fn http_send(c: opaque, method: str, url: str,
                            headers: str, body: bytes) -> opaque;
```

The embedder binds the family with one spelling; the sugar mints the
wake-wired completer and hands it to the closure as its FIRST
parameter — the closure spawns the work, hands out a clone, and
returns (the cell is never minted by hand). On the installer
lane the row name is the scope-relative spelling — bare for a root
row, the mod path for a row under a surface tree (`net::http_send`;
the scope itself prefixes once, at the install):

```rust
let mut http = rut_vm::HostPkg::new("http_host");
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
// rut_vm::register_async!(hosts, "http_host::net::http_send", ...);
```

`pkg_async_fn!(pkg, name, (P…) -> R, start [, abort])` (and its raw
twin `register_async!(hosts, …)`) emits the
family the compiler's weave joins:

| emitted row | meaning |
|---|---|
| `<name>` | the decl row itself; calling it directly traps — the weave mints the future at the call site |
| `<name>__start(P…) -> opaque` | runs the closure, boxes the `Completer` as the future's state cell |
| `<name>__yield(state, cx) -> i32` | resumption probe: `0` pending, `1` ready, `2` failed |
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
[core and the swappable packages](stdlib.md#calcs-company-async-http-and-sse).

## Declaration files as artifacts

A published package ships:

| artifact | role |
|---|---|
| `mod.rutc` | the compiled module binary: bodies + the surface, the linking truth ([module binary and verification](module-binary.md)) |
| `mod.d.rut` | the surface text — hand-written, editable, publishable (humans, LSP); documentation only, never the loader's source of truth |

- The surface rides the binary: a consumer binds `p`'s exports from
  `mod.rutc` alone. Nothing is rebuilt from `.d.rut` text — member-to-fn
  ids, interface-table indices, and host rows are not derivable
  from text without guesswork.
- Link compares the consumer's bound surface against the binary's
  export table — a pure data compare. Drift is a load error naming
  both modules, never a runtime surprise.
- Publishing is not encryption: bodies are compiled and local names are
  stripped (`--release` drops member-name strings), but code is
  recoverable with effort. What publishing guarantees is API discipline.

## Surface resolution during compilation

When module `M` uses package `p`, the compiler resolves `p`'s surface,
first hit wins:

1. **source** — `p`'s rut source on the source path: compile it normally;
2. **bundle** — a mounted `.rutbundle`: its compiled `.rutc` (bodies +
   surface on the wire) — or its bundled source for a splice-needed
   group; explicit mounts outrank stray sources, never dev source;
3. **host registry** — for host pkgs, the `.d.rut` the embedder ships
   beside the registered implementation.

Bodies resolve only at link/run. Compiling `M` against a package whose
implementation is absent is legal and complete — checking passes; only
running requires the bodies.

## End-to-end shape

The chat-bus plugin is the canonical walkthrough: a Rust server binds
`server::subscribe`/`server::emit` over its own `EventBus` box, the plugin
subscribes rut export names per topic, and every `emit` re-enters rut to
format the wire line — see [03 — Plugin](../examples/03-plugin.md). For a
full application host with mounted std packages and an async entry, see
[06 — GitHub viewer CLI](../examples/06-github-viewer-cli.md).
