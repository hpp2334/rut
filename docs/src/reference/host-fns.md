# Host functions and providers

Each surface declaration has one implementer:

| keyword | implementation lives in | bound at boot against |
|---|---|---|
| `host function` / `host async function` | a package-local **provider artifact** (WASI / native / `web-wasm`) declared in the manifest | the loader's exact-`Spec` demand/descriptor/row check (below) |
| `offer function` | the package's own rut source — a body | nothing; the embedder looks the name up |
| `intrinsic primitive <boot> { .. }` | the **compiler/runtime** — the ambient boot vocabulary | nothing; the decl is the primitive's member contract |
| `intrinsic function` / `intrinsic struct` | the **compiler/runtime** — lowered to runtime exports / inline wasm, legal only in `builtin` | nothing; the gate is the import line |

rut→rut names resolve through import edges
([modules and visibility](modules-and-visibility.md)); host→rut offer
functions are `offer function` ([loading and the embed loop](loading.md)).

## Host rows live in ordinary packages

A host row is a **bodiless signature an ordinary package declares** —
and it lives beside ordinary source, in the module tree of any package:

```rut
// server/src/index.rut — the rows ride the module tree like any decl
export host function subscribe(bus: opaque, topic: str, handler: str) -> nil;
export host function emit(bus: opaque, topic: str, payload: str) -> nil;
```

Any file of any package may declare `host function` / `host async
function` rows. A row under a sub-module sits in that module's file; the
compiler's identity for the row is the structured **`HostKey { spec:
Spec, module: ModuleId, name: Box<str> }`**, and the compiled demand
row carries the exact `Spec` + `module_path` (the file's path under
`src/`: `index.rut`, `net/index.rut`, `net/tls/index.rut`) + `leaf`. The
row's `RowHash` is spec-independent; its `HostBindingId` hashes
`(Spec, RowHash)`. The guest imports the uniform host row
`h{:08x}(args_ptr: i32, args_len: i32) -> i32`.

Consumers reach such a package the ordinary ways:

- declared in the manifest's `deps`
  ([project structure](project-structure.md), [dependency kinds](dependency-kinds.md));
  resolution is recursive, **first mount wins**;
- offered programmatically through `Bundle::builder()` / `Pkg::builder`
  ([embedding](embedding.md)).

A package with host rows declares its implementations as **provider
artifacts** in the same manifest:

```jsonc
// server/rut.jsonc
{
  "name": "server",
  "version": "0.2.0",
  "host": {
    "providers": [
      { "kind": "native", "target": "x86_64-unknown-linux-gnu",
        "artifact": "host/native/x86_64-unknown-linux-gnu/libserver_provider.so",
        "abi": 1 }
    ]
  }
}
```

The full manifest grammar, channel paths, capability catalog, identity,
ABI v1 contract, build lane, and policy live on the [providers](providers.md) page. In short: `rut-abi::provider` is the one wire/ABI
home, `rut-provider` is the authoring SDK (explicit imports, no
prelude), and the host layer (`ProviderDriver` in `rut-host`) owns
selection, policy, descriptor-row binding, result-block normalization,
async host futures, tokens, and reset. There is **no** static host-body
injection API, no host-package/registry registration type, no `entry`
symbol field, and no per-package host crate door.

The rows compile in the owning package's own compile: `host::lay` records
each row's `HostRowRecord` (its `HostKey`, keyed signature and
declaration). An `export` row joins the package's exports (a narrower row
stays intra-package, still declared, its host row still present for the
package's own calls). A consumer's compile type-checks calls against the
declared signatures; the providers bind at boot against the compiled
demands for the exact `Spec`. The package packs into a source zip with
its declared provider artifacts at the exact channel paths
([source packages and the source zip](source-zip.md)).

## The engine's own surface is `builtin`

`builtin` is one package of `intrinsic` declarations — `intrinsic
function`, `intrinsic struct`, and `intrinsic primitive` — that the
compiler/runtime implements. Builtin's host-backed intrinsic rows (free
`reflect_*` declarations and `StackTrace`/`Weak` members) are **not**
provider demands: the compiler lowers them to `rut:runtime` calls
(`rut_runtime_reflect_*`, `rut_runtime_stack_trace_capture/render`,
`rut_runtime_weak_*`), and the runtime module implements them. Codec,
launcher, and `panic` rows lower to runtime exports or inline wasm.
There is no host provider for `builtin`, and none of its rows enter
`Emitted.host_demands`.

## The surface grammar

```rut
host function name(params) -> T;            // crossing value signature; type
                                       // params cross as prepended u32 type ids
host async function name(params) -> T;      // the async twin — one row answering Future<T>
                                       // the host polls its provider future (below)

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
  shape is at most 16 nodes — a longer one refuses on the declaration —
  `?` is never over `nil` (no `?nil` lane), and named records, `[T]`,
  interface-typed values, and closures are compile errors on the
  declaration.
