# The compiler pipeline

Compilation is AOT, in-process, and deterministic. There is no JIT and no
deoptimization: whatever the checker proves is final, and the emitted
bytecode is the whole story. The model around this stage — the
deterministic reference, templates, and the one program — is
[The compilation model](compilation-model.md).

```
source ─► lex/parse (rut-ast)                            [The frontend](frontend.md)
      ─► collect + gate the program graph (rut-compiler/graph)
      ─► one package compile: declare + typecheck + lower  (rut-compiler/pkg)
         ─► PkgCompiledData (keyed declarations, types, bodies, dispatch)
      ─► the Linker: assemble the one Program (rut-compiler/link)
      ─► Program::finish — one finished Program      [Typed bytecode](typed-bytecode.md)
```

Compilation is one-shot: `Compiler` is a builder of staged packages, and
`Compiler::compile(self, root)` parses them once and returns the linked
graph beside the parsed `LoadedPackages`; there is no long-lived
compiler session.

A package is the unit of compilation, and **a package compiles alone**
(K1): its compile resolves its own import leaves (`ImportResolver::resolve`)
against its own loaded files and the graph's `CompiledDeps` (the compiled
data of the packages it reaches), then owns its inputs (`CompileInputs` —
its declared `deps` plus the `closure` of transitively referenced owners,
and its resolved import index). It answers one `PkgCompiledData`; no
package compile mints a program id or touches another package's tables.
The graph collects the program once, gates every package's parse panel
and use heads together, hands each package its `CompiledDeps`, compiles
the packages in topological order, and hands the compiled data to the
**Linker** — the only place a program id is minted (`link::Linker`). The
Linker lays the one `Program` and calls `Program::finish`.

A package's module files share that compile. Every module's ordinary
bodies and host rows compile in its package: a `host function` /
`host async function` row is a declared free row carrying the compiler
identity `HostKey { spec: Spec, module: ModuleId, name: Box<str> }` in a
`HostRowRecord` and a `BodyCode::Host(HostBodyCode { host_key, params,
ret })` body; the Linker resolves the key to a dense `HostBindingId` and
emits `Func::Host(HostFuncCode { binding, label, params, ret })` in the
program's function table. An `export` row joins the package's surfaces
like any other decl. The embedder binds the host rows by binding id at
boot ([Host functions](host-fns.md)).

## Keys, local ids, and compiled data

The intermediate between a package compile and the Linker is spelled in
two vocabularies:

