# Project structure and rut.jsonc

One directory is one module; its `rut.jsonc` names the exact package it
answers to. The body is a **file module
tree** under the package's `src/` shell: the root module is
`src/mod.rut`, and `mod NAME;` declarations in it mount child modules
(`src/NAME/mod.rut` beside the declaring file, or the single-file
`NAME.rut` next to it) — recursively, so the whole module tree lives
under `src/`, and only the module tree does: the manifest and
`rut.lock` stay at the package root. The shell is law, not
convention — a `.rut` outside `src/` refuses at the pack door and in
the source-zip grammar alike ([source packages and the source zip](source-zip.md)). The manifest is
what makes the directory **the runnable unit**: `rut run <dir>` (or its
packed artifact — the source `.zip`) is
the only run lane — a loose `.rut` file is not
a program ([the rut CLI](cli.md)). This page is the manifest grammar,
the resolution laws, and where everything lives in the toolchain tree.

## The manifest

```jsonc
// rut/greet/rut.jsonc — a package: the body is src/mod.rut
{
  "name": "greet"
}

// a consumer (an app directory): a `path` row for a sibling package
// of your own, registry `version` rows (or direct url rows) for the
// toolchain's packages — the pins live in the app's rut.lock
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
| `name` | the package's use-path name: bare `[a-zA-Z0-9_]+` only. A scoped or quoted spelling is a manifest error. It is also the host rows' registration scope — the embedding Rust opens its bindings under this one name ([Host fns](host-fns.md)) |
| `version` | the package release version: strict canonical `x.y.z` (three non-negative decimal integers in `0..=4294967295`, no leading zeros). Optional on local-only packages; required by `rut publish` ([The rut CLI](cli.md)) |
| `registry` | one canonical `http(s)` registry origin (`scheme://host[:port]`, no path/query/fragment/trailing slash) that this manifest's registry dependency rows resolve against. Optional on its own; required when any `deps` row carries a `version` descriptor ([Package registry and consumption](registry.md)). |
| `deps` | the transitively mounted dependencies — and the declaration table: a pkg may `use` exactly the heads its manifest names (`deps` ∪ `builtin`, plus `dev-deps` at the program root), so a head riding someone else's `deps` is mounted but not nameable ([Nameability](dependency-kinds.md#nameability)). One source per descriptor: `pkg = { path = "..." }` (relative to this manifest), `pkg = { url = "https://…" }` (a direct remote source zip), or `pkg = { version = "1.2" }` (`x.y.z`, `x.y`, `x`, or `latest` — a registry request requiring top-level `registry`) — never more than one, never none. Descriptors carry **no pin**: the `sha256` key is retired from the grammar, and the pins live in the walk root's `rut.lock` beside this manifest (v2: registry rows carry their exact resolved `version`, direct url rows do not) — plain `rut install` resolves aliases and writes it; `--locked` verifies it without alias resolution; every load verifies against it ([Dependency kinds](dependency-kinds.md), [Package registry and consumption](registry.md), [The rut CLI](cli.md)). `optional` is rejected here. |
| `dev-deps` | mounted only while building/testing this pkg itself — never in a consumer's world. Descriptors are **`path`-only**: a dev row is directory-time metadata for the declarer's own build, nothing to fetch ([Dependency kinds](dependency-kinds.md)) |
| `style` | formatter knobs: `indent_width` (1–8, default 4), `max_width` (≥ 20, default 100). Schema-free at the manifest layer — unknown keys ride; malformed values are formatter errors, never compile errors. Resolution: the nearest ancestor manifest of the formatted file; no manifest → defaults. |
| `builtin` | the engine capabilities' participation contract: `builtin: { reflect: true }` is the one spelling today — it lets THIS pkg `use builtin::reflect::..` (default false; the declaration does not travel — a consumer spells its own) |