- **Shapes, not ids** — the row's annotation lowers to a `rut-abi::Shape`
  (an element, `?` of a shape, a tuple of shapes), and the provider's
  own row declaration derives the same shape. The loader compares demand
  shape and descriptor shape structurally; no host signature names an
  anonymous type by a runtime id.
- **Generic host rows** — a `host function` / `host async function` may
  declare type parameters. Each type parameter crosses as one prepended
  `u32` type-id operand ahead of the value arguments (`RowSpec.type_params`
  counts them; `params` begins with one `Shape::elem(TY_U32)` leaf per
  type parameter in the wire shape and hash; the SDK's `sync_row!(...,
  type_params = n, name: (u32, …) -> T)` spells the concrete handler
  signature). A type parameter in the value-signature leaf position is
  not a crossing type and refuses at its span. A generic host row used
  as a first-class function value refuses. An async host row's answer
  is one crossing shape, never a tuple.
- **No consts on a host row** — a host row is a function row; constants
  live beside it as ordinary module consts. The manifest's old `consts`
  table is retired: the key refuses loudly.
- **`any` is not in the language.** An `any` spelling fails at
  resolution as an unknown type. Seal polymorphic values with
  `opaque(v)` / `opaque::downcast<T>(v)` ([opaque](opaque.md)).
- **`intrinsic primitive` is builtin's boot vocabulary** — the one item
  only `builtin` spells: `intrinsic primitive str { .. }`,
  `intrinsic primitive i32 { .. }`. A bare `primitive` or an `intrinsic
  primitive` outside `builtin` is a compile error.
- **An `intrinsic function` in builtin is either compiler-lowered or a
  runtime-exported builtin row.** `panic`, the codec family
  (`encode_utf8`, `decode_utf8`, `decode_utf8_lossy`) and the seven
  launcher rows (`launch`, `abort`, `sleep`, `race2`, `race_all`,
  `completer`, `resolve`) lower to runtime exports/inline wasm; the free
  `reflect_*` declarations and the intrinsic members (`StackTrace::*`,
  `Weak::*`) lower to `rut_runtime_*` runtime calls. None mints a host
  row or a provider demand. Outside `builtin` an `intrinsic`
  declaration is a compile error, and an ordinary bodyless function is a
  compile error too: *a bodyless function is the engine's — declare it
  `intrinsic`, or spell a body*.
- **`opaque` wraps native state; wrapper structs are the one
  native-record shape.** Native state crosses as an `opaque` handle,
  and rut wraps the handle in a struct of its own — the wrapper-struct
  pattern ([native containers API surface](native-containers.md)).
  Destructors still run deterministically: when a box's rc hits 0, the
  host opaque table's refcount drops and the provider handle release is
  queued at the boundary.

builtin's exported names — the intrinsics and the structs — are
**import-gated**: they resolve only through `import { .. } from "builtin"`,
the way a package's names do. Using one without the use line is a
resolution miss that names the fix, never a bare "unknown name":

```text
`Future` is not in scope — `import { Future } from "builtin"`
```

The engine's lowering never consults the gate — it keys on builtin's
well-known symbols — so a module with no imports still iterates, awaits,
and launches; only spelling a name in source gates. The ambient names
(the primitive items) are the other set: vocabulary by kind, no import
ever, and an unused name in an import from "builtin" stays a lint, not
an error ([builtin and the packages](packages.md)).

## Signatures are derived, not hand-written

A provider row's Rust handler type **is** the rut row's wire shape. The
provider author declares rows with the SDK (`rut-provider`):

```rust
use rut_provider::{provider, sync_row, async_row, opaque, Ret, RowOutcome};

