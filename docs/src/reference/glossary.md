# Glossary

The book's vocabulary for the [compilation model](compilation-model.md).
Where a standard toolchain word's intuition is ~90% right, rut uses the
community's word and documents only the delta — there are exactly two.

## The vocabulary

| term | meaning |
|---|---|
| deterministic reference mode | whole-program compilation over a declared closure — byte-identical everywhere; the contract the compiler holds, not a fallback ([The compilation model](compilation-model.md)) |
| source package | a package directory: `rut.jsonc` + the `src/` module tree; the unit that mounts and compiles ([Project structure and rut.jsonc](project-structure.md)) |
| source zip | the one package artifact — a package directory packed for travel (`rut.jsonc` at the root, `src/`, every dep embedded under `deps/<name>@<fp16>/`); it compiles with the consumer's toolchain, so there is no compiled artifact and no wire version ([Source packages and the source zip](source-zip.md)) |
| content identity | `name@<fp16>`: the first 16 hex chars of sha256 over a package's own rewritten manifest and its `src/**.rut` sources (path-framed, path-sorted) — the address a dep rides at under `deps/` |
| tree flavor | the content identity's one input set: the source tree. Same source ⇒ same identity; two identities of one name coexist |
| declaration surface | the `.d.rut` text a package publishes: for a host pkg it IS the package (no body); for a body package the surface is derived from source and the file documents it ([Host fns and declaration files](host-fns.md)) |
| instantiate | the consumer-side materialization of the generics the consumer spelled — source-owned: the body compiles at its declaring package from that package's source, one row program-wide |
| link | scope resolution + relocation + merge — arithmetic only, never type-aware, never code-generating |
| load | mounting a staged world into a run: the program's ids settle into the loader's numbering, host rows install, the verifier runs |
| auto-offered core | `core` (and its `core_host` host pkg) — offered to every unit automatically, like Go's runtime ([core and the swappable packages](stdlib.md)) |
| host bindings | host packages and their rows — the FFI surface ([Embedding and native modules](embedding.md)) |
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
knowing the shapes its consumers will spell, and still every shape links
to exactly one body — the body lives at the declaring package and
compiles from that package's source in the same whole-closure run
([The compilation model](compilation-model.md)). There is no standard
toolchain word for the property — the groundings are C++ template
instantiation and COMDAT folding — so rut describes it instead of
branding it: **instantiation independence, the separate-compilation
contract**.

## Delta 2 — surface validation at compile

A consumer compiles against a dependency's **surface** — exported names,
signatures, types — derived from that dependency's own source in the same
compile run (or, for a host pkg, from its `.d.rut` text). `use` heads,
member sets, and types validate at consumer compile time; a missing
member is a compile diagnostic, never a link or load surprise
([The compiler pipeline](compiler.md)).

## Internal vocabulary

Engine internals — seeds, reseeding, the graph walk, dev tables — may
appear in source comments and trace output. They are not part of the
model, and the book avoids them.