- **Keys** name things program-wide. `NodeKey { pkg, module, node }` names
  a declaration; `TypeKey` names a type (`Fixed`, `Decl { decl, type_args }`,
  `GenericParam`, `Array`, `Opt`, `Map`, `Tuple`, `Fn`, `Future`,
  `IfaceObj`, `CaptureCell`, `Derived`, `Member`); `IfaceKey` names an
  interface descriptor; `BodyKey` names a body (`Node { node, type_args }`
  — there is no intrinsic-only or family body key); `ConstValue` carries
  a constant. A host row's compiler identity is its structured `HostKey
  { spec, module, name }` (`Spec` and `ModuleId` stay in `rut-compiler`,
  never in the IR/VM). A key
  is canonical by construction — there is no canonicalizer, and there is
  no `TypeId` inside a package's own tables.
- **Local ids** reference a package's own tables: `LocalTy`,
  `LocalIface`, `LocalBody`, `LocalConst`, `LocalSlot`, `IdentId`. A key
  appears once per table, so two import paths to one declaration share
  its local id and one `LocalBody`. An `IdentId` is a local id like the
  rest: it names a row of ONE name table — the package's own
  (`Pkg.names`, minted at load) or a compile's copy of it — and no two
  tables' ids are compared; the well-known ids (`rut_ir::sym`) are the
  only ones that mean the same in every table.

`PkgCompiledData` carries a package's `modules`, `surfaces` (export rows,
re-export edges, namespaces, visibility and capability gates), `decls`
(all `DeclSpec`s: structs with methods/fields/impls, enums, interfaces,
methods, functions, constants, aliases), `types` (each row is its key, its
`TyKind`, and a stored label only for `CaptureCell`/`Derived`), `ifaces`
(keyed descriptors), `bodies` (`BodyKey` plus optional `BodyCode` —
`Rut(FuncCode)` or `Host(HostBodyCode)`), `consts`,
`templates`, `specializations`, `offers`, `dispatch` (vtables,
disposals, type-impl pairs), and `host_rows` (`HostRowRecord { key,
decl, host_key, params, ret, type_params }`). A body entry with no code
references a body another package compiled; one key has one body
program-wide (K5).

Everything crossing data carries is a `Name` (its spelling beside the
owner's local id), never a bare `IdentId`. The compile's first act —
`Compile::over`, the actor's one constructor — copies the package's table
and calls `Reached::in_names`, which re-mints each reached dependency's
compiled data — each owner once — into that table; from then on every id
the compile sees is its own. The stage that runs before any compile table
exists — `ImportResolver::resolve`, called by `Compile::compile` before
`Compile::over` — matches an import leaf's source spelling against a
dependency's export rows and records keys, never a name id. The Linker
re-mints every `Name` it lays into one link-local table, so the program's
names are program-unique per spelling and the well-known ids survive.

## Stages

The order below is the whole schedule (`pkg/pipeline.rs`'s
`Compile::schedule`); no stage calls another, and the package's
diagnostics are one list that stops the schedule.

| stage | crate | in → out | notes |
|---|---|---|---|
| lex + parse | `rut-ast` | source → `Doc` per module file + diags | one flat arena per file, no recursion |
| collect the graph | `rut-compiler/graph` | manifests → `ProgramGraph` | collect once, gate every package, hand each compile its `CompiledDeps`, compile in topological order |
| `ImportResolver::resolve` (in `Compile::compile`) | `rut-compiler/pkg` | package trees + `CompiledDeps` → `ImportIndex` | package-owned; runs before `Compile::over`; reports I1–I3 |
| `Compile::over` | `Compile` | `Reached` → the actor's tables | the actor's one constructor: copies the package's name table (N2), re-mints reached owners (N5), makes `Types` |
| `Compile::lay_hosts` | `Compile` | `Linkage::Host` declarations → `HostRows` | `HostKey` + `BodyCode::Host` rows; an async row is one row whose ret is `Future<T>` |
| `Compile::bind_deps` / `Compile::check_bound` | `Compile` | compiled-data surfaces → `Bound` | binds imported declarations by key; checks every import leaf |
| `Compile::declare_all` | `Compile` | package files → `DeclEntry` rows in `Build` | names bind in `PkgScope`; declared types, fields, interfaces, const rows |
| `Compile::typecheck_own` | `Compile` | every own body root → typed IR in `Build` | walks every root in order with continue-on-failure |
| `Compile::typecheck_templates` | `Compile` | exported generics, public generic methods, initializers, reachable generics | records the template closure; emits nothing |
| `Compile::lower_bodies` (published) | `Compile` | published bodies → `Build` body entries | specializations are lowered where they are asked |
| `Compile::build_vtables` | `Compile` | dispatch pairs → vtable fills | idempotent by key |
| `Compile::disposal_impls` | `Compile` | disposal bodies | fills disposal rows |
| `build.record_offers` | `Compile` | `offer function` rows → offer table | |
| `Compile::mint_rows` | `Compile` | surfaces → `Compile.surfaces` | the snapshot seam |
| `Compile::lower_bodies` (private) | `Compile` | private bodies → `Build` body entries | |
| `Compile::enumerate_closed_unions` | `Compile` | closed-union instantiations → specializations | runs before the last fill pass |
| `Compile::build_vtables` | `Compile` | settled dispatch tables | fills pairs added by private bodies and closed unions |
| `Compile::specialize` | `Compile` | `(Template, type_args)` → `LocalBody` | asked at the call/member sites |
| `Compile::snapshot` | `Compile` | package state → `PkgCompiledData` | the compile's one read-half door |
| `Linker::link` | `rut-compiler/link` | compiled data graph → `Program` | assigns final ids, maps `HostKey → HostBindingId`, emits `Func::Rut`/`Func::Host`, checks L1–L4, finishes |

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
  `C(..)` refuses (see [Structs and records](structs.md)).
- `is_same_type<T, U>()` resolves its type operands to the type
  table's identity rows and folds at the call; an unknown spelling is
  the one diagnostic (see [Reified types and layout](reified-types.md)).
  `__builtin_typeof T` — the raw-id word under the fold — is
  spellable only inside the engine package (`builtin`).
- `host` surface references resolve against the declaration
  surfaces of the packages the module imports, binding each call to the
  row's declaration key (`CallTarget::Host`).

## Typecheck

Bidirectional inference: expected types flow down, literal types flow up.
Every expression node is decorated with a type key (an index into the
compile's local table during compilation; the Linker renumbers it).
Generic calls get their instantiation inferred or take it explicitly
(`downcast<Point>(o)`).

Laws enforced here:

- **The `==` law** — primitives and `str` compare by value; every other
  type — records and tuples included — compares by cell identity;
  `?T == ?T` compares as `T | nil` (one `OptCmp` per layer) and
  `p == nil` / `p != nil` compare against the null slot, while a MIXED
  nullable/plain compare is the demand-`!` error (spell `p! == t`).
- **The type-question folds** — an `is_same_type<T, U>()` call with
  both arguments concrete folds to a constant (the same answer the
  runtime compare would give); and when BOTH sides of an
  `==`/`!=` are `__builtin_typeof` spellings, the comparison folds
  the same way: the if lowerings prune the dead arm, which then
  neither compiles nor typechecks — the closed-union generic's
  per-member dispatch (a `T requires A | B` body asking
  `is_same_type<T, A>()` inside each of its members). A literal-true
  condition keeps the both-arms compile (the arms-agree diagnostic
  stays).
- **Union bounds** — a generic parameter's `requires T1 | T2` bound is
  checked at every site that completes the substitution
  ([Type aliases and union bounds](type-aliases.md)).
- **Interface bounds** — a `T requires I` bound admits exactly the
  types whose head names `I`: the declaration is read once, when `T` is
  chosen (at a generic call's instantiation and at a bound-interface
  value's crossing). A type without the clause is refused there —
  "`X` does not implement `I`"
  ([Interfaces and dispatch](interfaces.md)).
- **The const law** — a module constant has one type and one value,
  fixed when declarations are laid: the annotation when present, else
  the literal decides (integer literals default to `i32`, floats to
  `f64`; a suffix keeps its type; a negated float flips the sign and an
  `f32`-typed value narrows once). Every own and foreign use reads that
  one row. A constant crosses packages iff its type is `f64` and its
  value is a float; every other kind is refused at the import leaf or
  the namespace walk.
- **The crossing rule** — an `offer function`'s published signature may only use
  types that cross the host boundary: primitives, `str`, `bytes`,
  `opaque`, `?T` over a crossing type (nil-flattened), and tuples of
  crossing types. A violation is a compile error, so a bad surface never
  reaches the embedder at load time ([The host boundary](../core-concepts/host-boundary.md)).

There is no orphan rule to enforce — nothing registers. Conformance is
proved once at the type's `implement` clause; every boundary and generic
bound reads that declaration, never a program-wide search.

## Templates and specialization

Generic functions and methods never reach the `Program` as generic code.
A generic body is checked once, in its owner, when the package's
`Compile::typecheck_templates` stage builds the **template closure**: every
exported generic function, every public bodied method of a generic struct
(or generic method), every struct field initializer (a body of its
struct), and every generic declaration reachable from an own body's
typed IR or from a declared fill, transitively. Each template records its
resolved `decl`, `name`, `params: Vec<GenericParamKey>`, and `TypedIr`.
The check binds parameters to their placeholder rows and emits nothing —
no rows, no stubs.

A **specialization** is lowered where it is asked
(`Compile::specialize`): substitute `params` with the concrete
`type_args`, place every key in the owner's compile tables, lower the
typed IR, and answer a `LocalBody`. Its name is `<decl><args>` (for
example `first<i64, str>`); a nested lambda or async block keeps its own
node's `lambda@{idx}` / `async@{idx}` spelling. The `specializations`
list memoizes `(decl, type_args)`; a same-key recursive call returns the
reserved `LocalBody` while it is in progress, and a different-args
recursion on the active declaration is refused by name as an
instantiation cycle. One body ships per `BodyKey` program-wide: the
Linker keeps the earliest owner's copy and every consumer's call
renumbers to it.

Field initializers follow the same law: a literal that omits a field with
a declared initializer calls the initializer body specialized for the
struct's `type_args`; a lambda inside that initializer keys its own node
(with the same `type_args`), so the initializer body and its lambda are
two bodies.

`is_same_type<T, U>()` folds to a constant from the type table at this
point — it never executes at runtime. Closed-union exported generics
enumerate their parameter-closed instantiations in
`Compile::enumerate_closed_unions` before the final vtable fill, so an
implementor specialization receives its vtable fill from the last
`Compile::build_vtables` pass.

Labels are derived, not stored: the one label law
(`keyed/label.rs::label`) renders a `TypeKey` from its declaration names,
generic parameter names, boot labels and the stored labels of
`CaptureCell`/`Derived` rows. `Types::name` does not exist; the
compile-side context (`CompileLabels`) and the Linker-side context
(`GraphLabels`) are the only providers.

## Host rows and intrinsics

There are two source linkages and **one host-row model**:

- **`Linkage::Host`** (`host function` / `host async function`) is owned
  by `Compile::lay_hosts`. Every row gets a `HostRowRecord` and a
  `BodyCode::Host(HostBodyCode { host_key, params, ret })` under
  `BodyKey::Node { node: decl, type_args: [] }`. `HostKey::for_decl`
  keeps the declaring module row for an ordinary package and forces
  `ModuleId(0)` only for the marked engine prelude (`Pkg.engine_builtin`,
  never a package merely named `builtin`). A host async row is one row
  whose ret shape/key is `Future<T>` — async is a type fact, not a
  family: no async flag, no suffix expansion, no extra rows. A generic
  host row prepends one `Op::Const { TypeId }` per type parameter ahead
  of its value arguments.
- **`Linkage::Intrinsic`** is owned by the intrinsic lane.
  Compiler-lowered inline/launcher rows (`panic`, the codec family, the
  seven launcher rows) lower through `NativeTable` shapes to
  `CallTarget::Intrinsic`/`Op::CallNat`/inline ops and mint no host row.
  Host-backed intrinsic rows — free `reflect_*` declarations and
  `StackTrace`/`Weak` members — are **ordinary host rows** too: the
  first lowering reference synthesizes a `BodyCode::Host` under the
  declaration/member `BodyKey::Node` with `HostKey::builtin(&spec, leaf)`
  (`(builtin Spec, ModuleId(0), leaf)`), where the leaf is the
  declaration spelling (`reflect_type_name`) for a free row and the
  `NativeEntry.host` flat VM name (`capture_stacktrace`, `trace_len`,
  `weak_new`, …) for a member. There is no `BodyKey::EngineNative` and
  no intrinsic-only host target/registry. `NativeTable` remains the
  lowering shape/class table and the flat builtin leaf source, never a
  registration string. There is no declaration-stub body pass and no
  `reflect_` prefix test.

A pure compiler `HostBindings` pass over the loaded packages assigns one
dense `HostBindingId` per distinct `HostKey` in sorted, deterministic
order — covering `Linkage::Host` rows plus host-backed intrinsic rows.
The Linker maps each host `BodyCode` through that table, remaps its
`params`/`ret` type ids, and emits `Func::Host(HostFuncCode { binding,
label, params, ret })`; `label` is display-only, rendered once from
`HostKey::display(module_path)` (`pkg:module:leaf`, `pkg:leaf` at the
root, `builtin:leaf` for the flat builtin pkg). L4 rejects an equal
`HostKey` landing twice. Every host call lowers to `Op::Call` of the
row's dense function id — no registration string, no name lookup at
boot or run. The demand side reads the same records:
`LoadedPackages::host_rows()` answers only `Linkage::Host` rows with
their structured `HostKey` and shapes; `host_locator(package,
module_path, leaf)` and `host_key_in(spec, module_path, leaf)` resolve
exact source locators against the loaded module trees (exact module
paths, doubled spellings refused); `Compilation` and `LoadedPackages`
expose the `HostKey → HostBindingId` mapping through `host_bindings()`.

## Optimization

A fixed pipeline with no flags:

1. **Folding** — constant arithmetic, the type question's folds
   (`is_same_type` calls, folded `__builtin_typeof` comparisons),
   dead branches.
2. **Inlining** — single-callee calls and small bodies (a callee op-count
   budget). Cross-module inlining is future work; binaries
   carry no cross-function inlined code.
3. **CSE / LICM** over pure operations — type-id loads, downcast checks,
   field loads on immutable records.
4. **Peephole + SROA** — the rewriters re-intern operand pools on register
   remap, so pool sharing stays consistent (see
   [Typed bytecode](typed-bytecode.md)). SROA declines a record whose
   struct carries a `[disposal]` member: the cell's death is observable (it runs
   at refcount zero), so its mint is never deleted.
5. **Pattern lowering** — downcast chains become one type-id load plus a
   jump table; `when` on enums lowers to `brtable` over the member slot.

The pipeline is honest by construction: there is no tier-2 to fall back
on, so the emitted code must be right the first time. Every gate measures
against the example programs and the benchmark corpus.

## Linker

The Linker reads compiled data only and mints every program id:

1. assign type, interface, const and body ids in a first pass, skipping
   open rows (`key.mentions_generic_param()`) — boot `Fixed` rows map to
   themselves; the `HostBindings` table already fixes every
   `HostKey → HostBindingId`;
2. lay the type rows, interface descriptors, consts and bodies in a
   second pass, mapping local ids to final ids and labels through
   `GraphLabels` and re-minting every laid `Name` into one link-local
   table (well-known ids keep theirs); a `BodyCode::Rut` becomes
   `Func::Rut`, a `BodyCode::Host` becomes `Func::Host` with the mapped
   binding id and `HostKey::display` label;
3. compute the final interface slot table in topological iface order and
   map each package's local slot offsets into it;
4. renumber each kept body's types and `Ref::Fn`/`Ref::Slot`/`Ref::Const`
   operands;
5. assemble the `Program` with mapped `DispatchRows` (default `None`
   rows for all final types), run the L1–L4 checks (missing body, missing
   vtable fill, host constraints, duplicate `HostKey`), prove
   `Program::unsettled_ref()` answers `None` (host `params`/`ret` type
   sites included), and call `Program::finish`.

## Async lowering

An async body compiles as an ordinary function. The async surface is
two ops — `MakeFuture` (a cold future over a body and its captured
arguments, minted in the body that spells the async block — a spelled
`async { }` or an `async function`'s desugared body) and `Await` (ONE
op: a settled future writes its answer into `dst`, otherwise the running
task parks on the future's listener list) — plus the seven launcher
natives (`launch`, `abort`, `sleep`, `race2`, `race_all`, `completer`,
`resolve`) lowered to `Op::CallNat` over `builtin`'s seven
package-private launcher rows.
The full protocol lives in
[Async and await](async.md) and [launched futures](launched-futures.md).

## Determinism

Same source + same dependency versions + same compiler version ⇒ the
identical `Program` value, on any machine, any day. Every stage's
ordering is fixed, and the graph compiles dependencies in a fixed
post-order before the Linker lays the program. This is what makes packed
source zips pin-stable and trace restoration by recompilation possible
([Diagnostics, traces, and symbolication](diagnostics.md)).
