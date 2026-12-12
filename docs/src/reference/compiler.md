# The compiler pipeline

Compilation is AOT, in-process, and deterministic. There is no JIT and no
deoptimization: whatever the checker proves is final, and the emitted
bytecode is the whole story. The model around this stage — the
deterministic reference, instantiation, and link — is
[The compilation model](compilation-model.md).

```
source ─► lex/parse (rut-ast)                            [The frontend](frontend.md)
      ─► resolve + typecheck (rut-compiler/check)
      ─► monomorphize + compile bodies (rut-compiler/lir)
      ─► optimize (fold, inline, CSE/LICM, peephole, SROA)
      ─► FuncCode — typed register bytecode       [Typed bytecode](typed-bytecode.md)
      ─► link + flatten (rut-compiler/link)             [Loading](loading.md)
      ─► encode (rut-ir/binary)                       [Module binary](module-binary.md)
```

The unit of compilation is the module. A `.d.rut` declaration surface runs
through resolve/typecheck and stops there — it has no bodies, so it
publishes a signature surface, never code.

## Stages

| stage | crate | in → out | notes |
|---|---|---|---|
| lex + parse | `rut-ast` | source → AST + diags | flat arena, no recursion |
| collect | `rut-compiler/check/collect` | AST → types, interfaces | per-module symbol tables |
| resolve | `rut-compiler/check/resolve` | paths → symbols | imports, `Self`, visibility, use-path routing |
| typecheck | `rut-compiler/check` (`Ctx`) | expressions → `TyId`s | bidirectional inference, fused with body compilation |
| monomorphize | `rut-compiler/check/inst` | generic calls → instantiations | a work queue; HIR contains no generic code |
| compile bodies | `rut-compiler/lir` (`FnCompiler`) | instantiations → `FuncCode` | one function at a time |
| optimize | `rut-compiler/lir` (`peephole`, `sroa`, …) | `FuncCode` → `FuncCode` | fixed pipeline, no flags |
| link + flatten | `rut-compiler/link` | modules → one `Program` | type-id rebase, interface-table merge |
| encode | `rut-ir/binary` | `Program` → bytes | versioned, little-endian, hash-stable |

The middle stages are deliberately **one crate**: the checker's
monomorphization queue drives the body compiler and the body compiler
reports new instantiations back through the checking context. The fusion
keeps instantiation admission exact — every substitution-completing call
site is checked against its inline `requires` bounds as it is compiled.

## Resolve

Name resolution walks the AST and binds every path to a symbol:

- `use` imports resolve against the run's offered pkgs — exact,
  single-step: a use path resolves only if a pkg with that name was
  offered. Missing pkgs diagnose against the consumer manifest (see
  [Loading](loading.md) and [Dependency kinds](dependency-kinds.md)).
- `Self` binds inside a type's body; `pub` visibility is checked per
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
module's type table). Generic calls get their instantiation inferred or
take it explicitly (`downcast<Point>(o)`).

Laws enforced here:

- **The `==` law** — primitives and `str` compare by value; every other
  cell type compares by identity; `?T == ?T` is slot identity and
  `p == nil` / `p != nil` compare against the null slot, while a MIXED
  nullable/plain compare is the demand-`!` error (spell `p! == t`);
  struct and tuple operands are a compile error (*compare the fields
  yourself* — for a tuple, destructure the pair).
- **The type-question folds** — an `is_same_type<T, U>()` call with
  both arguments concrete folds to a constant (the same answer the
  linked runtime compare would give); and when BOTH sides of an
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
- **The crossing rule** — an `entry fn`'s published signature may only use
  types that cross the host boundary: primitives, `str`, `bytes`,
  `opaque`, `?T` over a crossing type (nil-flattened), and tuples of
  crossing types. A violation is a compile error, so a bad surface never
  reaches the embedder at load time ([The host boundary](../core-concepts/host-boundary.md)).

There is no orphan rule to enforce — nothing registers. Conformance is
proved once at the type's `impl` clause; every boundary and generic
bound reads that declaration, never a program-wide search.

## Monomorphization

Generic functions never reach a binary. The checker's instantiation queue
compiles one concrete copy per substitution; the queue closes because
instantiating a body can enqueue more. Instantiation names (`[i32]`,
`JsonArr<f32>`) are synthesized into the shared interner, and
`is_same_type<T, U>()` folds to a constant from the type table at
this point — it never executes at runtime.

The same law fixes WHERE an instantiation compiles: where the body
lives. `[i64]` is one type program-wide, and a generic declaration's
owner is its home package — consumers request instantiations: a
consumer's spelling lays out the concrete shape and routes the bodies to
the declaring package's compile, so a linked library's
`make() -> [i64]` and the consumer's own `[i64]` are one row, and
the binary ships one copy of each instantiation's code.

There is no splice lane and no `inline` flag left: **every module
links**. A struct's methods cross on the surface's inherent rows (the
ordinary call boundary — the `ink`-pattern packages over host rows
compile like any other), and a generic export links owner-anchored,
the way the section above describes. The swappable std packages
(`ink`, `flow`, `json`, `strbuild`, `futures`, `http`,
`sse`) are ordinary linked packages. See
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
- **The window tier** parallels interface widening:
  a concrete `[T]` has the fixed-length `?[T]` window tier above it.
  The element type is part of the type's identity; a window is never
  boxed or erased beyond its `?` box.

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
   budget). Cross-module inlining after linking is future work; binaries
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

`async fn` compiles to a state machine: each `await` is a checkpoint
state in the hidden frame, resume dispatch is the existing jump-table op,
locals become frame fields, and suspension is a plain return. The op set
grows zero rows for this — the driven half is an ordinary call through
the frame sealed in the closed `Future` struct's `opaque` field (the
engine ABI). The full protocol lives in
[Async and await](async.md) and [launched futures](launched-futures.md).

## Determinism

Same source + same dependency versions + same compiler version ⇒
byte-identical output. Serialization is ordered and little-endian
everywhere, and the graph compiles dependencies in a fixed post-order
before flattening. This is what makes compiled programs
content-addressable, packed source zips pin-stable, and trace
restoration by recompilation possible
([Diagnostics, traces, and symbolication](diagnostics.md)).
