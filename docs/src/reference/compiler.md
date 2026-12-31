# The compiler pipeline

Compilation is AOT, in-process, and deterministic: the compiler consumes
source, typechecks to **typed IR** (the only semantic IR), and emits one
**structured core-wasm** guest module plus `Emitted` metadata. There is
no executable op stream, no interpreter image, and no deopt/tiering path.
The model around this stage — the deterministic reference, templates,
and the one artifact — is [The compilation model](compilation-model.md).

```
source ─► lex/parse (rut-ast)                            [The frontend](frontend.md)
      ─► collect + gate the program graph (rut-compiler/graph)
      ─► one package compile: declare + typecheck + lower  (rut-compiler/pkg)
         ─► PkgCompiledData (keyed declarations, types, retained typed bodies)
      ─► the Linker: Link the one program (rut-compiler/link)
         ─► Linked: retained typed bodies + host rows + tables (compiler-private)
      ─► emit_wasm (rut-compiler/wasm): place FuelTick/CancelCheck on
         emitted copies, transform async bodies into state record +
         release thunk + poll function, encode structured core wasm
      ─► Emitted { module, static_end, table_size, offers, host_demands }
```

Compilation is one-shot: `Compiler::compile(&packages, &root)` consumes the
package model's `PackageInput` slice (borrowed parsed docs and package name
tables — no parsing happens here) and returns the `Compilation`: structured
diagnostics plus `emit_wasm`, which answers the one guest module. No package
view, rendering, AST JSON or dump lives on the result — the driver owns
presentation, and the engines validate the emitted artifact at boot. There
is no long-lived compiler session and no executable IR artifact.

A package is the unit of compilation, and **a package compiles alone**
(K1): its compile resolves its own import leaves (`ImportResolver::resolve`)
against its own loaded files and the graph's `CompiledDeps` (the compiled
data of the packages it reaches), then owns its inputs (`CompileInputs` —
its declared `deps` plus the `closure` of transitively referenced owners,
and its resolved import index). It answers one `PkgCompiledData`; no
package compile mints a program id or touches another package's tables.
The graph collects the program once, gates every package's parse panel
and import heads together, hands each package its `CompiledDeps`, compiles
the packages in topological order, and hands the compiled data to the
**Linker** — the only place a program id is minted (`link::Linker`). The
Linker lays the compiler-private `Linked` program (global type/interface/
dispatch tables, retained typed IR bodies, host-row entries, host binding
ids). The wasm backend consumes `Linked` directly; no executable IR
artifact exists.

A package's module files share that compile. Every module's ordinary
bodies and host rows compile in its package: a `host function` /
`host async function` row is a declared free row carrying the compiler
identity `HostKey { spec: Spec, module: ModuleId, name: Box<str> }` in a
`HostRowRecord`; the Linker maps it through `HostBindings` to a
`HostBindingId` and emits a **compiled host demand** (`HostDemandRow
{ package: Spec, package_name, module_path, leaf, row_hash, binding_id,
type_params, params, ret, is_async }`) plus the guest's uniform
`h{:08x}` import. An `export` row joins the package's surfaces like any
other decl. A package's provider artifacts are loaded by the host
against its exact `Spec` at boot ([host functions](host-fns.md),
[providers](providers.md)).

## Keys, local ids, and compiled data

The intermediate between a package compile and the Linker is spelled in
two vocabularies:

