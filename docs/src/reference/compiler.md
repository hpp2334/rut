# The compiler pipeline

Compilation is AOT, in-process, and deterministic. There is no JIT and no
deoptimization: whatever the checker proves is final, and the emitted
bytecode is the whole story. The model around this stage — the
deterministic reference, instantiation, and the one program — is
[The compilation model](compilation-model.md).

```
source ─► lex/parse (rut-ast)                            [The frontend](frontend.md)
      ─► collect + gate the program graph (rut-compiler/graph)
      ─► resolve + typecheck + compile bodies (rut-compiler/pkg/{declare,resolve,state,body})
      ─► optimize (fold, inline, CSE/LICM, peephole, SROA)
      ─► FuncCode — typed register bytecode       [Typed bytecode](typed-bytecode.md)
      ─► the walk's finish — one finished Program [Loading](loading.md)
```

The unit of compilation is the package: every package compiles once, as
one ordered schedule over its name world (`PkgScope`) and its emit
handle (`Build`), borrowing the program's one type table (`Types`) and
one code sink (`ProgramBuild`) — the walk owns the table and the sink
and lends them to every compile. A package's module files share
that compile. The graph collects the program once from its `use` heads
(`ProgramGraph::collect`), gates every package's parse panel and use
heads together, then compiles the packages in topological order; the
walk's answer is the `Program`. A dependency's exports bind into each
using package; the program is finished when the walk's `finish` runs.

Every module's ordinary bodies and host rows compile in its package:
a `host function` row lays a bodyless thunk (its signature the boundary
contract, its `host` the path-qualified registration key) whose body
the embedding Rust binds at boot, and an `export` row joins the package's
exports like any other decl.

## Stages

| stage | crate | in → out | notes |
|---|---|---|---|
| lex + parse | `rut-ast` | source → `Doc` per module file + diags | one flat arena per file, no recursion |
| collect the graph | `rut-compiler/graph` | `use` heads → `ProgramGraph` | collect once, gate every package, then compile in topological order |
| declare | `rut-compiler/pkg/declare` | AST items → names, types, interfaces | fills the package's `PkgScope` and `Types` |
| resolve | `rut-compiler/pkg/resolve` | paths → symbols | imports, `Self`, visibility, use-path routing |
| typecheck + compile bodies | `rut-compiler/pkg/state` (`Types`), `pkg/body` (`FnCompiler`) | declarations → `FuncCode` | bidirectional inference fused with body compilation; one function at a time |
| generic check | `rut-compiler/pkg/generic_check` | exported generic decls → diagnostics | each body checked once against `#<param>` placeholder rows; emits nothing |
| instantiate | `rut-compiler/graph` (`Emitter`) | a consumer meeting a generic → body beside its owner | emitted once in the owner's name world, over the program's one table |
| optimize | `rut-compiler/pkg/body/opt` (`peephole`, `sroa`, …) | `FuncCode` → `FuncCode` | fixed pipeline, no flags |

The middle stages are deliberately **one crate**: the package compile
owns the name world and its emit handle, and the graph
hands it the graph capability (`Emitter`) for instantiations over the
program's one table and sink. Bodies
compile in two bands — published before the exports snapshot, private
after it — and the exported generic bodies are checked once beside
them. The fusion keeps instantiation admission exact — every
substitution-completing call site is checked against its inline
`requires` bounds as it is compiled.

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
  surfaces of the packages the module imports, with slot ids attached to
  every member reference.

## Typecheck

