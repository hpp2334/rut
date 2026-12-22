# Modules and packages

A rut file is a module: one namespace, one visibility scope. A
directory with a `rut.jsonc` is a *package* — the unit you depend on and
share. This chapter walks up those two levels. The reference pages are
[modules and visibility](../reference/modules-and-visibility.md),
[project structure and rut.jsonc](../reference/project-structure.md),
and [dependency kinds](../reference/dependency-kinds.md).

## What lives at module scope

Module scope contains **declarations only**: `use`, `const`, `fn`,
`struct`, `enum`, `interface`. Every statement lives
inside a function — and **loading a module executes nothing**. There is
no load-time side-effect ordering to reason about; the host loads your
module and calls one of its `offer fn`s (`offer fn main` for a plain
program).

Module-level `const` initializers must be load-time literals — `42`,
`"app"`, `true`. Arithmetic, record literals, and calls to user
functions are not accepted in this build (there is no mutable module
state; programs build their state in `main`).

```rut
use ink::{ Logger };

struct Point { x: f32; y: f32 }

const version = 1;                       // fine: a literal
const app_name = "app";                  // any literal works

fn main_body() { /* statements live here */ }

offer fn main() {
    let log = Logger::new("app");
    let origin = Point { x: 0, y: 0 }; // record literals live in function bodies
    log.info(f"{app_name} v{version} origin.x={origin.x}");
}
```

```text
app v1 origin.x=0
```

## Visibility

Every declaration has a visibility, and unannotated means
**module-private** — the safe default. Nothing leaks unless it says
`pub`:

| Form | Meaning |
|---|---|
| `pub fn ..` | public — importable by any module, other packages included |
| `pub(pkg) fn ..` | visible everywhere in this package's module tree |
| `pub(super) fn ..` | visible to the parent module only |
| `fn ..` | module-private — the default |

The same forms apply to types, module `const`s, and struct members.
Struct fields take the ordinary dial too: unannotated is module-private,
`pub` is public, and `pub(pkg)` / `pub(super)` scope it. Field
visibility is what seals the record literal: a literal is legal exactly
where every field is visible. Body methods take the same `pub` dial —
`pub fn` exports, plain `fn` stays module-private.

## `use` — naming other modules

`use` imports names with Rust-like paths:

```rut
use ink::{ Logger };
use json::{ decode_json_bytes };
```

A `use` is written at the **top level of the file** — never inside a
function. There is no local import: a name a function needs is bound at
the file's top level, where every other name of the file binds. A
`use` inside a body is an error that says so:

```text
`use` is a top-level declaration — imports and re-exports live at the top of a file, not inside a body
```

The name prelude — the primitives and their members (the
`str`/`bytes` member contracts), the array grammar `[T]`, `opaque` —
is **ambient**: no `use` needed. Everything a program *calls* —
`panic`, the codec fns
(`encode_utf8`/`decode_utf8`/`decode_utf8_lossy`),
`StackTrace` with its `StackTrace::capture()` entry, the constant
`NAN` — plus every opt-in struct (the disposal context
`DisposalContext`, the future `Future<T>`, the weak reference `Weak`) —
resolves only through `use builtin::{ .. }`, like any package name.
Package names from your manifest are imported the same way; an unused
name in a `use` is a lint, not an error, while a name the target
doesn't export is rejected at the use line itself —
`` `ink` has no `Nope` — unknown import ``.

Within one module, everything is visible — including declarations
later in the file. Order never matters.

## Packages: `rut.jsonc`

A package is a directory with a manifest; the package's module tree
lives under its `src/` shell. The small but complete case —
one library package and one app:

```text
greet/
├── pkg/
│   ├── rut.jsonc
│   └── src/
│       └── mod.rut        # the package's root module
└── app/
    ├── rut.jsonc
    └── src/
        └── mod.rut        # the app's root module
```

```jsonc
// greet/pkg/rut.jsonc
{
  "name": "greet"
  // no third-party deps: `[T]` and `map<K, V>` are boot primitives
}
```

```rut
// greet/pkg/src/mod.rut

pub struct Greeting {
    to: str;
    lines: [str];


    pub fn new(to: str) -> Self {
        return Self { to: to, lines: [] };
    }

    pub fn add(self, line: str) {
        self.lines.push(line);
    }

    pub fn render(self) -> str {
        let out = f"dear {self.to},";
        for (let line of self.lines) {
            out = f"{out} {line}";
        }
        return out;
    }
}


fn shout(msg: str) -> str {   // module-private: no `pub`, never importable
    return f"{msg}!";
}
```