- **Keys** name things program-wide. `NodeKey { pkg, module, node }` names
  a declaration; `TypeKey` names a type (`Fixed`, `Decl { decl, type_args }`,
  `GenericParam`, `Array`, `Opt`, `Map`, `Tuple`, `Fn`, `Future`,
  `IfaceObj`, `CaptureCell`, `Derived`, `Member`); `IfaceKey` names an
  interface descriptor; `BodyKey` names a body (`Node { node, type_args }`
  — no intrinsic-only or family body key); `ConstValue` carries a
  constant. A host row's compiler identity is its structured `HostKey
  { spec, module, name }` (`Spec` and `ModuleId` stay in `rut-compiler`,
  never in the ABI/engines). A key is canonical by construction — there is
  no canonicalizer, and there is no `TypeId` inside a package's own tables.
- **Local ids** reference a package's own tables: `LocalTy`,
  `LocalIface`, `LocalBody`, `LocalConst`, `LocalSlot`, `IdentId`. A key
  appears once per table, so two import paths to one declaration share
  its local id and one `LocalBody`. An `IdentId` is a local id like the
  rest: it names a row of ONE name table — the package's own
  (`Pkg.names`, minted at load) or a compile's copy of it — and no two
  tables' ids are compared; the well-known ids (`rut_ast::sym`) are the
  only ones that mean the same in every table.

`PkgCompiledData` carries a package's `modules`, `surfaces` (export rows,
re-export edges, namespaces, visibility and capability gates), `decls`,
`types` (each row is its key, its `TyKind`, and a stored label only for
`CaptureCell`/`Derived`), `ifaces`, `bodies` (`BodyKey` plus retained
typed IR body or host declaration), `consts`, `templates`,
`specializations`, `offers`, `dispatch` (vtables, disposals, type-impl
pairs), and `host_rows` (`HostRowRecord { key, decl, host_key, params,
ret, type_params }`). One key has one body program-wide (K5).

Everything crossing data carries is a `Name` (its spelling beside the
owner's local id), never a bare `IdentId`. The compile's first act —
`Compile::over`, the actor's one constructor — copies the package's table
and calls `Reached::in_names`, re-minting each reached dependency's
compiled data — each owner once — into that table; from then on every id
the compile sees is its own. `ImportResolver::resolve` matches an import
leaf's source spelling against a dependency's export rows and records
keys, never a name id. The Linker re-mints every `Name` it lays into one
link-local table, so the program's names are program-unique per spelling
and the well-known ids survive.

## Stages

The order below is the whole schedule (`pkg/pipeline.rs`'s
`Compile::schedule`); no stage calls another, and the package's
diagnostics are one list that stops the schedule.

| stage | crate | in → out | notes |
|---|---|---|---|
| lex + parse | `rut-ast` | source → `Doc` per module file + diags | one flat arena per file, no recursion |
| collect the graph | `rut-compiler/graph` | package input facts → `ProgramGraph` | collect once, gate every package, hand each compile its `CompiledDeps`, compile in topological order |
| `ImportResolver::resolve` (in `Compile::compile`) | `rut-compiler/pkg` | package trees + `CompiledDeps` → `ImportIndex` | package-owned; runs before `Compile::over`; reports I1–I3 |
| `Compile::over` | `Compile` | `Reached` → the actor's tables | the actor's one constructor: copies the package's name table (N2), re-mints reached owners (N5), makes `Types` |
| `Compile::lay_hosts` | `Compile` | `Linkage::Host` declarations → `HostRows` | `HostKey` + host-row records; an async row is one row with `is_async: true` |
| `Compile::bind_deps` / `Compile::check_bound` | `Compile` | compiled-data surfaces → `Bound` | binds imported declarations by key; checks every import leaf |
| `Compile::declare_all` | `Compile` | package files → `DeclEntry` rows in `Build` | names bind in `PkgScope`; declared types, fields, interfaces, const rows |
| `Compile::typecheck_own` | `Compile` | every own body root → typed IR in `Build` | walks every root in order with continue-on-failure |
| `Compile::typecheck_templates` | `Compile` | exported generics, public generic methods, initializers, reachable generics | records the template closure; emits nothing |
| `Compile::lower_bodies` (published) | `Compile` | published bodies → retained typed IR body entries | there is no op lowering; bodies are retained as typed IR; specializations are recorded where asked |
| `Compile::build_vtables` | `Compile` | dispatch pairs → vtable fills | idempotent by key |
| `Compile::disposal_impls` | `Compile` | disposal bodies | fills disposal rows |
| `build.record_offers` | `Compile` | `offer function` rows → offer table | |
| `Compile::mint_rows` | `Compile` | surfaces → `Compile.surfaces` | the snapshot seam |
| `Compile::lower_bodies` (private) | `Compile` | private bodies → retained typed IR body entries | |
| `Compile::enumerate_closed_unions` | `Compile` | closed-union instantiations → specializations | runs before the last fill pass |
| `Compile::build_vtables` | `Compile` | settled dispatch tables | fills pairs added by private bodies and closed unions |
| `Compile::specialize` | `Compile` | `(Template, type_args)` → `LocalBody` | asked at the call/member sites |
| `Compile::snapshot` | `Compile` | package state → `PkgCompiledData` | the compile's one read-half door |
| `Linker::link` | `rut-compiler/link` | compiled data graph → `Linked` | assigns final ids, maps `HostKey → HostBindingId`, lays types/ifaces/dispatch/host rows, renumbers bodies (retains typed IR), missing-body/vtable/disposal/host-constraint/duplicate-`HostKey` checks |
| `Compilation::emit_wasm` | `rut-compiler/wasm` | `Linked` (+ retained typed bodies) → `Emitted` | place `FuelTick`/`CancelCheck` on emitted copies; async state-machine transform; structured wasm encode; static image; element/table layout; offers; host demands; binding-id collision check |

The middle stages are deliberately **one crate**: `Compile` is the
actor every stage is a method on — it owns the name world, the type
table, the host rows, the emit handle and the compile's name table; a
stage is a method, and its working state dies with it. Before the actor
exists, `Compile::compile` resolves the package's own imports
(`ImportResolver::resolve`) against its own trees and the graph's
`CompiledDeps`, then derives `Reached` (`Reached::from_compiled`);
`Compile::over` is the actor's one constructor. Bodies compile in two
bands — published before the exports seam, private after it — and the
exported generic bodies are checked once as templates with them.

## Resolve

Name resolution walks the AST and binds every path to a symbol:

- `import` edges resolve against the run's offered pkgs — exact,
  single-step: a bare specifier resolves only if a pkg with that name
  was offered. Missing pkgs diagnose against the consumer manifest (see
  [Loading](loading.md) and [Dependency kinds](dependency-kinds.md)).
- `Self` binds inside a type's body; the visibility dials are checked per
  [Modules and visibility](modules-and-visibility.md).
- Record construction is decided here: a literal `C { .. }` is legal
  exactly where every field of `C` is visible, and a struct constructs
  through its struct methods (`C::new(..)`); no call form exists —
  `C(..)` refuses ([Structs and records](structs.md)).
- `is_same_type::<T, U>()` resolves its type operands to the type
  table's identity rows and folds at the call; an unknown spelling is
  the one diagnostic ([Reified types and layout](reified-types.md)).
  `__builtin_typeof T` — the raw-id word under the fold — is spellable
  only inside the engine package (`builtin`).
- `host` surface references resolve against the declaration surfaces of
  the packages the module imports, binding each call to the row's
  declaration key.

## Typecheck

Bidirectional inference: expected types flow down, literal types flow up.
Every expression node is decorated with a type key (an index into the
compile's local table during compilation; the Linker renumbers it).
Generic calls get their instantiation inferred or take it explicitly
(`downcast::<Point>(o)`).

Laws enforced here:

- **The `==` law** — numeric/`bool` primitives compare by value, `str`
  and `bytes` by content; every other type — records and tuples
  included — compares by cell identity; `?T == ?T` compares as `T | nil`
  and `p == nil` / `p != nil` compare against null, while a mixed
  nullable/plain compare is the demand-`!` error and a comparison between
  two different non-nullable types diagnoses
  ``cannot compare `A` with `B` — operands must have the same type``.
- **The type-question folds** — an `is_same_type::<T, U>()` call with
  both arguments concrete folds to a constant; when both sides of an
  `==`/`!=` are `__builtin_typeof` spellings, the comparison folds the
  same way and dead arms prune.
- **Union bounds** — a generic parameter's `requires T1 | T2` bound is
  checked at every site that completes the substitution
  ([Type aliases and union bounds](type-aliases.md)).
- **Interface bounds** — a `T requires I` bound admits exactly the
  types whose head names `I` ([Interfaces and dispatch](interfaces.md)).
- **The const law** — a module constant has one type and one value,
  fixed when declarations are laid, and its initializer is a load-time
  literal (`Int`, `Float`, `Str` plain or raw, `Bool`; a `-`-signed
  `Float` literal is its exact bit-level negation) — anything else is
  refused with ``module `const` initializers must be load-time
  expressions — literals only in this build``. A constant crosses
  packages iff its type is `f64` and its value is a float; every other
  kind is package-local and refused at the import leaf, a
  `export { … } from` re-export edge, or the namespace walk with one
  diagnostic: `` `{name}` is a module const — it does not cross packages;
  only an `f64` float module const crosses — bind it inside its own
  package or expose it through a function ``.
- **The crossing rule** — an `offer function`'s published signature may
  only use types that cross the host boundary: primitives, `str`,
  `bytes`, `opaque`, `[T]` where `T` crosses, `map<K, V>` with an
  admitted map key and crossing `V`, `?T` over a crossing type, and
  tuples of crossing types ([The host boundary](../core-concepts/host-boundary.md)).

There is no orphan rule to enforce — nothing registers. Conformance is
proved once at the type's `implement` clause; every boundary and generic
bound reads that declaration, never a program-wide search.

## Templates and specialization

Generic functions and methods never reach the emitter as generic wasm. A
generic body is checked once, in its owner, when the package's
`Compile::typecheck_templates` stage builds the **template closure**:
every exported generic function, every public bodied method of a generic
struct (or generic method), every struct field initializer, and every
generic declaration reachable from an own body's typed IR or from a
declared fill, transitively. Each template records its resolved `decl`,
`name`, `params: Vec<GenericParamKey>`, and `TypedIr`. The check binds
parameters to their placeholder rows and emits nothing.

A **specialization** is materialized where it is asked
(`Compile::specialize`): substitute `params` with the concrete
`type_args`, place every key in the owner's compile tables, retain the
typed IR, and answer a `LocalBody`. Its name is `<decl><args>` (for
example `first::<i64, str>`); a nested lambda or async block keeps its own
node's `lambda@{idx}` / `async@{idx}` spelling. The `specializations` list
memoizes `(decl, type_args)`; a same-key recursive call returns the
reserved `LocalBody` while it is in progress, and a different-args
recursion on the active declaration is refused by name as an
instantiation cycle. One body ships per `BodyKey` program-wide: the
Linker keeps the earliest owner's copy and every consumer's call
renumbers to it. Field initializers follow the same law. Closed-union
exported generics enumerate their parameter-closed instantiations in
`Compile::enumerate_closed_unions` before the final vtable fill.

Labels are derived, not stored: the one label law
(`keyed/label.rs::label`) renders a `TypeKey` from its declaration names,
generic parameter names, boot labels and the stored labels of
`CaptureCell`/`Derived` rows.

## Host rows and intrinsics

There are two source linkages and **one host-row model**:

- **`Linkage::Host`** (`host function` / `host async function`) is owned
  by `Compile::lay_hosts`. Every row gets a `HostRowRecord`; the Linker
  maps its compiler-internal `HostKey` through `HostBindings` to one dense
  `HostBindingId` (sorted, deterministic; a program-wide collision check
  runs in `emit_wasm`) and records one `HostDemandRow` with the exact
  package `Spec`, `module_path`, `leaf`, `row_hash`, `binding_id`,
  `type_params`, `params`, `ret` (answer-only inner T), and `is_async`.
  `HostKey::for_decl` keeps the declaring module row and forces
  `ModuleId(0)` only for the marked engine prelude (`Pkg.engine_builtin`,
  never a package merely named `builtin`). Every host row is a
  single-body leaf row regardless of generic parameters:
  `Compile::lay_hosts` defines one body keyed
  `BodyKey::Node { node, type_args: [] }` with `type_params =
  generics.len()`, binding classifies `Linkage::Host` before genericity in
  both named-import and namespace paths (so generic host rows live in
  `foreign_fns`/`tree.fns`, never `ForeignGenericFn`), and call-site type
  arguments are emitted as leading `u32` operands. A generic host row
  prepends one type-id `u32` leaf per type parameter to params and the
  hash; cross-package generic sync and async calls compile, emit one
  demand with `type_params` and leading `TY_U32` shapes, and boot-bind.
- **`Linkage::Intrinsic`** covers builtin rows. `rut-abi::runtime`'s
  `IntrinsicTable` is the ONE canonical ABI catalog (owner, module, leaf,
  runtime export, `FnSig`, category `Builtin|Launcher|Reflect`; `panic`
  is the inline row with no runtime export). The compiler's
  `keyed/intrinsic.rs::IntrinsicTable` is only the lowering-shape/class
  view (`IntrinsicCallShape`, `IntrinsicClass::{RuntimeBacked,
  InlineLowered, AsyncLauncher}` and the `TypeKey` view derived from the
  ABI `FnSig`) keyed by ABI row ids — it keeps no duplicate
  owner/leaf/export/signature list and no `builtin_export` map.
  `StackTrace`/`Weak`/`reflect_*`/codec/launcher/panic rows lower to
  `rut:runtime` calls or inline wasm and mint **no host row and no
  provider demand**. There is no intrinsic-only host registry or
  `EngineNative` body key.

  `rut-abi::shape` owns the `Shape` node decode and host-shape limits
  (`Shape::from_nodes`, `Shape::answer_inner`, `Shape::within_node_cap`,
  `MAX_TUPLE_ELEMS`); `host.rs` keeps only source-AST checking and
  diagnostic spans, and `wasm/ctx.rs` calls `Shape::from_nodes`.

### Future direction: host-expressible builtin rows (not this plan)

`StackTrace`, `Weak`, the codecs and `panic` remain compiler/runtime
intrinsics for now: today's concrete host-row `Shape` ABI cannot spell
generic typed opaque handles, method/static/receiver rows, tuple/option
answers or a terminal trap marker. A later plan may migrate them onto the
engine builtin provider once the host row ABI gains those shapes, so
builtin rows would mint ordinary provider demands like a `kind:"rust"`
package. Until then they stay in `IntrinsicTable` with honest categories;
there is no half-host special case and no compatibility lane.

## Optimization

The compiler is honest by construction: emit once, and the structured
wasm must be right the first time. The fixed pass set has no flags:

1. **Folding** — constant arithmetic, `is_same_type` folds, folded
   `__builtin_typeof` comparisons, dead branches.
2. **Wasm-level structure** — typed IR lowers directly to structured
   wasm control (`if`/`when`/`loop`/`for` → structured blocks/loops),
   locals mapped from typed bindings, direct wasm calls for known
   targets, `call_indirect` through the shared funcref table for
   interface calls, inline arithmetic/scalar operations.
3. **Runtime calls** — value operations, allocator/retain/release, and
   intrinsics call `rut:runtime` imports; host rows call the uniform
   `h{:08x}` import via packed args in the runtime temp buffer.
4. **Async transform** — async bodies become state-record poll machines
   over only the values live across awaits, with an `init_bits` header
   sized to the live ref fields, generated release thunks that release
   initialized state refs once, and poll selectors (`br_table`).
   Child-future ownership and cancellation are runtime ownership-graph
   edges, not compiler state tags.
5. **Fuel placement** — `FuelTick { cost: 1 }` at every function entry
   and loop-body entry on the emitted copy; no pass reorders/removes/
   folds checkpoints.
6. **Static image** — string literals + descriptor/vtable/trace/release/
   disposal tables are built into static data (`static_end`); composite
   literals allocate fresh heap cells.
7. **Interface dispatch / pattern lowering** — interface calls become
   table-indexed `call_indirect`; enum `when` becomes a `br_table` over
   the tag; downcast chains become descriptor comparisons.

## Linker

The Linker reads compiled data only and mints every program id:

1. assign final type, interface, const and body ids (boot `Fixed` rows map
   to themselves; the `HostBindings` table already fixes every
   `HostKey → HostBindingId`);
2. lay the type rows, interface descriptors, consts and bodies, mapping
   local ids to final ids and labels through `GraphLabels` and
   re-minting every laid `Name` into one link-local table; type aliases
   rewrite `Name`s through `TypeKey` normalization;
3. compute the final interface slot table in topological iface order and
   map each package's local slot offsets into it;
4. renumber each kept body's types and retained typed-IR references and
   record each package's `Numbering`;
5. run the missing-body, missing vtable/disposal-fill, host-constraint,
   and duplicate `HostKey` checks, prove no unsettled reference remains,
   and answer `Linked` (retained typed IR bodies + host rows). An
   unresolved-body linker failure is a source-spanned diagnostic from the
   reserving call site (`file:line:col`) naming the target
   package/declaration, never an unspanned internal body tag.

The wasm backend (`Compilation::emit_wasm`) then consumes `Linked`:
`wasm::lower` transforms/plans bodies (async state machines, structured
statements, intrinsics), `wasm::emit` encodes the `Module` with the
runtime/shared-memory/table imports, element segments, static image,
offers and host demands. `Emitted.offers` names a unique linker-assigned
export symbol per offer; duplicate callable offer names are a loud
emit/link error.

## Async lowering

Async bodies are transformed on the emitted copy from retained typed IR:
each becomes a named state record (only the values live across awaits
plus an `init_bits` header sized to its live ref fields) + generated
release thunk (releases initialized state refs once) + poll function
selected by a guest `br_table`; `StateAlloc`/`FutureMint`/
`FutureFromHost`/`FutureAwait`/`FutureTake`/`FutureRaise`/`FutureResolve`
/`FutureReject`/`FutureCancel`/`AdoptHostResult`/`Fault*`/`CancelCheck`
lower to runtime calls and explicit checks. Ownership and cancellation
of child futures live in the runtime ownership graph, not in compiler
state or the release thunk. The full protocol lives in
[Async and await](async.md) and [launched futures](launched-futures.md).

## Determinism

Same source + same dependency versions + same compiler version ⇒ the
identical emitted module bytes and metadata, on any machine, any day.
Every stage's ordering is fixed, and the graph compiles dependencies in a
fixed topological order before the Linker lays the program. This is what
makes packed source zips pin-stable and trace metadata deterministic
([Diagnostics, traces, and symbolication](diagnostics.md)).
