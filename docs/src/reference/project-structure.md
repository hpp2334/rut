# Project structure and rut.jsonc

One directory is one package; its `rut.jsonc` names the exact package it
answers to. The body is a set of files under the package's `src/`
shell: the root file is `src/index.rut` — the **barrel**, the surface
other packages import — and a file joins the package when an import
edge names it (`import { .. } from "./name"` or `from "@/a/b"`), so the
whole module set lives under `src/`, and only the package body does:
the manifest and `rut.lock` stay at the package root. The shell is law, not
convention — a `.rut` outside `src/` refuses at the pack door and in
the source-zip grammar alike ([source packages and the source zip](source-zip.md)). The manifest is
what makes the directory **the runnable unit**: `rut run <dir>` (or its
packed artifact — the source `.zip`) is
the only run lane — a loose `.rut` file is not
a program ([the rut CLI](cli.md)). This page is the manifest grammar,
the resolution laws, and where everything lives in the repo.

## The manifest

```jsonc
// pkgs/greet/rut/rut.jsonc — a package: the body is src/index.rut
{
  "name": "greet"
}

// a consumer (an app directory): a `path` row for a sibling package
// of your own, registry `version` rows (or direct url rows) for the
// repo's packages — the pins live in the app's rut.lock
// (`rut install` writes it; lock format version 2)
{
  "name": "app",
  "registry": "https://registry.example",

  "deps": {
    "greet": { "path": "../greet" },
    "flow": { "version": "1.2" },
    "ink": { "url": "https://cdn.jsdelivr.net/gh/hpp2334/rut@std-v26/dist/std/ink.zip" }
  }
}
```

The keys, all of them:

| key | meaning |
|---|---|
| `name` | the package's import-name: bare `[a-zA-Z0-9_]+` only. A scoped or quoted spelling is a manifest error. It is also the package half of every host row's source locator — the embedding Rust opens its `HostPkg` with this one name and locates rows by exact `(module_path, leaf)` ([Host functions](host-fns.md)) |
| `version` | the package release version: strict canonical `x.y.z` (three non-negative decimal integers in `0..=4294967295`, no leading zeros). Optional on local-only packages; required by `rut publish` ([The rut CLI](cli.md)) |
| `registry` | one canonical `http(s)` registry origin (`scheme://host[:port]`, no path/query/fragment/trailing slash) that this manifest's registry dependency rows resolve against. Optional on its own; required when any `deps` row carries a `version` descriptor ([Package registry and consumption](registry.md)). |
| `deps` | the transitively mounted dependencies — and the declaration table: a pkg may import exactly the names its manifest declares (`deps` ∪ `builtin`, plus `dev-deps` at the program root), so a name riding someone else's `deps` is mounted but not nameable ([Nameability](dependency-kinds.md#nameability)). One source per descriptor: `pkg = { path = "..." }` (relative to this manifest), `pkg = { url = "https://…" }` (a direct remote source zip), or `pkg = { version = "1.2" }` (`x.y.z`, `x.y`, `x`, or `latest` — a registry request requiring top-level `registry`) — never more than one, never none. Descriptors carry **no pin**: the `sha256` key is retired from the grammar, and the pins live in the walk root's `rut.lock` beside this manifest (v2: registry rows carry their exact resolved `version`, direct url rows do not) — plain `rut install` resolves aliases and writes it; `--locked` verifies it without alias resolution; every load verifies against it ([Dependency kinds](dependency-kinds.md), [Package registry and consumption](registry.md), [The rut CLI](cli.md)). `optional` is rejected here. |
| `dev-deps` | mounted only while building/testing this pkg itself — never in a consumer's world. Descriptors are **`path`-only**: a dev row is directory-time metadata for the declarer's own build, nothing to fetch ([Dependency kinds](dependency-kinds.md)) |
| `style` | formatter knobs: `indent_width` (1–8, default 4), `max_width` (≥ 20, default 100). Schema-free at the manifest layer — unknown keys ride; malformed values are formatter errors, never compile errors. Resolution: the nearest ancestor manifest of the formatted file; no manifest → defaults. |
| `builtin` | the engine capabilities' participation contract: `builtin: { reflect: true }` is the one spelling today — it lets THIS pkg import the gated `reflect` namespace (`import { reflect } from "builtin"`) and spell its doors (default false; the declaration does not travel — a consumer spells its own) |

