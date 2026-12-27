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
rows. A row under a sub-module sits in that module's file; the package
name is its **locator package** and the file's module path is its exact
locator module — the embedding Rust registers a body at the structured
source locator `(module_path, leaf)` (`("index.rut", "subscribe")`,
`("net/index.rut", "connect")` — below), never at a concatenated `::`
string. The compiler's own identity for the row is the structured
**`HostKey { spec: Spec, module: ModuleId, name: Box<str> }`**;
`Spec` and `ModuleId` stay compiler-side and never enter the IR or VM.

Consumers reach such a package the ordinary ways:

- declared in the manifest's `deps`
  ([project structure](project-structure.md), [dependency kinds](dependency-kinds.md));
  resolution is recursive, **first mount wins**;
- offered programmatically: a DIRECTORY becomes a program through the
  packer's one door — `rut_driver::Packer::builder(&fs, &depot)`
  packed and parsed back ([embedding](embedding.md)); the offer lane
  (`rut_native::dir_pkgs(dir)` for a walked closure) and the package
  door of a package with host rows (`.package(rut_<name>::pkg(..))` —
  the crate answers both halves) mount
  hand lanes beside it
  ([embedding and native modules](embedding.md)).

The rows compile in the owning package's own compile, like every other
decl it owns: `host::lay` records each row's `HostRowRecord` (its
`HostKey`, keyed signature and declaration) and its
`BodyCode::Host(HostBodyCode { host_key, params, ret })` body. An
`export` row joins the package's exports (the spelled visibility gates
the export exactly as it gates any decl — a narrower row stays
intra-package, still declared, its host row still present for the
package's own calls). A consumer's compile type-checks calls against
the declared signatures; the bodies bind at boot, from the embedding
Rust, by dense host binding id. The package packs into a source zip
like any dep — its rows are source rows under `src/`
([source packages and the source zip](source-zip.md)).

## The engine's own surface is the flat `builtin` host pkg

`builtin` is one package of `intrinsic` declarations — `intrinsic
function`, `intrinsic struct`, and `intrinsic primitive` — that the
compiler/engine implements. Its host-backed rows are ordinary host rows
under the one special flat host package:

- the compiler identity is **`HostKey::builtin(builtin Spec, leaf)`** —
  `(builtin Spec, ModuleId(0), leaf)`;
- `ModuleId(0)` is the whole flat builtin host namespace (`trace_len`,
  `capture_stacktrace`, `weak_new`, `reflect_type_name`, …), matched by
  the VM's flat engine row table;
- the rows are installed by the driver's `HostPlan::install_engine` /
  `HostRegistry::install_engine` under their planned binding ids, marked
  as engine bindings and skipped structurally by `verify_against`. No
  embedder registers them.

The compiler distinguishes this from an ordinary user package merely
named `builtin`: `HostKey::for_decl` forces `ModuleId(0)` only for the
marked engine prelude (`Pkg.engine_builtin`), never for `spec.pkg() ==
"builtin"`.

## The surface grammar

