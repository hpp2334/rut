# Glossary

The book's vocabulary for the [compilation model](compilation-model.md).
Where a standard toolchain word's intuition is ~90% right, rut uses the
community's word and documents only the delta — there are exactly two.

## The vocabulary

| term | meaning |
|---|---|
| deterministic reference mode | whole-program compilation over a declared closure — byte-identical everywhere; the contract every other lane is measured against, not a fallback ([The compilation model](compilation-model.md)) |
| source zip | the publication unit — a package directory packed for travel (`rut.jsonc` at the root, `src/`, every dep embedded under `deps/<name>@<fp16>/`); it compiles with the consumer's toolchain, so it never goes stale the way compiled IR would — the book's publication lane ([Source packages and the source zip](source-zip.md)) |
| generic check | each exported generic body compiled once in its owner against `#<param>` placeholder rows; diagnostics stay with the owner and nothing is emitted from the check |
| instantiation | a generic declaration with concrete arguments: its body is emitted beside its owner where a consumer meets it, in the owner's name world — one row program-wide, owner-anchored |
| link | scope resolution + relocation + merge — arithmetic only, never type-aware, never code-generating |
| load + relocate | mounting a decoded program into a run: its ids rebase onto the loader's own numbering (dynamic relocation, PIE-style) |
| pre-instantiated bodies | the owner's own instantiation rows: an instantiation the owner met first is its row, and a later asker is answered that row |
| auto-mounted builtin | `builtin` — the engine surface's `intrinsic` declarations, mounted into every unit automatically, like Go's runtime ([builtin and the swappable packages](stdlib.md)) |
| host bindings | a package's host rows and the Rust bodies bound to them — the FFI surface ([Embedding and native modules](embedding.md)) |
| record | rut's one user-defined data shape — a `struct`; field visibility decides whether a literal is legal at a site ([Structs and records](structs.md)) |
| compilation session | the run chain's internal compile state (`.build()` freezes it inside `Session::builder()`) — an implementation detail, never user-facing vocabulary |

Already community-standard, unchanged: **pkg**, **manifest**,
**`[deps]`**, **`rut.lock`**, **install**, **fetch**,
**url + sha256 pins**, **pack** ([Dependency kinds](dependency-kinds.md),
[The rut CLI](cli.md)).

## Delta 1 — instantiation independence

The contract in plain words: the same generic substitution, spelled by
any consumer, in any run, against any mount of the owner, yields
the same body — one row program-wide, identity by owner. Consumer
spelling picks shapes; it never changes bodies.

This is separate compilation for generics: a package publishes without
knowing the shapes its consumers will spell, and still every shape
links to exactly one body — the owner's row when the owner's own compile
met it first, otherwise the body emitted beside its owner where the
consumer met it, in the same whole-program compile ([the compiler
pipeline](compiler.md)). There is no
standard
toolchain word for the property — the groundings are C++ template
instantiation and COMDAT folding — so rut describes it instead of
branding it: **instantiation independence, the separate-compilation
contract**.

## Delta 2 — export validation at compile

A consumer compiles against a dependency mounted as SOURCE: the
consumer's **compile** stage reads the dependency's **exports** —
exported
names, signatures, types — the way rustc reads a dependency's metadata.
`use` heads, member sets, and types validate at consumer compile time;
a missing member is a compile diagnostic, never a link or load surprise
([The compiler pipeline](compiler.md)).

## Internal vocabulary

Engine internals — the graph walk, dev tables — may appear in source
comments and trace output. They are not part of the model, and the book
avoids them.
