# Modules and packages

A rut file is a module: one namespace, one visibility scope. A
directory with a `rut.jsonc` is a *package* — the unit you depend on and
share. This chapter walks up those two levels. The reference pages are
[modules and visibility](../reference/modules-and-visibility.md),
[project structure and rut.jsonc](../reference/project-structure.md),
and [dependency kinds](../reference/dependency-kinds.md).

## What lives at module scope

Module scope contains **declarations only**: `import` edges, `const`,
`function`, `struct`, `enum`, `interface`. Every statement lives
inside a function — and **loading a module executes nothing**. There is
no load-time side-effect ordering to reason about; the host loads your
module and calls one of its offer functions (`offer function main` for
a plain program).

Module-level `const` initializers must be load-time literals — `Int`
(`42`), `Float` (`1.5`, or a `-`-signed float literal such as `-1.5`),
`Str` (`"app"`, or a raw string `r"..."` — a raw string is an ordinary
`Str` literal), or `Bool` (`true`). Any other operator, call, or
collection literal is refused (``module `const` initializers must be
load-time expressions — literals only in this build``); there is no
mutable module state, and programs build their state in `main`.

```rut
import { Logger } from "ink";

struct Point { x: f32; y: f32 }

const version = 1;                       // fine: an Int literal
const app_name = "app";                  // fine: a Str literal
const banner = r"raw\ttext";             // fine: a raw string is a Str literal

function main_body() { /* statements live here */ }

offer function main() {
    let log = Logger::new("app");
    let origin = Point { x: 0, y: 0 }; // record literals live in function bodies
    let x2 = origin.x; log.info(f"{app_name} v{version} origin.x={x2}");
}
```

```text
app v1 origin.x=0
```

## Visibility

Every declaration has a visibility, and unannotated means
**file-private** — the safe default. Nothing leaves the file unless it
says `export`:

| Form | Meaning |
|---|---|
| `export function ..` | exported — importable by other files and other packages |
| `export(pkg) function ..` | visible everywhere in this package's files |
| `function ..` | file-private — the default |

The same forms apply to types, module `const`s, and the import edge
itself (`export { A } from "…"` is the re-export spelling). Struct
members take their own dial, spelled `public`: unannotated is
file-private, `public` is exported with the type, and `public(pkg)`
shares inside the package. Field visibility is what seals the record
literal: a literal is legal exactly where every field is visible. Body
methods take the same `public` dial — `public function` exports, plain
`function` stays file-private.

## `import` — naming other files and packages

`import` brings names across files. The specifier says where the names
come from:

```rut
import { Logger } from "ink";              // a dependency's barrel
import { decode_json_bytes } from "json";  // another dependency
import { Greeting } from "@/greet";        // a file of this package
import { helper } from "../util";          // relative to this file
```

An `import` is written at the **top level of the file** — never inside
a function. There is no local import: a name a function needs is bound
at the file's top level, where every other name of the file binds. An
`import` inside a body is an error that says so:

```text
`import` is a top-level declaration — imports and re-exports live at the top of a file, not inside a body
```

The name prelude — the primitives and their members (the
`str`/`bytes` member contracts), the array grammar `[T]`, `opaque` —
is **ambient**: no import needed. Everything a program *calls* —
`panic`, the codec functions
(`encode_utf8`/`decode_utf8`/`decode_utf8_lossy`),
`StackTrace` with its `StackTrace::capture()` entry, the constant
`NAN` — plus every opt-in surface (the disposal context
`DisposalContext`, the engine's `Future<T>`, the weak reference `Weak`) —
resolves only through an edge from `"builtin"`, like any package name.
Package names from your manifest are imported the same way; an unused
import name is a lint, not an error, while a name the target doesn't
export is rejected at the edge's line itself —
`` `ink` has no `Nope` — unknown import ``.

Within one file, everything is visible — including declarations
later in the file. Order never matters.

## Packages: `rut.jsonc`

A package is a directory with a manifest; the package's files live
under its `src/` shell, and the root file `src/index.rut` is the
**barrel** — the surface other packages import. The small but complete
case — one library package and one app:

```text
greet/
├── pkg/
│   ├── rut.jsonc
│   └── src/
│       └── index.rut        # the library's barrel
└── app/
    ├── rut.jsonc
    └── src/
        └── index.rut        # the app's barrel
```

```jsonc
// greet/pkg/rut.jsonc
{
  "name": "greet"
  // no third-party deps: `[T]` and `map<K, V>` are boot primitives
}
```

```rut
// greet/pkg/src/index.rut

export struct Greeting {
    to: str;
    lines: [str];


    public function new(to: str) -> Self {
        return Self { to: to, lines: [] };
    }

    public function add(self, line: str) {
        self.lines.push(line);
    }

    public function render(self) -> str {
        let to2 = self.to; let out = f"dear {to2},";
        for (let line of self.lines) {
            out = f"{out} {line}";
        }
        return out;
    }
}


function shout(msg: str) -> str {   // file-private: no `export`, never importable
    return f"{msg}!";
}
```

The app names its dependencies in `deps`, by url or path. One table
carries two laws: **mounting** is transitive — each package pulls its
own dependencies along — while **nameability** is declaration-scoped:
the app may import exactly the names its own manifest declares.
`sse`'s manifest names `http`, so an app that mounts
`sse` has `http` mounted too — but only `sse` declared
it, so only `sse`'s sources may import it; an app-level
`import { HttpClient } from "http"` is refused, naming the fix (add
the row to *your* `rut.jsonc` `deps`):

```jsonc
// greet/app/rut.jsonc
{
  "name": "app",
  "registry": "https://registry.example",

  "deps": {
    // your own package: a sibling directory
    "greet": { "path": "../pkg" },
    // the toolchain's ink package, from the package registry — the pin
    // lives in this app's rut.lock
    "ink": { "version": "0.2.0" }
  }
}
```

```rut
// greet/app/src/index.rut
import { Greeting } from "greet";
import { Logger } from "ink";

offer function main() {
    let log = Logger::new("app");
    let g = Greeting::new("rut");
    g.add("hello");
    g.add("from a package");
    log.info(g.render());
}
```

Run the app from its directory — `rut install` fetches the url deps
and writes the app's `rut.lock` (the pin ledger every load verifies
against; it pins the whole closure, including the url row `../pkg`
declares), then `rut run .`:

