# Your first rut program

rut feels like TypeScript on the surface and Rust underneath the hood.
This page walks one program through the whole toolchain — running,
formatting, inspecting, and budgeting — so every later page can assume
the workflow.

## Write and run

This chapter drives everything through the temporary-run `rut` CLI —
the fastest lane for learning the language ([installation](installation.md)).
A real project embeds the engine instead and calls it from Rust
([embedding and native modules](../reference/embedding.md)); the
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
install the deps, run the directory:

```sh
mkdir -p hello/src
cat > hello/rut.jsonc <<'EOF'
// hello/rut.jsonc — the manifest IS the program's door
{
  "name": "hello",
  "deps": {
    // ink — the toolchain's logger package, served by jsDelivr at the
    // std-v26 tag; the pin lives in rut.lock, one install below
    "ink": { "url": "https://cdn.jsdelivr.net/gh/hpp2334/rut@std-v26/dist/std/ink.zip" }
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
rut install hello   # fetch ink, pin it, write hello/rut.lock
rut run hello
```

```text
install: ink — downloading https://cdn.jsdelivr.net/gh/hpp2334/rut@std-v26/dist/std/ink.zip
install: ink — downloaded (2883 bytes)
install: 1 url deps resolved — 1 downloaded, 0 cache hits (2883 bytes total)
rut.lock written: 1 rows (1 added, 0 changed, 0 dropped)
hello, rut!
```

The run works from ANY directory — nothing about it assumes a clone of
the toolchain's repo. The url row names the package on jsDelivr;
`rut install` fetched it once into the **global dep store** and pinned
its sha256 in `hello/rut.lock` — the lock rides beside the manifest,
committed, and every load verifies the fetched bytes against it (an
unpinned url refuses at the door: `run `rut install``). The store is
content-addressed under `$RUT_HOME` (`~/.rut` by default), one
`deps/<name>@<sha256[:16]>/` dir per pinned dep, shared by every
project — no dep cache lands beside the project: the run mounts the
store's extracted trees directly, and `hello/` stays exactly the three
files the scaffold wrote ([loading](../reference/loading.md)). Every
later run is a pure store hit, and `rut install hello --locked`
re-verifies the lock without writing, re-warming the store on a miss
(the CI lane).

Three things to notice:

- **One directory with a `rut.jsonc` is one program.** The manifest is
  the runnable unit — `rut run <dir>` (or a packed artifact) is the
  only run lane. Inside the package, one file is one module; cross-file
  code is reached through import edges (see the
  [modules tutorial](../tutorial/modules.md)).
- **`import { Logger } from "ink";`** pulls `Logger` out of the `ink` package —
  and the manifest's `deps` row is what mounts it: an import edge says
  *which* names the program wants, the manifest says *where* the package
  lives ([project structure](../reference/project-structure.md)).
- **`Logger::new("hello")`** constructs the logger through the struct's
  `new` struct method ([structs](../reference/structs.md)).
- **`f"hello, {name}!"`** is a format literal: `{expr}` interpolates any
  expression, rendered through the value's display contract.

`offer function main()` is the offer function the CLI calls.

Typing the directory by hand is the lesson — the manifest IS the
program's door, and now you have written one. For the next directory,
the CLI scaffolds it in one step: `rut new <dir>` writes exactly those
three files — the manifest with the derived name (and, unlike the
walkthrough above, the seven repo packages as url deps), the
matching `rut.lock` (the packages' pins), and the same `src/index.rut`.
`rut install <dir>` fills the store once (run never downloads —
[the rut CLI](../reference/cli.md)), then `rut run <dir>` runs it:

```sh
rut new hello      # hello/rut.jsonc (the seven packages) + hello/rut.lock + hello/src/index.rut
rut install hello  # fetch the packages into the global dep store (with progress)
rut run hello
```

## Values, briefly

Extend the file — rut infers, and every type is known at compile time:

```rut
import { Logger } from "ink";

offer function main() {
    let log = Logger::new("hello");
    let n = 10;            // i32 — the integer default
    let scale = 1.5;       // f32 — the float default
    let big: u64 = 10;     // u64 via annotation — fits the default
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

The formatter is the style — there is no configuration:

```sh
rut fmt hello/src/index.rut         # rewrite in place
rut fmt hello/src/index.rut --check # verify only (note: --check goes AFTER the path)
rut fmt .                     # walk a directory tree, every *.rut file
```

`--check` prints `unformatted: <file>` and exits `1` when a file needs
changes, which makes it a clean CI gate. A file that does not parse is
refused loudly rather than half-formatted.

## Inspect

`dump` compiles a single module and prints its structures — useful when
a snippet behaves differently than you expect:

```sh
rut dump hello/src/index.rut
```

`dump` runs the lone module through the frontend *without* mounting the
packages, so it is the tool for surface questions ("what does this lower
to?") rather than whole-program runs. The playground's **AST** and
**IR** panes show the same two views live — see
[the playground](playground.md).

## Budget it

Every `rut run` is uncapped by default — fuel is opt-in via `--fuel N`:

```sh
rut run hello --fuel 1000
```

A program that exhausts its fuel halts with a diagnostic naming the
budget — the same contract the VM enforces for embedded hosts, along
with heap ceilings and depth limits
([resource limits](../reference/resource-limits.md)).

## Where next

- The [tutorial](../tutorial/values-and-variables.md) teaches the
  language hands-on, one concept per chapter.
- The [examples](../examples/index.md) are six complete projects you
  can run today.
- [Core concepts](../core-concepts/design-goals.md) explains *why* the
  language is shaped the way it is.