```rut
host function name(params) -> T;            // crossing value signature; type
                                      // params cross as prepended u32 type ids
host async function name(params) -> T;      // the async twin — one row answering Future<T>
                                      // the driving loop polls its handler (below)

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
- **Generic host rows** — a `host function` / `host async function` may
  declare type parameters. Each type parameter crosses as one prepended
  `u32` type-id operand ahead of the value arguments (the call site emits
  one `Op::Const { TypeId }` per parameter); a type parameter in the
  value signature itself is not a crossing type and refuses at its span.
  A generic host row used as a first-class function value refuses (a
  function value cannot supply the prepended ids). An async host row's
  answer is one crossing shape, never a tuple.
- **No consts on a host row** — a host row is a function row; constants
  live beside it as ordinary module consts. builtin's `NAN` and the
  `math` family are the shape — declared `export const` in a file, bound
  through `import { NAN } from "builtin"` ([builtin and the packages](packages.md)). The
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
- **An `intrinsic function` in builtin is either a compiler-lowered
  intrinsic or a host-backed host row.** `panic` and the codec family
  (`encode_utf8`, `decode_utf8`, `decode_utf8_lossy`) plus the seven
  launcher rows (`launch`, `abort`, `sleep`, `race2`, `race_all`,
  `completer`, `resolve`) are builtin source with no body that the
  compiler lowers inline / to `Op::CallNat` — they mint no host row.
  The free `reflect_*` declarations and the host-backed intrinsic
  members (`StackTrace::capture`/`len`/…, `Weak::new`/`upgrade`) are
  **ordinary host rows**: the first lowering reference synthesizes a
  `Func::Host` row under the declaration/member `BodyKey::Node` with a
  flat builtin leaf (`reflect_type_name`, `capture_stacktrace`,
  `trace_len`, `weak_new`, …). There is no `EngineNative` body key and
  no intrinsic-only registry. Outside `builtin` an `intrinsic`
  declaration is a compile error, and an ordinary bodyless function is a
  compile error too: *a bodyless function is the engine's — declare it
  `intrinsic`, or spell a body*. There is no declaration-stub body pass.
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

The engine's lowering never consults the gate — it keys on builtin's
well-known symbols — so a module with no imports still iterates,
awaits, and launches; only spelling a name in source gates. The
ambient names (the primitive items) are the other set: vocabulary by
kind, no import ever, and an unused name in an import from "builtin" stays a
lint, not an error ([builtin and the packages](packages.md)).

## Signatures are derived, not hand-written

The registered callable's Rust shape **is** the rut row. The
**installer lane** is a `HostPkg` builder per package — rows at
structured world locators `(module_path, leaf)` with the exact module
path under `src/` (`index.rut`, `net/index.rut`), the package name
spelled once in `HostPkg::new` — handed to the chain with `.host(hp)`:

```rust
// one builder per package; the package name appears exactly once
let mut server = rut_vm::HostPkg::new("server");
rut_vm::pkg_fn!(server, ("index.rut", "subscribe"), (OpaqueRef, &str, &str) -> (),
    |_vm, _bus, _topic, _handler| Ok(()));
rut_vm::pkg_fn!(server, ("index.rut", "emit"), (OpaqueRef, &str, &str) -> (),
    |_vm, _bus, _topic, _payload| Ok(()));

// the built pkg rides the run chain; .compile() builds the HostPlan,
// resolves the locators against the mounted package, and installs it
let compiled = rut_driver::Session::builder()
    /* ..bundles.. */
    .host(server.build())
    .build()
    .compile()?;