The app names its dependencies in `deps`, by url or path. One table
carries two laws: **mounting** is transitive — each package pulls its
own dependencies along — while **nameability** is declaration-scoped:
the app may `use` exactly the heads its own manifest names. `json`'s
manifest names `strbuild`, so an app that mounts `json` has `strbuild`
mounted too — but only `json` declared it, so only `json`'s sources may
name it; an app-level `use strbuild::` is refused, naming the fix (add
the row to *your* `rut.jsonc` `deps`):

```jsonc
// greet/app/rut.jsonc
{
  "name": "app",

  "deps": {
    // your own package: a sibling directory
    "greet": { "path": "../pkg" },
    // the toolchain's ink package, from jsDelivr — the pin lives in
    // this app's rut.lock
    "ink": { "url": "https://cdn.jsdelivr.net/gh/hpp2334/rut@std-v26/dist/std/ink.zip" }
  }
}
```

```rut
// greet/app/src/mod.rut
use greet::{ Greeting };
use ink::{ Logger };

offer fn main() {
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

Resolution walks `deps` recursively (a dep's own `deps` mount with
it), with a cycle guard and first-mount-wins. The walk decides what is
**mounted**; what a source may **name** is its own manifest's
business: `deps` ∪ `builtin` (plus `dev-deps` at the
program root). A head that is mounted but undeclared — riding along on
someone else's row — refuses with a dedicated diagnostic naming the
mount edge and the row to add
([dependency kinds](../reference/dependency-kinds.md)).

## One package, several files

A package's body can be split across files — **file modules**. The
root module is `src/mod.rut` under the manifest, and a `mod NAME;`
declaration in it mounts `NAME/mod.rut` beside it (under `src/`) as a
child module:

```text
app/
├── rut.jsonc            # { "name": "app" } — no entry keys
└── src/
    ├── mod.rut          # the root module: `mod domain; pub mod world;`
    ├── domain/mod.rut   # app's `domain` module
    ├── world/mod.rut    # app's `world` module
    └── app/mod.rut      # the `app` module
```

Each file is its own module. Cross-file references are **qualified**
(`domain::Todo`, `world::boot(..)`) — or imported: `use` is also the
intra-package import, so a file may bind another module's `pub` names
as bare names, per file:

```rut
// app/src/mod.rut — beside `mod domain;` and `mod world;`
use domain::{ Todo };
use world::{ World };
```

The leaves gate exactly as every crossing does: a name the target
doesn't declare is refused at the use line, and a private one stays
private — `pub` or `pub(pkg)` to widen (import is no visibility
bypass). A module needs its own `use` line: bindings are per file.
Visibility is per module — private to the declaring module, `pub(pkg)`
to share inside the package, `pub` to cross packages.
Cross-package references still go through `use` paths
(`use greet::{ Greeting };`).

## Dependency tables

`deps` is one of two dep tables a manifest carries:

- **`deps`** — the transitively mounted dependencies, and the
  declaration table (the nameability law above).
- **`dev-deps`** — mounted only when building/testing the package
  itself, never for a consumer; the rows are `path`-only.

There is no third table: the grammar is strict at the top level, so a
retired key (`peer-deps`) or flag (`inline`) refuses as the unknown
key it now is, naming the key. The standard library's `json` package
shows the modern shape — its array/map serialization wrappers are
json's OWN source, and the container package is a plain `dep` riding
along transitively:

```jsonc
{
  "deps": {
    "strbuild": { "path": "../strbuild" }
  }
}
```

## `offer fn` — the host-facing surface

`pub` publishes a name to other *rut* modules. `offer` publishes a
function to the *embedding host*, with its signature checked against
the boundary's crossing rules at compile time:

```rut
offer fn hex_enc(data: bytes) -> str { .. }
```

An embedded application drives these offer fns; `rut run` executes the
program's run designation — exactly one `offer fn` runs it, several
take `--offer <name>`. See
[the host boundary](../core-concepts/host-boundary.md).

## Tooling

```sh
rut run <dir | mod.zip> [--offer <fn>] [--fuel N]     # compile and run in-process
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