The manifest carries no `format`/`format_version` keys at any lane —
both are ordinary unknown keys and refuse loudly (`manifest: unknown
key 'format_version'`): a source zip has no wire version. Five keys
are **retired** and refuse loudly —
everywhere, nothing grandfathered — each error naming the fix:
`type` (*"there is one package kind; a `host function` row rides any
package's files"*), `entry` (*"entry: retired — the root module is
`src/index.rut` under the package; a file joins the package when an
import names it"*),
`consts` (constants live beside the rows as ordinary module consts; see
[Host functions](host-fns.md)), `namespace` (namespace rows — `export * as
x from "…"` — and named re-exports are the spellings), and `host_scope`
(the package name is the package half of every structured host locator).

The **grammar is strict at the top level**: the keys above are all of
them, and any other top-level key refuses naming the key — `manifest:
unknown key 'whatever'`. There is no forward-compat lane: a typo is a
manifest error, never a silent ignore, and the retired keys refuse the
same way (`peer-deps` and `inline` are unknown keys now).

The **body keys are repealed**: `entry.lib` and `entry.libs` refuse
loudly — on every lane, the packed manifest included — each error
naming the fix: the root module is `src/index.rut`, structure lives in
the files an import edge names under `src/`.

The manifest text is **JSONC** — `//` line comments, `/* */` block
comments, and trailing commas are all legal — parsed by `serde_json`
behind a syntax-stripping front stage: the comment and comma bytes
become spaces before the parser sees them, so a syntax error keeps the
parser's own wording under a `line N:` prefix that names the ORIGINAL
file's line. The value laws are unchanged. Value errors are
path-targeted (`deps::flow: unknown key 'feats'`). Descriptors are
key/value objects; unknown descriptor keys are path-targeted manifest
errors. Duplicate keys are last-wins. An `_`-key refuses loudly naming
the fix — comments are the prose now.

## Resolution laws

- **Exact, single-step.** An import from a bare name resolves only if
  a package with that `name` is mounted **and the consuming manifest
  declares it** — nameability is declaration-scoped, so a
  mounted-but-undeclared name is the D5 diagnostic naming the mount
  edge and the fix row
  ([Dependency kinds](dependency-kinds.md)). Nothing is derived from
  directory listings: the module set is what the source's own import
  edges reach.
- **The walk is recursive, with a cycle guard; first mount wins.** An
  already-mounted name (the embedder's, the root's, or an earlier
  dep's) is never overwritten — the consumer's own path for a package
  always beats a dep's transitive row.
- **Name mismatch is an error.** A dep whose manifest `name`
  disagrees with its key fails, naming both.
- **The cross-table law.** A name in `deps` beside `dev-deps` is an
  error naming both rows — a package is either pulled transitively or
  held for development, never both.
- **`builtin` needs no `deps` row** — every package compile is offered
  the engine's compiled exports unconditionally, and the package name
  is reserved against user manifests
  ([builtin and the packages](packages.md)). Every gated name
  still rides an edge — `import { panic } from "builtin"` — per
  [builtin and the packages](packages.md).

## Module trees

A package's body is authored as a **file tree** reached from the
barrel — the `tur_kit`-style layout:

```
tur_kit/
├── rut.jsonc        # no entry keys — src/index.rut IS the lib
└── src/
    ├── index.rut      # the barrel
    ├── layout/
    │   └── index.rut  # @/layout  (or ./layout from the barrel)
    └── widget/
        └── index.rut  # @/widget
```

The barrel re-exports what other packages may import and shapes its own
internals with private edges:

```rut
// tur_kit/src/index.rut
export * as layout from "./layout";
export * as widget from "./widget";
```

**A file joins the package when an import names it.** There is no
module declaration to write and no directory to register: the loader
walks the import edges outward from `src/index.rut`, and each edge's
specifier is probed as `{stem}.rut` first, then `{stem}/index.rut`
(either spelling names the module; both present is a loud ambiguity
naming both; a directory without its `index.rut` refuses loudly). The
loader never reads a directory listing — a file no edge reaches is not
in the package, and the pack door refuses it
(`pack: …: nothing imports this module — import it (`import { .. } from "…"`) or delete it`).
The walk is reachability, not declaration order: two files may both
import `./util` (a diamond is not a cycle), while a cycle between
files is refused — the edge that closes it diagnoses ``cyclic import:
`{file}` is already being resolved`` at its own specifier
([Modules and visibility](modules-and-visibility.md)).

Visibility is per file ([Modules and
visibility](modules-and-visibility.md)): unannotated declarations are
private to their file, `export(pkg)` shares inside the package,
`export` crosses packages. Cross-file references ride the importing
file's own edges — `import * as layout from "./layout"` then
`layout::Column`, or a named `import { Column } from "@/layout"` — and
package names stay the only cross-package door
(`import { Column } from "tur_kit"`, through the barrel's re-exports).

### Host rows in the tree

A `host function` row is a declaration like any other, so it rides the
same tree: a root row sits in `src/index.rut`, and the rows of a
sub-module sit in that file. A row's compiler identity is its
structured `HostKey { spec, module, name }` — the declaring file's
module row, never a split path string — and its display-only label
follows the module path (`pkg:name` at the root, `pkg:net:name` under
`net/index.rut`). An async row is still one row (its signature answers
`Future<T>`). Consumers reach the tree through the barrel's namespace
row (`import { net } from "http"`, then `net::send(..)`), and the
embedding Rust registers the bodies by **structured source locator** —
`("index.rut", "name")` or `("net/index.rut", "send")`, exact module
path under `src/` — inside `HostPkg::new("http")` ([embedding and native
modules](embedding.md)). The driver resolves each locator against the
mounted package's `Spec` and `ModuleTree::row_of_module_path`; doubled
module spellings refuse. The `export` on the namespace row and on the
host row itself is what a consumer's import crosses:

```
my_pkg/
├── rut.jsonc           # { "name": "my_pkg" }
└── src/
    ├── index.rut         # the root: export * as net from "./net";  + a flat row
    └── net/
        └── index.rut     # my_pkg:net — the tree's rows (label)
```

## The repo tree

```
repo/
├── crates/
│   ├── rut-ast/          # the frontend: src/lexer/ (spans, tokens,
│   │                     #   the lexer, diagnostics, the splice), the
│   │                     #   flat arena AST + dumper, and the frame
│   │                     #   machine (src/parser — one grammar)
│   ├── rut-compiler/     # the compiler: pkg/ (declare, resolve, state,
│   │                     #   mono, body with its capsules and passes),
│   │                     #   then the walk's finish (the terminal pass); the dep graph,
│   │                     #   mods, host
│   ├── rut-ir/           # the IR: sym, types, ops + the op table,
│   │                     #   the machine's tables, binary,
│   │                     #   async_frame, id — what a program IS
│   ├── rut-vm/           # heap, interpreter, driving loop
│   ├── rut-vm-threaded/  # tail-call threaded dispatch (nightly `become`)
│   ├── rut-driver/       # the run chain: Bundle, Session, Compiled; bundles, pack, the store;
│   │                     #   builtin/ — the engine-surface source tree (rut.jsonc + src/)
│   ├── rut-native/       # the host half: Disk, MemDepot, HttpRemote, dir_pkgs, pack_dir, rut_home
│   ├── rut-fmt/          # the formatter
│   ├── rut-wasm/         # the wasm ABI (compile/run envelope)
│   ├── rut-lsp/          # the language core: the queries + the sealed
│   │                     #   `doc` module (classifier, Document); the
│   │                     #   layers point downward — actor → session →
│   │                     #   load/feature → resolve → world → doc
│   ├── rut-lsp-wasm/     # the wasm-bindgen face over rut-lsp: the
│   │                     #   editor ABI served in-process
│   └── rut-cli/          # the `rut` binary ([The rut CLI](cli.md))
├── pkgs/                 # the user packages — each <name>/ holds rut/
│   │                     #   (the package directory); a host/ crate
│   │                     #   (rut-<name>) rides only beside host rows
│   │                     #   ([below](#the-packages))
├── examples/             # 00-todolist … 06-github-viewer-cli
├── demo/                 # the wasm playground (React + rspack)
├── benches/              # cross-runtime benchmarks
└── integrations/         # editor configs; the vscode extension
```

Dependency line: `rut-ast (lexer + tree + grammar) ← rut-driver →
rut-compiler → rut-ir ← rut-vm` (the walk's finish is the compiler's
terminal pass; the VM consumes the program;
`rut-vm-threaded` behind the vm; the driver owns the host binding lane
(`HostDemand`/`HostPlan`/`HostOffer`) and sits on the compiler's
`HostKey`/`HostBindings` and the vm's `HostPkgContext`/`HostRegistry`
for the install law),
`rut-native`
beside the driver (it depends on the driver, never the reverse — the
driver is provably pure: no fs, no net, no `std::path`), hosts
(`rut-wasm`, the packages' `rut-<name>` crates) on top, and `rut-cli`/`demo` above those.
`rut-lsp` sits on the frontend crates — tokens, diagnostics, and
symbols need no VM — plus the driver's pure core for manifest and
bundle parsing (the dep tables behind the editor's dep walk). It is
the language core, and its layers point downward only — the actor's
event loop, then the session's one method per request, then the load
lanes and the queries (`analysis`, `completion`, `definition`,
`check`, and the rest), then the resolver and the world — all the way
to the classifier: the SEALED `doc` module (a private Rust `mod` hides
even its own public items), which sits on the frontend crates for the
same reason — so a feature cannot land on one and miss the other, and
embedders take the core without an editor at all. `rut-lsp-wasm` is
the thin wasm-bindgen face over that core: every exported method
delegates onto the `Lsp` handle, so the extension and the playground
bundle the face with no second implementation to keep in step.

## The packages

`pkgs/` is the repo's one user-package home: ONE directory per
package. Every row's source is `rut/`, an ordinary package directory
(`rut.jsonc` naming itself — its `"version"` is the workspace's — plus
`src/`), the one address `rut publish` packs. A row whose rut source
declares `host function` rows carries `host/` — the crate
`rut-<name>`, whose `build.rs` embeds `../rut` through the one
packer's build door (`rut_native::embed_zip`) and whose whole surface
is `ZIP` + `pkg()` — the bytes `rut pack pkgs/<name>/rut` answers,
what `rut publish` uploads, and what `Session::builder().package(..)`
folds into a run ([embedding](embedding.md)). A pure-rut row (no host
row) is `rut/` alone: no crate, no door — it is source, mounted
through a manifest row like any package. The engine surface `builtin`
is not a `pkgs/` row: its source tree lives at `crates/rut-driver/builtin/`
(`rut.jsonc` + `src/`), beside the crate that embeds it; it has no
crate, is never offered or published, the driver embeds its files, and
the VM seeds its rows (the intrinsic primitives — the float math
members on `f32`/`f64` included — the three intrinsic structs, the
engine's `Future<T>` and its typed async surface, the intrinsic
functions, and the constants,
written in rut as `intrinsic` declarations the compiler lowers;
auto-mounted into every package compile, and reserved against user
packages).

| package | `rut/` half | `host/` half — the door |
|---|---|---|
| `ink` | the logger — its two `export host function` rows and the `Logger` wrapper struct in one package | `rut-ink` — `pkg(sink)` routes the rows to your sink |
| `http` | the HTTP lanes — the rows in the pkg's own `net/` + `stream/` mods, the `HttpClient` face over them | `rut-http` — `pkg()` (reqwest, native), `pkg_over(backend)`, `pkg_with(f)`, `pkg_fetch()` (wasm) — all over the same `ZIP` |
| `flow` | the push pipeline (`Flow<E>`; its `ArrFlow` wrapper over the builtin `[T]` — a set is `map<K, nil>`) | — pure rut: source only, no crate |
| `json` | the serde pkg — owns the wrapper families over `[T]` and the primitive `map<K, V>`, no plain `deps` ([Dependency kinds](dependency-kinds.md)) | — pure rut: source only, no crate |
| `sse` | the pure-rut event-stream pkg (over `http`; `sleep` rides `builtin`) — `EventSource` reconnects + `SseParser` | — pure rut: source only, no crate |

Nothing in the engine knows the packages' names — deps are
resolved by name from manifests; a host may replace any of them
wholesale ([Embedding and native modules](embedding.md)). The gates
hold the law: `crates/rut-testkit/tests/packages_gate.rs` checks the
layout (a `host/` crate iff the row declares host rows), the crates'
embedded bytes, that no production code reaches a package by path,
and that a build script reaches one only through the embed door.

## The playground

`demo/` is a React + rspack + TypeScript page over the wasm build. The
wasm ABI is two calls — `compile(src)` returning diagnostics, an AST
dump, an IR dump, and an optional binary; `run(binary, budget)`
returning output lines, an optional trap, and used fuel/heap. Fuel is
off by default (fuel 0 is the ABI's uncapped encoding) and opts in
through the page's fuel box; the heap defaults to 4 MiB, and auto-runs
keep an internal 1M fuel watchdog so unbounded loops park and resume
instead of hanging the page. The served artifact is deployed at
<https://playground.rut.hpp2334.com>.