```

`pkg_async_fn!` is the async twin: one locator registers one row whose
signature answers `Future<T>` and whose body is the one async handler
the engine drives — no family, no suffix rows. The raw macros —
`register!` / `register_async!` on a bare `HostRegistry` — remain the
escape hatch and take the dense `HostBindingId` from the plan (never a
name string); the explicit-id twins `pkg_fn_at!`/`pkg_async_fn_at!` and
`HostPkg::register_at`/`register_async_at` bind directly by id:

```rust
let plan = compiled.host_plan();
let mut hosts = rut_vm::interp::HostRegistry::new();
rut_vm::register!(
    hosts,
    plan.binding_id("server", "index.rut", "make").expect("server row"),
    (&str,) -> OpaqueRef,
    |vm: &mut rut_vm::interp::Vm, name: &str| vm.alloc_opaque_str(name.to_string()),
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
- One installer per package: a duplicate locator inside a builder
  panics, a second `.host(..)`/`.host_for(..)` pkg for the same package
  panics (at the `.compile()` install), and a pkg
  cannot spell another pkg's rows — the package name comes solely from
  `HostPkg::new`.

## The load-time contract — asymmetric, by design

Offering a package that declares host rows **declares**; the embedding
Rust **binds**. The contract is expressed by the driver's three
records around the compile:

- **pre-compile demand** — `Bundle::host_plan()` / `HostDemand`:
  `HostPlan::from_packages` populates `HostDemand` (`HostPlan::demand()`)
  from `LoadedPackages::host_rows()`, which derives only `Linkage::Host`
  rows with their structured `HostKey` and shapes; `HostDemandRow { spec,
  package, module_path, leaf, key, id, params, ret }` is the per-row
  demand record and `HostDemand::expected()` flattens it to the VM's
  `ExpectedHostFns` (`HostBindingId -> (params, ret)`). The pure
  compiler `HostBindings` pass assigns dense ids in sorted key order
  over all host rows (including host-backed builtin rows), so the
  demand side's ids match the compile's exactly.
- **post-compile plan** — `Compiled::host_plan()` / `HostPlan`:
  carries the same `HostKey → HostBindingId` map, locator indexes
  (`binding_id(package, module_path, leaf)`, `binding_id_in(spec,
  module_path, leaf)`, `binding_id_for_key`), the declared
  `HostPkgContext` (`declare`/`rows_of`/`is_declared`/`flatten`), and
  `bind_pkg`/`bind_pkg_in` to resolve a `HostPkg`'s structured locators
  against the mounted `Spec` and `ModuleTree` (exact module paths via
  `row_of_module_path`; doubled spellings refuse). `Compiled` also
  exposes `host_bindings()`.
- **explicit offer** — `HostOffer { spec: Spec, pkg: HostPkg }` with
  `SessionBuilder::host_for(offer)`: bind a `HostPkg` to one exact
  package key. Bare `.host(host_pkg)` resolves the unique loaded package
  with that name and panics on ambiguity; `.package(pkg)` binds a crate's
  bodies to its zip-root `Spec` (a first-mount collision with another
  `Spec` leaves those bodies inert).

The install checks the two sides against each other, per package:

- **a declared row never bound** — a panic naming the binding/package
  (the installer left it out), and boot refuses a `Func::Host` whose
  `binding` id has no registered body;
- **signature drift** on a declared row — a panic; this is the only
  drift gate on the boot path;
- **unmounted/unmatched locator rows** — the whole locator row goes to a
  separate **inert** table: no panic, no gate, never consulted by boot or
  `verify_against`. Blanket installs are legal (the CLI installs all of
  them; a program that offers a subset carries the rest as dead
  bindings).

The raw lane's `verify_against(&expected)` re-checks the whole flat
binding-id table and panics on all three mismatch structs:

1. **declared but unbound** — a rut call would trap mid-run;
2. **bound but undeclared** — no source declares what the host installed
   (engine binding ids are skipped structurally);
3. **signature drift** — the row says `(opaque, str, str) -> nil`, the
   binding took `(opaque, i64, str)`.

The law follows the offer: **offer what you bind** — with the asymmetry
the offer law needs: rut-declares-but-host-never-binds is loud;
host-binds-but-rut-never-declares rides inert.

## Binding ids, not strings

There are two identities, each owned by one layer:

- **compiler identity** — `HostKey { spec: Spec, module: ModuleId, name:
  Box<str> }`, a `rut-compiler` value. `HostKey::for_decl` keeps the
  declaring module row (forcing `ModuleId(0)` only for the marked engine
  prelude); `HostKey::builtin(spec, leaf)` spells the flat builtin host
  pkg. `HostBindings` maps every distinct key to one dense
  `HostBindingId` deterministically; L4 rejects duplicate keys.
  `LoadedPackages::host_locator(package, module_path, leaf)` /
  `host_key_in(spec, module_path, leaf)` resolve exact source locators
  against the loaded module trees.
- **runtime identity** — `HostBindingId`, an opaque dense `u32` newtype
  in `rut-ir`. The Linker emits `Func::Host(HostFuncCode { binding,
  label, params, ret })` from each `BodyCode::Host(HostBodyCode {
  host_key, params, ret })`; `label` is display-only, rendered once
  from `HostKey::display(module_path)` (`pkg:leaf` at the root,
  `pkg:module:leaf` under a module, `builtin:leaf` for the flat pkg).
  The VM `HostRegistry` and `HostPkgContext` are keyed only by
  `HostBindingId` and shapes — `Spec`, `ModuleId` and `HostKey` never
  reach the VM, and no lookup ever parses a label.

Calls compile to ordinary `Op::Call` of the host row's dense function
id. At boot the join resolves each `Func::Host.binding` against the
registry exactly once and installs the body in a fixed slot; a missing
binding is a construction error, never a runtime trap. There is no
`FuncCode.host` field, no registration string, and no `::` key
formatting/splitting. A typo'd locator fails the install contract,
never a runtime dispatch. IR cannot inline into native bodies; if a
body should be optimizable, it is rut source — the wrapper struct is
exactly that place.

## Async host functions

```rut
// http/rut/src/net/index.rut — an async row is ONE row whose signature
// is Future<T>, in the module file `net/index.rut`
export host async function http_send(c: opaque, method: str, url: str,
                            headers: str, body: bytes) -> opaque;
```

The embedder binds it with one `async` handler at its structured
locator `("net/index.rut", "http_send")`: the handler takes the row's
owned crossing parameters (no `&mut Vm` — a future cannot re-enter the
machine) and answers a Rust `Future<Output = Result<T, Trap>>`. The
row is one ordinary host row — its declared/effective return type is
`Future<T>` (`HostRow.ret` shape `Shape::future(answer)`) — with the
same `HostKey`/`HostBindingId`/`HostFuncCode` shape as any sync row:

```rust
use rut_vm::Trap;

let mut http = rut_vm::HostPkg::new("http");
rut_vm::pkg_async_fn!(http, ("net/index.rut", "http_send"),
    (OpaqueRef, String, String, String, Vec<u8>) -> OpaqueRef,
    |c: OpaqueRef, method: String, url: String, headers: String, body: Vec<u8>| async move {
        let (tx, rx) = rut_vm::oneshot::<OpaqueRef>();
        std::thread::spawn(move || {
            let _ = tx.send(do_request(c, &method, &url, &headers, &body));
        });
        rx.await.map_err(|_| Trap::new(rut_vm::TrapKind::Invalid, "worker dropped"))
    });
// the built pkg rides the chain: Session::builder()...host(http.build())

// the raw lane (bare registry, explicit dense binding id):
// let id = compiled.host_plan().binding_id("http", "net/index.rut", "http_send").unwrap();
// rut_vm::register_async!(hosts, id, (OpaqueRef, String, String, String, Vec<u8>) -> OpaqueRef, handler);
```

There is no async flag on `HostRow` or `HostFuncCode`, no `HostFamily`
or `HostAsyncPart`, no `__start`/`__yield`/`__take`/`__cancel` suffix
rows, and no family expansion in compiler, driver or VM. One row, one
async handler; the binding's derived signature is the same
`Future<T>` shape the declaration carries, so the install check
compares them structurally.

The handler's future is polled eagerly once at the mint and then while
the rut future is watched; an `Err(Trap)` traps at the `await`. The
answer crosses on the VM thread at the ready poll (`Hosted<T>` for a
payload born off the VM thread). `?` works inside the future, and a
worker learns of cancellation the Rust way: the rut future's death drops
the handler future and runs its `Drop`s, and the `oneshot::Sender::send`
answers `Err` once the receiver is gone. See
[the host futures bridge](host-futures.md) and [async and await](async.md).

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
`server`'s `subscribe`/`emit` rows at `("index.rut", "subscribe")` /
`("index.rut", "emit")` over its own `EventBus` box, the plugin
subscribes rut `offer function` names per topic, and every `emit`
re-enters rut to format the wire line — see
[03 — Plugin](../examples/03-plugin.md). For a full application host
with the repo's packages mounted and an async offer function, see
[06 — GitHub viewer CLI](../examples/06-github-viewer-cli.md).