Bidirectional inference: expected types flow down, literal types flow up.
Every expression node is decorated with a type id (an index into the
program's type table). Generic calls get their instantiation inferred or
take it explicitly (`downcast<Point>(o)`).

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
- **The crossing rule** — an `offer function`'s published signature may only use
  types that cross the host boundary: primitives, `str`, `bytes`,
  `opaque`, `?T` over a crossing type (nil-flattened), and tuples of
  crossing types. A violation is a compile error, so a bad surface never
  reaches the embedder at load time ([The host boundary](../core-concepts/host-boundary.md)).

There is no orphan rule to enforce — nothing registers. Conformance is
proved once at the type's `implement` clause; every boundary and generic
bound reads that declaration, never a program-wide search.

## Monomorphization

Generic functions never reach the `Program` as generic code. The
checker compiles one concrete copy per substitution; instantiating a
body can ask for more, closing the queue. Instantiation labels (`[i32]`,
`JsonArr<f32>`) are rendered once at mint from the type table and ride
their rows; the id compares, the label speaks. `is_same_type<T, U>()`
folds to a constant from the type table at this point — it never
executes at runtime.

A generic body is checked once, in its owner: every exported generic
body is compiled against its `#<param>` placeholder rows in the owner's
cold compile, and that check records the package's diagnostics and
emits nothing — no window, no rows, no stubs (so a body is never
refused for an emission limit; nothing is emitted from the
check). An instantiation is emitted beside its owner, where it is met:
the moment a consumer's body meets `Pair<i64, str>::first`, the graph
emits the body once, in the owner's name world, over the program's one
table — one body per `(declaration, arguments)` program-wide. The
first asker mints the row; a later asker is answered the first's. A
dependency's
`make() -> [i64]` and the consumer's own `[i64]` are one row, and the
`Program` carries one copy of each instantiation's code. A type's
identity is its id: an id is the row's index in the program's one
table, and an anonymous structural type is one row wherever it is
spelled.

There is no splice lane and no `inline` flag left: **every module
compiles into the one program**. A struct's methods cross on the
exports' inherent rows (the
ordinary call boundary — the `ink`-pattern packages over host rows
compile like any other), and a generic export instantiates
owner-anchored, the way the section above describes. The swappable std
packages (`ink`, `flow`, `json`, `strbuild`, `futures`, `http`,
`sse`) are ordinary packages. See
[Project structure and rut.jsonc](project-structure.md).

## The type lattice

In a no-JIT VM, compile-time type knowledge is the only knowledge. The IR
tracks a per-value lattice:

```
exact concrete  >  I (interface-typed, declared I)
```

- **Exact types** compile to direct calls and known layouts.
- **Interface-typed values** (`s: Drawable`) are unsized: the payload
  lives in
  a heap cell and the slot stores the cell handle. One indirect
  itable call per multi-origin use; fields are inaccessible; no inlining
  without evidence. The cost is per-call, never per-field — and when a
  call's receiver is statically concrete (a single tracked origin, a
  monomorphic body), the call devirtualizes at body-compile time and
  the dispatch overhead is zero.
- **Erasure sits off the lattice.** The `opaque` primitive is reached only
  through the type-call `opaque(v)`, and `opaque::downcast<T>(o)` is the
  refinement:
  the successful branch re-enters the *exact* lattice position, so
  downstream code optimizes as if nothing was erased. Downcast checks are
  pure dataflow — repeated checks CSE, invariant ones hoist, and a chain
  over one cell folds to a type-id switch. What the compiler must **not**
  assume is the type inside a box at a given program point; speculative
  devirtualization through `opaque` is JIT behavior and does not exist.
The intended program shape: exact types on the hot path, interface-typed
values where polymorphism is real, `opaque` only inside heterogeneous
storage. Lints flag `downcast` in loop bodies and erasure crossing
non-storage function boundaries.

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
   runs at refcount zero), so its mint is never deleted.
5. **Pattern lowering** — downcast chains become one type-id load plus a
   jump table; `when` on enums lowers to `brtable` over the member slot.

The pipeline is honest by construction: there is no tier-2 to fall back
on, so the emitted code must be right the first time. Every gate measures
against the example programs and the benchmark corpus.

## Async lowering

An async body compiles as an ordinary function. The async surface is
four ops — `MakeFuture` (a cold future over a body and its captured
arguments; `MakeFutureI` is the interface twin), `Await` (ONE op: a
settled future writes its answer into `dst`, otherwise the running
task parks on the future's listener list), and `HostFuture` (a running
future over a host async fn's state cell) — plus the seven launcher
natives (`launch`, `abort`, `sleep`, `race2`, `race_all`, `completer`,
`resolve`) lowered to `Op::CallNat` over `builtin`'s capability-gated
`launcher` rows. The full protocol lives in
[Async and await](async.md) and [launched futures](launched-futures.md).

## Determinism

Same source + same dependency versions + same compiler version ⇒ the
identical `Program` value, on any machine, any day. Every stage's
ordering is fixed, and the graph compiles dependencies in a fixed
post-order before the walk's finish lays the program. This is what
makes packed source zips
pin-stable and trace restoration by recompilation possible
([Diagnostics, traces, and symbolication](diagnostics.md)).
