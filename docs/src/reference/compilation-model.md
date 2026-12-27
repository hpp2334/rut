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
check:       resolve + typecheck; every import resolves against the offered world
package:     each package resolves its own imports from its trees and its
             dependencies' compiled data, then compiles alone to one
             PkgCompiledData (declarations, keyed types, templates,
             bodies, dispatch)
templates:   a generic body is checked once in its owner as a template;
             each specialization is lowered where a call site asks for it
link:        the Linker mints the program ids and lays the one Program;
             Program::finish completes the machine's tables
run:         boot the VM and drive the offer function
```

| stage | what happens | more |
|---|---|---|
| compile | the closure's sources become one package graph; every package is collected and gated once | [The frontend](frontend.md) |
| check | resolve + typecheck every package; an import leaf, member, or type that does not bind is a compile diagnostic | [The compiler pipeline](compiler.md) |
| package | one package compile owns its import resolution (`ImportResolver::resolve`), inputs, names, local type table, typed IR and emit handle; it reads its own trees and dependency compiled data only and answers `PkgCompiledData` | [The compiler pipeline](compiler.md) |
| templates | exported generics, public generic methods, field initializers and reachable generics are checked once as templates; a specialization is lowered on demand with the owner's data | [The compiler pipeline](compiler.md) |
| link | `Linker::link` assigns final ids, mints the program's name ids, maps local ids and slots, deduplicates body keys, maps dispatch rows and calls `Program::finish` | [The compiler pipeline](compiler.md) |
| run | mount, install host rows, boot, drive | [Loading and the embed loop](loading.md) |

The stages are the model's wiring, not the API's surface: a consumer
composes intent-level verbs — a directory is packed to bytes in memory,
a source zip is read as bytes, and both end at `Bundle::parse`; then
`Session::builder().bundle(..).compile()` runs the compile
chain ([Embedding and native modules](embedding.md)).

**Compilation is manifest-driven.** The graph compiles the root and the
closure of every manifest-declared dependency — every `deps` row (and the
root's `dev-deps`) is an edge whether or not an import names it. A declared
dependency nobody imports still compiles: its exported bodies, offers and
declared host rows ship, and its diagnostics surface. A package mounted into
the world but declared by no manifest row in the closure compiles nothing
and contributes no body to the program.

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

## Keys, templates, and the Linker

Inside one package a row is referenced by a **local id** (`LocalTy`,
`LocalIface`, `LocalBody`, `LocalConst`, `LocalSlot`) and identified by
a **key** (`NodeKey`, `TypeKey`, `IfaceKey`, `BodyKey`, `ConstValue`).
The package's `PkgCompiledData` is the complete crossing surface:
surfaces, declarations, keyed type rows, interfaces, bodies, constants,
templates, specializations, dispatch rows and host rows. A key appears
once per table, so two import paths to one declaration produce one row
and one body.

The owner compiles once. Its `Compile::typecheck_templates` stage checks every
exported generic, public generic method and field initializer once
against `#<param>` placeholder rows and records the template closure as
typed IR; it emits nothing. When a call site meets an instantiation,
`Compile::specialize` substitutes the template's parameters, lowers the
body in the owner's data and memoizes the result under
`(declaration, type_args)`. A same-key recursive call returns the
reserved body; a different-args recursion is an instantiation cycle
diagnostic labelled with the template owner. One body per key ships
program-wide: the Linker keeps the earliest copy and renumbers every
consumer to it. Specialization bodies are named `<decl><args>` (for
example `first<i64, str>`).

A shape nobody instantiates compiles nowhere. That laziness is what
keeps a consumer's one-off `JsonArr<Todo>` out of every other consumer's
program.

## The exports a consumer compiles against

A dependency's exports — export surfaces, declarations, type rows,
interface descriptors and bodies — are carried in that dependency's
`PkgCompiledData`. A consumer's own compile resolves its import leaves
(`ImportResolver::resolve`) and validates member sets and types at
compile time against that compiled data; a missing member is a compile
diagnostic, never a load surprise. There are no separately
published exports to drift from what compiles: the source is the truth,
and a source zip carries it.

## Where to read more

- [The compiler pipeline](compiler.md) — the compile stage, stage by
  stage.
- [Source packages and the source zip](source-zip.md) — the one
  artifact: layout, identities, the store, the CDN lane.
- [Loading and the embed loop](loading.md) — the consume tail: offer,
  boot.