```sh
rut install .
rut run .
```

```text
install: 2 url deps resolved — 2 downloaded, 0 cache hits (8476 bytes total)
rut.lock written: 2 rows (2 added, 0 changed, 0 dropped)
dear rut, hello from a package
```

Resolution walks `deps` recursively (a dep's own `deps` mount with it)
over one package graph: a path dependency cycle refuses with `path
dependency cycle: ...`, and a plain-path dep whose name is already
claimed by a different package refuses with `package name conflict: ...`;
content-addressed identity dirs and url/registry rows coexist by
identity. The walk decides what is **mounted**; what a source may
**name** is its own manifest's business: `deps` ∪ `builtin` (plus
`dev-deps` at the program root). A name that is mounted but undeclared —
riding along on someone else's row — refuses with a dedicated diagnostic
naming the mount edge and the row to add
([dependency kinds](../reference/dependency-kinds.md)).

## One package, several files

A package's body can be split across files. **A file joins the package
when an import edge names it** — there is no module declaration to
write, no file to register. The root file is `src/index.rut` under the
manifest, and each edge from it (or from any file it reaches) pulls one
more file in:

```text
app/
├── rut.jsonc            # { "name": "app" } — no entry keys
└── src/
    ├── index.rut          # the barrel: re-exports the pieces
    ├── domain/index.rut   # the pure scans
    ├── world/index.rut    # the handles bundle + boot
    └── app/index.rut      # the shell + the view
```

The barrel shapes what other packages see — re-export the pieces worth
crossing with, keep the wiring private:

```rut
// app/src/index.rut — the barrel
export * as domain from "./domain";
export * as app from "./app";         // the ABI surface
import { boot } from "./world";       // private: reachable here, exported nowhere
```

A specifier is probed as `NAME.rut` first, then `NAME/index.rut` —
either spelling names the module, both at once is a loud ambiguity.
Every file imports what it needs; bindings are per file. The leaves
gate exactly as every crossing does: a name the target doesn't declare
is refused at the edge's line, and a private one stays private —
`export` or `export(pkg)` on the declaration to widen (import is no
visibility bypass). Cross-package references go through dependency
names (`import { Greeting } from "greet"`); a file of your own package
goes through `@/`-absolute or `./`-relative specifiers.

## Dependency tables

`deps` is one of two dep tables a manifest carries:

- **`deps`** — the transitively mounted dependencies, and the
  declaration table (the nameability law above).
- **`dev-deps`** — mounted only when building/testing the package
  itself, never for a consumer; the rows are `path`-only.

There is no third table: the grammar is strict at the top level, so a
retired key (`peer-deps`) or flag (`inline`) refuses as the unknown
key it now is, naming the key. The `sse` package shows the modern
shape — its `http` dep is a plain `path` row riding
along transitively:

```jsonc
{
  "deps": {
    "http": { "path": "../../http/rut" }
  }
}
```

## `offer function` — the host-facing surface

`export` publishes a name to other *rut* packages. `offer` publishes a
function to the *embedding host*, with its signature checked against
the boundary's crossing rules at compile time:

```rut
offer function hex_enc(data: bytes) -> str { .. }
```

An embedded application drives these offer functions; `rut run` executes the
program's run designation — exactly one `offer function` runs it, several
take `--offer <name>`. See
[the host boundary](../core-concepts/host-boundary.md).

## Tooling

```sh
rut run <dir | package.zip> [--offer <function>] [--fuel N]     # compile and run in-process
rut fmt <file.rut | dir> [--check]                    # format in place
rut pack <dir> [-o out.zip]                           # one self-contained source zip
rut dump <file.rut>                                   # dump module info
```

A package directory is also the unit you ship: `rut pack` writes one
deterministic source zip (`rut.jsonc` + `src/` + the whole dependency
closure under `deps/`), and `rut run` accepts either the directory or
that `.zip`, compiling the sources in-process. The one-artifact rules
are on [the source zip](../reference/source-zip.md).

## Put it together

The `greet` project above is complete as shown — two directories, two
manifests, two sources. Copy the trees into files and `rut run .` from
`greet/app` to see:

```text
dear rut, hello from a package
```

Next: [async: futures and await](async.md).
