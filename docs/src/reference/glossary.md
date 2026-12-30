# Glossary

The book's vocabulary for the [compilation model](compilation-model.md).
Where a standard toolchain word's intuition is ~90% right, rut uses the
community's word and documents only the delta — there are exactly two.

## The vocabulary

| term | meaning |
|---|---|
| deterministic reference mode | whole-program compilation over a declared closure — byte-identical everywhere; the contract every other lane is measured against, not a fallback ([The compilation model](compilation-model.md)) |
| source zip | the publication unit — a package directory packed for travel (`rut.jsonc` at the root, `src/`, every dep embedded under `deps/<name>@<fp16>/`); it compiles with the consumer's toolchain, so it never goes stale the way compiled IR would — the book's publication lane ([Source packages and the source zip](source-zip.md)) |
| template typecheck | each exported generic body, public generic method and field initializer typechecked once in its owner against `#<param>` placeholder rows; diagnostics stay with the owner and nothing is emitted from the check |
| specialization | a generic declaration with concrete arguments: its template is lowered from the owner's compiled data into the program once per instantiation where a consumer (or the owner) asks for it, and the Linker keeps one body per key program-wide |
| pre-instantiated bodies | the owner's own specialization rows: a specialization the owner lowered for its own call sites is memoized under `(declaration, type_args)`; the Linker folds equal keys to one program body |
| auto-mounted builtin | `builtin` — the engine surface's `intrinsic` declarations, mounted into every package compile automatically, like Go's runtime ([builtin and the packages](packages.md)) |
| host rows and providers | a package's host-row declarations and the manifest-declared provider artifacts — or the declaration-only in-process `rust` row — that implement them — the FFI surface ([providers](providers.md)) |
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
answers exactly one body — one row per structure and one body per
instantiation, program-wide; the first asker mints it, whether that
asker is the owner or a consumer, in the same whole-program compile
([the compiler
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
import leaves, member sets, and types validate at consumer compile time;
a missing member is a compile diagnostic, never a load surprise
([The compiler pipeline](compiler.md)).

## Internal vocabulary

Engine internals — the graph walk, dev tables — may appear in source
comments and trace output. They are not part of the model, and the book
avoids them.
