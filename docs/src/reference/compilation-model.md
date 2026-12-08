# The compilation model

rut compiles deterministically: a declared closure is a pure input, and
whole-program compilation is the **deterministic reference** — the same
closure in ⇒ the byte-identical program out, on any machine, any day.

**There is one compile, and it consumes source.** A package is never
shipped compiled: the closure arrives as source (a directory, or a
[source zip](source-zip.md) with every dep embedded), and the consumer's
toolchain compiles the root and every dependency in one run. There is no
object or archive publication model, no staged-versus-reference
equivalence, and no artifact wire to stay compatible with.

## The pipeline

```text
compile:     sources + manifests → one unit graph (lex/parse)
check:       resolve + typecheck; every use resolves against the offered world
LIR:         bodies compile (monomorphize), optimize, emit typed bytecode
instantiate: only consumer-spelled generic shapes materialize — at their
             declaring package, from that package's source
link:        rebase + merge into one program — arithmetic only
verify:      re-check every function before any code executes
run:         boot the VM and drive the entry point
```

| stage | what happens | more |
|---|---|---|
| compile | the closure's sources become one unit graph | [The frontend](frontend.md) |
| check | resolve + typecheck every unit; a `use` head, member, or type that does not bind is a compile diagnostic | [The compiler pipeline](compiler.md) |
| LIR | bodies compile one at a time; generic instantiations are queued and compiled; the fixed optimizer runs; typed bytecode comes out | [The compiler pipeline](compiler.md) |
| instantiate | the only consumer-side codegen: a consumer's spelling picks the concrete shape, and the body compiles where the declaration lives — one row program-wide | [The compiler pipeline](compiler.md) |
| link | scope resolution + relocation + merge into one `Program` — arithmetic only, never type-aware, never code-generating | [Loading and the embed loop](loading.md) |
| verify | the load verifier re-establishes every structural invariant before the first instruction | [Module binary and verification](module-binary.md) |
| run | mount, install host rows, boot, drive | [Loading and the embed loop](loading.md) |

The stages are the model's wiring, not the API's surface: a consumer
composes intent-level verbs — a directory is packed to bytes in memory,
a source zip is read as bytes, and both end at `Bundle::parse`; then
`Session::builder().bundle(..).entrypoint(..).compile()` runs the compile
chain ([Embedding and native modules](embedding.md)).

**Compilation is use-driven.** The graph compiles the root and its
transitive `use`s — a package mounted into the world but never named by a
`use` compiles nothing. The same law runs the other way: a dependency
whose names nobody spells is embedded in the source zip but contributes no
body to the program.

## The determinism contract

Whole-program compilation is a pure function of the declared closure:
byte-identical everywhere, independent of caches, mounts, or how a
consumer happens to spell its generics. Same source + same dependency
versions + same compiler version ⇒ byte-identical output, and the packer's
own determinism gives byte-identical zips. The compile determinism is what
makes traces restorable by recompilation ([Diagnostics, traces, and
symbolication](diagnostics.md)); the packer's determinism is what makes
published source zips cacheable and pin-stable. The module binary's own
serialization is the same law one level down
([Module binary and verification](module-binary.md)).

## Instantiation is lazy and source-owned

Only consumer-spelled shapes materialize. The generic body lives at its
**declaring package** — its home — and the consumer's spelling lays out
the concrete shape while the body compiles from the owner's source in the
same whole-closure run. One row program-wide per shape, owner-anchored,
nothing persisted: a linked library's `make() -> [i64]` and the
consumer's own `[i64]` are one row, and the program carries one copy of
each instantiation's code.

A shape nobody spells compiles nowhere. That laziness is what keeps a
consumer's one-off `JsonArr<Todo>` out of every other consumer's program.

## The surface a consumer compiles against

A dependency's surface — exported names, signatures, types, interface and
inherent-method rows — is derived from that dependency's source as part
of the same compile. A consumer's `use` heads, member sets, and types
validate at compile time; a missing member is a compile diagnostic, never
a link or load surprise. There is no separate "published surface" to
drift from what compiles: the source is the interface, and a source zip
carries it.

## Where to read more

- [The compiler pipeline](compiler.md) — the compile stage, stage by
  stage.
- [Source packages and the source zip](source-zip.md) — the one
  artifact: layout, identities, the store, the CDN lane.
- [Module binary and verification](module-binary.md) — the in-memory
  program encoding and its verifier (not a file artifact).
- [Loading and the embed loop](loading.md) — the consume tail: offer,
  link, verify, boot.
