# Your first rut program

rut feels like TypeScript on the surface and Rust underneath the hood.
This page walks one program through the whole toolchain — running,
formatting, inspecting, and budgeting — so every later page can assume
the workflow.

## Write and run

This chapter drives everything through the temporary-run `rut` CLI —
the fastest lane for learning the language ([installation](installation.md),
which also lists the stable `1.100.0` toolchain, wasm targets, and
`scripts/preflight-toolchains.sh` preflight).
A real project embeds the engine instead and calls it from Rust
([embedding and host modules](../reference/embedding.md)); the
language, the types, and the workflow below are the same either way.

```rut
import { Logger } from "ink";

offer function main() {
    let log = Logger::new("hello");
    let name = "rut";
    log.info(f"hello, {name}!");
}
```

Every rut program is a **module directory**: a `rut.jsonc` naming the
package and its dependencies, plus the module tree under `src/` — the
root module `src/index.rut` — the barrel — the file the loader mounts. Create it,
then run the directory:

```sh
mkdir -p hello/src
cat > hello/rut.jsonc <<'EOF'
// hello/rut.jsonc — the manifest IS the program's door
{
  "name": "hello",
  "deps": {
    // from a checkout of this repo: the local provider-bearing package
    // (a published consumer instead uses "registry": "https://…" plus
    // "ink": { "version": "0.2.0" } rows, pinned in rut.lock)
    "ink": { "path": "../pkgs/ink/rut" }
  }
}
EOF
cat > hello/src/index.rut <<'EOF'
import { Logger } from "ink";

offer function main() {
    let log = Logger::new("hello");
    log.info(f"hello, rut!");
}
EOF
rut run hello
```

```text
hello, rut!
```

The run works from ANY directory — nothing about it assumes a clone of
the toolchain's repo once the deps are in the store (a `path` row
resolves beside the manifest; a `url`/`version` row resolves from the
global dep store, pinned by `rut.lock`). The store is
content-addressed under `$RUT_HOME` (`~/.rut` by default), one
`deps/<name>@<sha256[:16]>/` dir per pinned dep, shared by every
project — no dep cache lands beside the project. `rut install` fills
the store and writes `hello/rut.lock`; `rut install hello --locked`
re-verifies the lock without writing, re-warming the store on a miss
(the CI lane). `rut run` and `rut pack` never download
([the rut CLI](../reference/cli.md)).

Three things to notice:

- **One directory with a `rut.jsonc` is one program.** The manifest is
  the runnable unit — `rut run <dir>` (or a packed source zip) is the
  only run lane. Inside the package, one file is one module; cross-file
  code is reached through import edges (see the
  [modules tutorial](../tutorial/modules.md)).
- **`import { Logger } from "ink";`** pulls `Logger` out of the `ink` package —
  and the manifest's `deps` row is what mounts it: an import edge says
  *which* names the program wants, the manifest says *where* the package
  lives ([project structure](../reference/project-structure.md)).
- **`Logger::new("hello")`** constructs the logger through the struct's
  `new` struct method ([structs](../reference/structs.md)).
- **`f"hello, {name}!"`** is a format literal: `{expr}` interpolates one
  complete expression, rendered through the value's display contract.

`offer function main()` is the offer function the CLI calls.

Typing the directory by hand is the lesson — the manifest IS the
program's door, and now you have written one. For the next directory,
the CLI scaffolds it in one step: `rut new <dir>` writes exactly those
three files — the manifest (the derived name, `registry:
"https://registry.example"`, and the five repo packages as registry
`version: "0.2.0"` rows), the matching `rut.lock` (lock-v2 pins for the
packages), and the same `src/index.rut`. Against a live registry origin,
`rut install <dir>` fills the store once, then `rut run <dir>` runs it:

```sh
rut new hello      # hello/rut.jsonc (the five packages) + hello/rut.lock + hello/src/index.rut
rut install hello  # fetch the packages into the global dep store
rut run hello
```

## Values, briefly

