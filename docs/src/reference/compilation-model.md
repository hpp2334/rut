# The compilation model

rut compiles deterministically: a declared closure is a pure input, and
whole-program compilation is the **deterministic reference** — the same
closure in ⇒ the identical `Program` value out, on any machine, any day.

**There is one compile, and it consumes source.** A package is never
shipped compiled: the closure arrives as source (a directory, or a
[source zip](source-zip.md) with every dep embedded), and the consumer's
toolchain compiles the root and every dependency in one run. There is no
object or archive publication model, no staged-versus-reference
equivalence, and no artifact wire to stay compatible with.

## The pipeline

```text
compile:     sources + manifests → one package graph (lex/parse, collect)
check:       resolve + typecheck; every use resolves against the offered world
LIR:         bodies compile (monomorphize), optimize, emit typed bytecode
generics:    a generic body is checked once in its owner; each instantiation
             is emitted beside its owner where it is met
link:        rebase + merge into one program — arithmetic only — and finishes it
run:         boot the VM and drive the offer fn
```

| stage | what happens | more |
|---|---|---|
| compile | the closure's sources become one package graph; every package is collected and gated once | [The frontend](frontend.md) |
| check | resolve + typecheck every package; a `use` head, member, or type that does not bind is a compile diagnostic | [The compiler pipeline](compiler.md) |
| LIR | bodies compile one at a time; a generic body is checked once against placeholders; the fixed optimizer runs; typed bytecode comes out | [The compiler pipeline](compiler.md) |
| generics | an instantiation a consumer meets is emitted beside its owner in the owner's name world — one row program-wide, no consumer-side materialization | [The compiler pipeline](compiler.md) |
| link | scope resolution + relocation + merge into one `Program` — arithmetic only, never type-aware, never code-generating | [Loading and the embed loop](loading.md) |
| run | mount, install host rows, boot, drive | [Loading and the embed loop](loading.md) |

The stages are the model's wiring, not the API's surface: a consumer
composes intent-level verbs — a directory is packed to bytes in memory,
a source zip is read as bytes, and both end at `Bundle::parse`; then
`Session::builder().bundle(..).compile()` runs the compile
chain ([Embedding and native modules](embedding.md)).

**Compilation is use-driven.** The graph compiles the root and its
transitive `use`s — a package mounted into the world but never named by a
`use` compiles nothing. The same law runs the other way: a dependency
whose names nobody spells is embedded in the source zip but contributes no
body to the program.

## The determinism contract

Whole-program compilation is a pure function of the declared closure:
the same `Program` value everywhere, independent of caches, mounts, or
how a consumer happens to spell its generics. Same source + same
dependency versions + same compiler version ⇒ the identical `Program`
value — value equality, not byte comparison — and the packer's own
determinism gives byte-identical zips. The compile determinism is what
makes traces restorable by recompilation ([Diagnostics, traces, and
symbolication](diagnostics.md)); the packer's determinism is what makes
published source zips cacheable and pin-stable.

## Instantiation is emitted beside its owner

Only instantiated shapes are emitted. The owner compiles once: every
exported generic body is checked once against its `#<param>` placeholder
rows in the owner, and that check emits nothing. The moment a
consumer's body meets an instantiation, the graph emits the body beside
its owner — in the owner's name world, into the unit the graph keeps
right after the owner — in the same whole-program compile. One row
program-wide per `(owner, decl, canon(args))`, owner-anchored, nothing
persisted: a linked library's `make() -> [i64]` and the consumer's own
`[i64]` are one row, and the program carries one copy of each
instantiation's code.

A shape nobody instantiates compiles nowhere. That laziness is what
keeps a consumer's one-off `JsonArr<Todo>` out of every other consumer's
program.

## The exports a consumer compiles against

A dependency's exports — exported names, signatures, types, interface
and inherent-method rows — are derived from that dependency's source as
part of the same compile. A consumer's `use` heads, member sets, and
types validate at compile time; a missing member is a compile
diagnostic, never a link or load surprise. There are no separately
published exports to drift from what compiles: the source is the truth,
and a source zip carries it.

## Where to read more

- [The compiler pipeline](compiler.md) — the compile stage, stage by
  stage.
- [Source packages and the source zip](source-zip.md) — the one
  artifact: layout, identities, the store, the CDN lane.
- [Loading and the embed loop](loading.md) — the consume tail: offer,
  link, boot.