The bundle wire pair `format`/`format_version` is **legal-optional**
on the ONE grammar — every lane: `rut pack` stamps the
pair into the packed manifest at the pack door, the source-zip reader
gates on it, and a directory manifest carrying it is unusual but
harmless and legal. Five keys are **retired** and refuse loudly —
everywhere, nothing grandfathered — each error naming the fix:
`type` (*"there is one package kind; a `host fn` row rides any
package's module tree"*), `entry` (*"the root module is `src/mod.rut`
under the package, declared by `mod NAME;`"*),
`consts` (constants live beside the rows as ordinary module consts; see
[Host fns](host-fns.md)), `namespace` (module paths and `pub use`
re-exports are the spellings), and `host_scope`
(the registration scope is the package name).

The **grammar is strict at the top level**: the keys above are all of
them, and any other top-level key refuses naming the key — `manifest:
unknown key 'whatever'`. There is no forward-compat lane: a typo is a
manifest error, never a silent ignore, and the retired keys refuse the
same way (`peer-deps` and `inline` are unknown keys now).

The **body keys are repealed**: `entry.lib` and `entry.libs` refuse
loudly — on every lane, the packed manifest included — each error
naming the fix: the root module is `src/mod.rut`, structure lives in
`mod` directories under `src/`.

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

- **Exact, single-step.** A use path resolves only if a module with
  that `name` is mounted **and the consuming manifest declares it** —
  nameability is declaration-scoped, so a mounted-but-undeclared head
  is the D5 diagnostic naming the mount edge and the fix row
  ([Dependency kinds](dependency-kinds.md)). Nothing is derived from
  directories or file layouts beyond the `mod` declarations the source
  itself spells.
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
  ([builtin and the swappable packages](stdlib.md)). Every name still
  requires `use builtin::{ .. };` per
  [builtin and the swappable packages](stdlib.md).

## Module trees

A package's body is authored as a **file module tree** — the
`tur_kit`-style layout:

```
tur_kit/
├── rut.jsonc        # no entry keys — src/mod.rut IS the lib
└── src/
    ├── mod.rut      # the root module
    ├── layout/
    │   └── mod.rut  # tur_kit::layout
    └── widget/
        └── mod.rut  # tur_kit::widget
```

The root module declares its children:

```rut
// tur_kit/src/mod.rut
pub mod layout;
pub mod widget;
```

Mounting is **declared, not discovered**: `mod NAME;` (or `pub mod
NAME;`) in a file resolves against the sibling `NAME/mod.rut`
directory — or, when there is no such directory, the single-file
spelling `NAME.rut` beside it (both spellings under `src/`; both
present is a loud ambiguity naming both spellings; a single-file child
mounts at the logical mod path `NAME` exactly as the directory would).
The loader never reads a directory listing — an undeclared directory is
invisible, a declared child that is missing under both spellings (or
whose directory carries no `mod.rut`) is a loud error naming the
spellings. Mounting is recursive and cycle-guarded by file identity; a
repeated declaration mounts once.

Visibility is per module file ([Modules and
visibility](modules-and-visibility.md)): plain declarations are visible
in their own module and its descendants, `pub(pkg)` shares inside the
package, `pub` crosses packages. Cross-file references inside one
package are qualified positions (`layout::Column`, `widget::mk(3)` —
the `::` spelling); `use` statements stay the only cross-package door
(`use tur_kit::layout::{ Column }`).

### Host rows in the tree

A `host fn` row is a declaration like any other, so it rides the same
tree: a root row sits in `src/mod.rut`, and the rows of a sub-module
sit in that module's file. The registration naming follows the module
path — a row under `net/` registers as `pkg::net::name` (async
families ride the qualified name too — `pkg::net::send__start` et
al), while the root's own rows keep the flat `pkg::name` shape.
Consumers spell the tree in their uses (`use http::net::{ send }`),
and the embedding Rust registers the bodies scope-relatively
(`"net::send"` under `HostPkg::new("http")` — [embedding and native
modules](embedding.md)). The `pub` on both the `mod` edge and the
host row is what a consumer's `use` crosses:

```
myhost/
├── rut.jsonc           # { "name": "myhost" }
└── src/
    ├── mod.rut         # the root: pub mod net;  + a flat row
    └── net/
        └── mod.rut     # myhost::net — the tree's rows
```

## The toolchain tree

```
rut/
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
│   ├── rut-driver/       # the run chain: Bundle, Session, Compiled; bundles, pack, the store
│   ├── rut-native/       # the host half: Disk, MemDepot, HttpRemote, dir_pkgs, rut_home
│   ├── rut-fmt/          # the formatter
│   ├── rut-std/          # host bodies: ink, strbuild, http, futures
│   ├── rut-wasm/         # the wasm ABI (compile/run envelope)
│   ├── rut-lsp/          # the language core: the queries + the sealed
│   │                     #   `doc` module (classifier, Document); the
│   │                     #   layers point downward — actor → session →
│   │                     #   load/feature → resolve → world → doc
│   ├── rut-lsp-wasm/     # the wasm-bindgen face over rut-lsp: the
│   │                     #   editor ABI served in-process
│   └── rut-cli/          # the `rut` binary ([The rut CLI](cli.md))
├── rut/                  # the in-tree packages (below)
├── examples/             # 00-todolist … 06-github-viewer-cli
├── demo/                 # the wasm playground (React + rspack)
├── benches/              # cross-runtime benchmarks
└── integrations/         # editor configs; the vscode extension
```

Dependency line: `rut-ast (lexer + tree + grammar) ← rut-driver →
rut-compiler → rut-ir ← rut-vm` (the walk's finish is the compiler's
terminal pass; the VM consumes the program;
`rut-vm-threaded` behind the vm; the driver sits
on the vm's `HostPkgContext`/`HostRegistry` for the install law),
`rut-native`
beside the driver (it depends on the driver, never the reverse — the
driver is provably pure: no fs, no net, no `std::path`), hosts
(`rut-std`, `rut-wasm`) on top, and `rut-cli`/`demo` above those.
`rut-lsp` sits on the frontend crates — tokens, diagnostics, and
symbols need no VM — plus the driver's pure core for manifest and
bundle parsing (the dep tables behind the editor's dep walk). It is
the language core, and its layers point downward only — the actor's
event loop, then the session's one method per request, then the load
lanes and the queries (`analysis`, `completion`, `definition`,
`check`, and the rest), then the resolver and the world — all the way
to the classifier: the SEALED `doc` module (a private `mod` hides
even its own `pub` items), which sits on the frontend crates for the
same reason — so a feature cannot land on one and miss the other, and
embedders take the core without an editor at all. `rut-lsp-wasm` is
the thin wasm-bindgen face over that core: every exported method
delegates onto the `Lsp` handle, so the extension and the playground
bundle the face with no second implementation to keep in step.

## The in-tree packages

`rut/` carries the standard and swappable packages the CLI offers on
demand:

| package | shape |
|---|---|
| `builtin` | the language's engine surface — the intrinsic primitives (the float math members on `f32`/`f64` included), the four intrinsic structs, the intrinsic fns, and the constants, written in rut as `intrinsic` declarations the compiler lowers; auto-mounted into every package compile, and reserved against user packages |
| `ink` | the logger — its two `pub host fn` rows and the `Logger` wrapper struct in one package; bodies in `rut-std` (`ink::pkg`) |
| `strbuild` | the string builder — the five rows beside the `StringBuilder` struct; bodies in `rut-std` |
| `futures` | the launcher rows (`__launch`/`__abort`/`__sleep`/…) beside the typed surface (`launch_future`, `sleep`); bodies in `rut-std` |
| `http` | the std HTTP lanes — the rows in the pkg's own `net/` + `stream/` mods, the `HttpClient` face over them; bodies in `rut-std` |
| `bench-cross` | the crossing-tax benchmark rows (host rows, bodies in `rut-std`) |
| `myhost` | the mod-tree pilot — an ordinary pkg whose rows organize under `net/` ([above](#host-rows-in-the-tree)) |
| `flow` | the push pipeline (`Flow<E>`; its `ArrFlow` wrapper over the builtin `[T]` — a set is `map<K, nil>`) |
| `json` | the serde pkg — owns the wrapper families over `[T]` and the primitive `map<K, V>`, plain `deps` ([Dependency kinds](dependency-kinds.md)) |
| `sse` | the pure-rut event-stream pkg (over `http` + `futures`) — `EventSource` reconnects + `SseParser` |

Nothing in the engine knows the swappable packages' names — deps are
resolved by name from manifests; a host may replace the non-`builtin`
set wholesale ([Embedding and native modules](embedding.md)).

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