Extend the file — rut infers, and every type is known at compile time:

```rut
import { Logger } from "ink";

offer function main() {
    let log = Logger::new("hello");
    let n = 10;            // int32 — the integer default
    let scale = 1.5;       // float32 — the float default
    let big: uint64 = 10;     // uint64 via annotation — fits the default
    const flags = [1, 2, 3]; // a const binding — the opt-out: `flags` itself never rebinds
    let sum = 0;           // a plain `let` — mutable by default, this one is written to
    for (let x of flags) {
        sum += x * n;
    }
    log.info(f"sum={sum} scale={scale}");
}
```

```text
sum=60 scale=1.5
```

Two of those lines pin the binding law: `const flags` opts out — the
name `flags` itself never rebinds (writes through the array still work;
`const` is shallow) — while `let sum` is mutable by default and the
loop body reassigns it freely (see
[values and variables](../tutorial/values-and-variables.md)).

The full tour — suffixes, casts, strings, `bytes`, records — is the
[values and variables](../tutorial/values-and-variables.md) tutorial,
and the exact rules live in
[literals and inference](../reference/literals-and-inference.md).

## Format

The formatter is deterministic; its only knobs are the nearest ancestor
`rut.jsonc`'s `style` block (quoted decimal strings such as
`"indent_width": "2"`, `"max_width": "40"`), with house defaults when no
manifest is present:

```sh
rut fmt hello/src/index.rut         # rewrite in place
rut fmt --check hello/src/index.rut # verify only (writes nothing)
rut fmt .                     # walk a directory tree, every *.rut file
```

`--check` prints `unformatted: <file>` and exits `1` when a file needs
changes, which makes it a clean CI gate; when everything is already
formatted it prints `fmt: N file(s) already formatted` and exits `0`. A
file that does not parse is refused loudly with diagnostics and exit `1`
(`fmt: <path> refuses — the source does not parse clean:`) rather than
half-formatted, a directory run is atomic so any refusal leaves every file
untouched, and symbolic links are refused.

Like every file in the tree, the provider-bearing packages format the same
way.

## Inspect

`dump` compiles one module and prints its structures — useful when a
snippet or package module behaves differently than you expect:

```sh
rut dump hello/src/index.rut
```

When the file lies under a package root (nearest ancestor `rut.jsonc`),
`dump` mounts that package through the same packer/Session world `run`
uses — declared path deps resolve offline, url deps ride the install-first
gate — and prints the target module's `== AST ==` section beside the
package's compiled `== WASM ==` section (the working `hello` example
above dumps with its `ink` path dep mounted). A loose file with no
ancestor manifest keeps the single-file lane: it is parsed and compiled
as the one module `main`, dependency-free files offline. `== WASM ==` is
the structured summary of the emitted guest core-wasm module (functions,
imports, exports, offers, host demands, table and static sizes), never an
instruction listing. Diagnostics render with the input path and
`line:column`; source diagnostics exit 1, read/gate errors exit 2. The
playground's **AST** and **WASM** views show the same two readbacks live
— see [the playground](playground.md).

## Budget it

Every `rut run` is uncapped by default — fuel is opt-in via `--fuel N`:

```sh
rut run hello --fuel 1000
```

Fuel is a count of **checkpoint units** (compiler-inserted ticks at
function entries and loop bodies, plus the runtime's own loops), not an
op count. A program that exhausts its fuel takes a terminal `OutOfFuel`
trap and the engine resets the session — there is no frame to
resume; a fresh run starts with a fresh budget. The CLI's heap limit is
fixed at 64 MiB. The same contract holds for embedded hosts
([resource limits](../reference/resource-limits.md)).

## Where next

- The [tutorial](../tutorial/values-and-variables.md) teaches the
  language hands-on, one concept per chapter.
- The [examples](../examples/index.md) are four complete projects you
  can run today.
- [Core concepts](../core-concepts/design-goals.md) explains *why* the
  language is shaped the way it is.
