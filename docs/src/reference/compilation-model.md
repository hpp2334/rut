# The compilation model

rut compiles deterministically: a declared closure is a pure input, and
whole-program compilation is the **deterministic reference** — the same
closure in ⇒ the identical guest core-wasm module + `Emitted` metadata
out, on any machine, any day.

**There is one compile, and it consumes source.** A package is never
shipped compiled: the closure arrives as source (a directory, or a
[source zip](source-zip.md) with every dep embedded; a provider-bearing
package's zip also carries its declared provider artifacts), and the
consumer's toolchain compiles the root and every dependency in one run.
There is no object or archive publication model, no compiled guest
output in a package, and no artifact wire to stay compatible with. The
only binary in a package is the opaque provider artifact its manifest
declares for its host rows ([providers](providers.md)).

## The pipeline

```text
compile:   parsed packages + manifests → one package graph (collect; source parsed once in the package model)
check:     resolve + typecheck; every import resolves against the offered world
package:   each package resolves its own imports from its trees and its
           dependencies' compiled data, then compiles alone to one
           PkgCompiledData (declarations, keyed types, templates,
           retained typed IR bodies, dispatch, host rows)
templates: a generic body is checked once in its owner as a template;
           each specialization is retained where a call site asks for it
link:      the Linker mints program ids and lays the compiler-private
           Linked program (retained typed bodies + host rows + tables)
emit:      the wasm backend places FuelTick/CancelCheck on emitted copies,
           transforms async bodies, and encodes one structured core-wasm
           guest module + Emitted metadata
input:     CompiledRun::into_engine_input maps Emitted + driver provider
           records (with sha256) into the neutral EngineInput
run:       an engine (wasmtime/wasmi) validates, instantiates runtime →
           guest, binds providers, and drives offers
```

| stage | what happens | more |
|---|---|---|
| compile | the closure's sources become one package graph; every package is collected and gated once | [The frontend](frontend.md) |
| check | resolve + typecheck every package; an import leaf, member, or type that does not bind is a compile diagnostic | [The compiler pipeline](compiler.md) |
| package | one package compile owns its import resolution (`ImportResolver::resolve`), inputs, names, local type table, typed IR and emit handle; it reads its own trees and dependency compiled data only and answers `PkgCompiledData` | [The compiler pipeline](compiler.md) |
| templates | exported generics, public generic methods, field initializers and reachable generics are checked once as templates; a specialization is retained on demand with the owner's data | [The compiler pipeline](compiler.md) |
| link | `Linker::link` assigns final ids, mints the program's name ids, maps local ids and slots, deduplicates body keys, maps dispatch rows, maps compiler-internal `HostKey → HostBindingId`, and answers `Linked` | [The compiler pipeline](compiler.md) |
| emit | `Compilation::emit_wasm` produces `Emitted { module, static_end, table_size, offers, host_demands }` (with a program-wide `HostBindingId` collision check) | [The compiler pipeline](compiler.md) |
| input | the driver maps `Emitted` + provider records keyed by exact `Spec` into `EngineInput` | [Embedding](embedding.md) |
| run | engine builder validates + boots, binds providers, drives | [Loading and the embed loop](loading.md) |

The stages are the model's wiring, not the API's surface: a consumer
composes intent-level verbs — a directory is packed to bytes in memory,
a source zip is read as bytes, and both end at `Bundle::parse`; then
`Session::builder().bundle(..).compile()` runs the compile chain and
`CompiledRun::into_engine_input()` feeds an engine
([Embedding and host modules](embedding.md)).

**Compilation is manifest-driven.** The graph compiles the root and the
closure of every manifest-declared dependency — every `deps` row (and the
root's `dev-deps`) is an edge whether or not an import names it. A declared
dependency nobody imports still compiles: its exported bodies, offers and
declared host rows ship, and its diagnostics surface. A package mounted
into the world but declared by no manifest row in the closure compiles
nothing and contributes no body to the program.

## The deterministic contract

Whole-program compilation is a pure function of the declared closure: the
same emitted guest module bytes and metadata everywhere, independent of
caches, mounts, or how a consumer happens to spell its generics. Same
source + same dependency versions + same compiler version ⇒ identical
`Emitted` — byte equality for the wasm module — and the packer's own
determinism gives byte-identical zips. The compile determinism is what
makes traps/traces restorable ([Diagnostics, traces, and
symbolication](diagnostics.md)); the packer's determinism is what makes
published source zips cacheable and pin-stable.

## Keys, templates, and the Linker

Inside one package a row is referenced by a **local id** (`LocalTy`,
`LocalIface`, `LocalBody`, `LocalConst`, `LocalSlot`) and identified by
a **key** (`NodeKey`, `TypeKey`, `IfaceKey`, `BodyKey`, `ConstValue`).
The package's `PkgCompiledData` is the complete crossing surface:
surfaces, declarations, keyed type rows, interfaces, retained typed
bodies, constants, templates, specializations, dispatch rows and host
rows. A key appears once per table, so two import paths to one
declaration produce one row and one body.

The owner compiles once. Its `Compile::typecheck_templates` stage checks
every exported generic, public generic method and field initializer once
against `#<param>` placeholder rows and records the template closure as
typed IR; it emits nothing. When a call site meets an instantiation,
`Compile::specialize` substitutes the template's parameters, retains the
typed body in the owner's data and memoizes the result under
`(declaration, type_args)`. A same-key recursive call returns the
reserved body; a different-args recursion is an instantiation cycle
diagnostic labelled with the template owner. One body per key ships
program-wide: the Linker keeps the earliest copy and renumbers every
consumer to it. Specialization bodies are named `<decl><args>` (for
example `first::<int64, string>`).

A shape nobody instantiates compiles nowhere. That laziness is what
keeps a consumer's one-off `ArrFlow<Todo>` out of every other consumer's
program.

## The exports a consumer compiles against

A dependency's exports — export surfaces, declarations, type rows,
interface descriptors and retained typed bodies — are carried in that
dependency's `PkgCompiledData`. A consumer's own compile resolves its
import leaves (`ImportResolver::resolve`) and validates member sets and
types at compile time against that compiled data; a missing member is a
compile diagnostic, never a load surprise. There are no separately
published exports to drift from what compiles: the source is the truth,
and a source zip carries it. Provider descriptors are spec-independent
(rows + shapes + hashes); exact `Spec` binding and byte validation happen
at engine boot.

## Engine input, not a linked program artifact

The compiler's public output doors are read-only and structured:

- `Compilation::emit_wasm(&self) -> Result<Emitted, EmitError>`;
- `Compilation::diags(&self) -> &[PackageDiag]` — structured diagnostics
  carrying file label, span, kind and message; the compiler retains no
  package view, source map, AST JSON, dump or rendering door;
- `Compiler::compile(&packages, &root)` consumes the package model's
  `PackageInput` rows (borrowed parsed `Doc`s + package `Interner`, no
  parse in the compiler);
- driver `CompiledRun` owns presentation: `diags()`, `render_diags()`
  (against its own loaded source map), `ast_json()` (computed from the
  package model's root `Doc`), `dump()` (formatted from `Emitted`
  metadata), `provider_targets()`, and
  `into_engine_input() -> Result<EngineInput, RunError>`;
- engines validate the emitted guest module at boot through
  `rut-wasmcheck`; compiler test lanes validate emitted bytes as a
  dev-dependency — the compiler never calls `rut_wasmcheck`.

There is no public linked program, no typed-body API, and no
interpreter image: guest wasm bytes never cross the browser JS boundary
either; `rut-wasm` stores `Emitted`/`EngineInput` inside the outer
module ([the browser wasm engine](browser.md)).

## Where to read more

- [The compiler pipeline](compiler.md) — the compile stage, stage by
  stage.
- [Source packages and the source zip](source-zip.md) — the one package
  artifact: layout, identities, provider files, the store, the registry.
- [Loading and the embed loop](loading.md) — the consume tail: compile,
  `EngineInput`, boot, drive.
- [Providers](providers.md) — manifest/ABI/build/identity for host rows.