provider!(package = "server", rows = [
    sync_row!(module = "index.rut", subscribe: (opaque, str, str) -> ()),
    sync_row!(module = "index.rut", emit: (opaque, str, str) -> ()),
]);
```

`module` is required because `RowHash` includes the module path under
`src/` (a literal precomputed `row_hash = 0x…` escape exists for
special cases; the fixture suite covers nested modules). The macro
expands the fixed ABI v1 exports and the descriptor; there is no
locator-string API, no per-package `register!` macro, and no dense-id raw
lane. The host does not take closures; a host implementation is a
provider artifact loaded under policy.

- The handler parameter/return types are concrete Rust wire types
  (`i8..i64`, `u8..u64`, `f32`, `f64`, `bool`, `String`/`&str`, `Vec<u8>`,
  `Opaque`, `Option<T>`, tuples of 1..=8) — an unsupported type is a
  compile error at the macro site.
- A sync row returns `RowOutcome<T>`: `Ok(v)`, `Failed(Trap)`, or
  `Cancelled`. An async row returns `AsyncPoll<T>`: `Ready(outcome)`,
  `Pending`, or `PendingUnwakeable`; a pending row resolves later with
  `resolve_async`/`resolve_current`. A `Failed(Trap)` becomes a FAILED
  result block whose `TrapPacket` the guest receives on the fault
  channel.
- Every provider instance runs **outside** the guest Store; a row body
  receives no engine/guest handle and can never re-enter the guest.

## The load-time contract

Offering a package that declares host rows **declares**; the provider
artifacts and the host policy **bind**. The loader checks each exact
`Spec`:

1. `Emitted` carries `host_demands: Vec<HostDemandRow>` — every user
   package host row (not builtin intrinsics) with `Spec`, package name,
   `module_path`, `leaf`, `row_hash`, `binding_id`, `type_params`,
   `params`, `ret` (the answer-only inner `T`), `is_async`.
   `Compilation::emit_wasm` refuses a program-wide `HostBindingId`
   collision loudly.
2. Driver `Bundle`/`Compiled` maps carry provider records keyed by exact
   `Spec`: manifest `ProviderDecl` + committed artifact bytes + computed
   sha256. `Compiled::provider_targets()` exposes
   `{package_name, package_hash, kind, target, artifact_path,
   artifact_sha256}` for policy authoring.
3. An engine builder validates each selected provider before
   instantiation: artifact sha256 matches the record and the policy
   allowlist, manifest rows/kind/target/ABI and channel paths are
   valid, provider wasm passes `rut-wasmcheck` (feature allowlist,
   start-section refusal, memory max ≤ 32768 pages, exports incl.
   `memory`, imports only `rut:provider_api` + declared/granted
   capabilities), and `describe` matches the compiled demands for that
   exact `Spec` one-for-one (no missing/extra/duplicate row hash; no
   shape or `is_async` drift; package name equal; inner-T `ret`).
4. Any mismatch fails boot loudly naming package `Spec`, target, kind,
   and row — **before** any provider row body runs. A host demand with no
   matching selected provider (including a denied capability or a
   missing native allowlist entry) is a boot failure. Unselected rows
   (e.g. `wasi`/`native` on the browser) are ignored.

The law follows the offer: **offer what you bind** — a rut row with no
matching provider fails loudly; providers cannot declare rows the
compiled demands do not ask for (an extra descriptor row fails).

## Identity and no string keys

There are two identities, each owned by one layer:

- **Compiler/demand identity** — `HostKey { spec: Spec, module:
  ModuleId, name: Box<str> }` in `rut-compiler`; `Spec` is the package
  name + fingerprint over manifest + `src/**` + declared provider
  path+bytes. `HostKey::for_decl` keeps the declaring module row and
  forces `ModuleId(0)` only for the marked engine prelude
  (`Pkg.engine_builtin`), never a package merely named `builtin`.
  `HostBindings` maps every distinct key to one dense `HostBindingId`;
  the structured demand/descriptor contract is the wire truth.
- **Provider/SDK identity** — `RowSpec { package_name, module_path,
  leaf, type_params, params, ret, is_async }` → `row_hash(u64)`; the
  provider descriptor carries `package_name` + row hashes/shapes/async —
  never a `Spec`. `HostBindingId = u32(hash(Spec, row_hash))` spelled in
  the guest import as `h{:08x}`.

No rendered `builtin::…` or `pkg::module::leaf` string is ever a host
key or registration. There is no `FuncCode.host` field, no
`ModuleEdges::name_segments`, no `registration_string`/`rel_name`/
`full_name`, no `::` splitting/formatting of keys, and no `EngineNative`
body key or family suffix row. The source gate
`crates/rut-compiler/tests/host_key_gate.rs` refuses those shapes.

## Async host functions

```rut
// http/rut/src/net/index.rut
export host async function http_send(c: opaque, method: str, url: str,
                            headers: str, body: bytes) -> opaque;
```

The provider declares one async row — its answer is the inner `T`
(`http_send`'s ret shape is `opaque`, with `is_async: true`), not a
`Future<T>` shape in the descriptor. The host calls the provider's
`call_async` on the guest's host-row import, pre-registering a
generation-tagged future id, then eager-polls at mint:

- a ready result block settles an immediate host future (the guest's
  `FutureFromHost` reads it via the runtime hooks);
- pending stays a running host-future record until the engine polls it
  or a wake source signals. Native providers register a wake source via
  the vtable; browser `web-wasm` providers signal through the capability
  bridge / JS Promise wake (host-bridge, never synchronous reentry).
- cancellation calls the provider's `cancel_async` barrier and releases
  the future id; stale/late wakes are generation-fenced and ignored.

There is no async flag on a row's runtime identity beyond the demand's
`is_async`, no `HostFamily`, no `__start`/`__yield`/`__take`/`__cancel`
suffix rows, and no family expansion. One row, one provider declaration,
one future id. See [the host futures bridge](host-futures.md) and [async
and await](async.md).

The standard `http` package's rows live in its module tree and are
implemented by its declared native + web-wasm providers, so an embedder
only chooses policy, never implementation code
([providers](providers.md), [builtin and the packages](packages.md)).
