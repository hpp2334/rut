# Project structure and rut.jsonc

One directory is one package; its `rut.jsonc` names the exact package it
answers to. The body is a set of files under the package's `src/`
shell: the root file is `src/index.rut` — the **barrel**, the surface
other packages import — and a file joins the package when an import
edge names it (`import { .. } from "./name"` or `from "@/a/b"`), so the
whole module set lives under `src/`, and only the package body does:
the manifest and `rut.lock` stay at the package root. The shell is law, not
convention — a `.rut` outside `src/` refuses at the pack door and in
the source-zip grammar alike ([source packages and the source zip](source-zip.md)). A package with host rows either declares external
**provider artifacts** under `host/<channel>/…` in the manifest (with
its provider source crate beside the package, [providers](providers.md))
or declares the declaration-only `{ "kind": "rust", "abi": 1 }` row
(in-process rows supplied by the embedding Rust binary; no artifact file
or shipped crate, [host functions](host-fns.md)). The manifest is what makes the directory
**the runnable unit**: `rut run <dir>` (or its packed source `.zip`) is
the only run lane — a loose `.rut` file is not a program ([the rut CLI](cli.md)). This page is the manifest grammar, the resolution laws, and
where everything lives in the repo.

## The manifest

```jsonc
// pkgs/greet/rut/rut.jsonc — a pure-rut package: src/index.rut is the body
{
  "name": "greet"
}

// a consumer (an app directory): a path row for a sibling package of
// your own, registry version rows (or direct url rows) for the repo's
// packages — the pins live in the app's rut.lock (rut install writes it)
{
  "name": "app",
  "registry": "https://registry.example",

  "deps": {
    "greet": { "path": "../greet" },
    "flow": { "version": "1.2" }
  }
}

// a package with external host rows declares its package-local provider artifacts
{
  "name": "myhost",
  "version": "0.2.0",
  "host": {
    "providers": [
      { "kind": "wasi", "target": "wasm32-wasip3",
        "artifact": "host/wasi/wasm32-wasip3/myhost.wasi.wasm", "abi": 1,
        "imports": ["wasi:cli", "wasi:clocks"] },
      { "kind": "web-wasm", "target": "wasm32-unknown-unknown",
        "artifact": "host/web-wasm/myhost.web.wasm", "abi": 1,
        "imports": ["browser:console"] }
    ]
  }
}

// a package whose host rows the embedding Rust binary supplies in-process
// (no artifact file/bytes; may coexist with web-wasm rows, never wasi)
{
  "name": "myhost",
  "version": "0.2.0",
  "host": {
    "providers": [
      { "kind": "rust", "abi": 1 }
    ]
  }
}

// a formatter style block: values are quoted decimal strings
{
  "name": "styled",
  "style": { "indent_width": "2", "max_width": "40" }
}
```

The keys, all of them:

| key | meaning |
|---|---|
| `name` | the package's import-name: bare `[a-zA-Z0-9_]+` only. A scoped or quoted spelling is a manifest error. It is also the package half of every host demand/provider descriptor identity ([host functions](host-fns.md)) |
| `version` | the package release version: strict canonical `x.y.z` (three non-negative decimals in `0..=4294967295`, no leading zeros). Optional on local-only packages; required by `rut publish` ([the rut CLI](cli.md)) |
| `registry` | one canonical `http(s)` registry origin (`scheme://host[:port]`, no path/query/fragment/trailing slash) that this manifest's registry dependency rows resolve against. Optional on its own; required when any `deps` row carries a `version` descriptor ([package registry and consumption](registry.md)) |
| `deps` | the transitively mounted dependencies — and the declaration table: a pkg may import exactly the names its manifest declares (`deps` ∪ `builtin`, plus `dev-deps` at the program root). One source per descriptor: `{ path = "..." }` (relative to this manifest), `{ url = "https://…" }` (a direct remote source zip), or `{ version = "1.2" }` (a registry request requiring top-level `registry`) — never more than one, never none. Pins live in the walk root's `rut.lock` v2 ([dependency kinds](dependency-kinds.md), [registry](registry.md)) |
| `dev-deps` | mounted only while building/testing this pkg itself — never in a consumer's world. Descriptors are **`path`-only** ([dependency kinds](dependency-kinds.md)) |
| `style` | formatter knobs, **quoted decimal strings**: `"indent_width"` (`"1"`–`"8"`, default `"4"`) and `"max_width"` (≥ `"20"`, default `"100"`), as in `"style": { "indent_width": "2", "max_width": "40" }`. Unquoted numbers refuse naming `rut.jsonc` and the key; nearest ancestor manifest of the formatted file (no manifest → defaults) |
| `builtin` | the engine capabilities' participation contract: `builtin: { reflect: true }` lets THIS pkg import the gated `reflect` namespace (`import { reflect } from "builtin"`) (default false; the declaration does not travel) |
| `host` | `host.providers`: the package's provider declarations. The only allowed key inside `host` is `providers`; each external-artifact row is `{ kind: "wasi" \| "web-wasm", target, artifact, abi: 1, imports?: [..] }` ([providers](providers.md)) — `wasi` target `wasm32-wasip3` (WASI 0.3 component, channel `host/wasi/wasm32-wasip3/…`), `web-wasm` target `wasm32-unknown-unknown` (channel `host/web-wasm/…`); `imports` are catalog v2 names (wasi package groups / browser groups). The in-process Rust row is the exact closed shape `{ "kind": "rust", "abi": 1 }` with no `target`/`artifact`/`imports` ([host functions](host-fns.md)). `kind` is exactly those three; duplicate rust rows and rust + `wasi` coexistence refuse, while rust + `web-wasm` coexists (Rust provider on the native engine + browser `web-wasm` provider). A rust row adds no provider file to the tree or `Spec` (manifest bytes only) |

The manifest carries no `format`/`format_version` keys at any lane —
both are ordinary unknown keys and refuse loudly (`manifest: unknown
key 'format_version'`): a source zip has no wire version. Several keys
are **retired** and refuse loudly — everywhere, nothing grandfathered:
`type` (*"there is one package kind; a `host function` row rides any
package's files"*), `entry`, `consts` (constants live beside rows as
ordinary module consts), `namespace`, and `host_scope` (the package name
is the package half of every structured host locator/locator identity).
The **grammar is strict at the top level**: any other top-level key
refuses naming the key (`manifest: unknown key 'whatever'`). There is no
forward-compat lane. `entry.lib`/`entry.libs` refuse too.

The manifest text is **JSONC**, parsed by the one located grammar:
`//` line comments, `/* */` block comments (the first `*/` closes), and
trailing commas after a member/value only are legal (`{"a":1,}` is legal;
`{,}`, `[,]`, and `{"a":1,,}` refuse). Syntax and duplicate-key errors
carry the file path, 1-based line, and 1-based column over the original
text (`hello/rut.jsonc:10:2: EOF while parsing an object`). Duplicate
object keys are refused everywhere in manifest and lock JSONC (top level,
`deps`, `dev-deps`, descriptors, `host.providers`, style, lock rows) at
the second key span (`duplicate key \`key\` in path`) — no last-wins or
first-wins policy exists. Value errors are path-targeted and name the
manifest path when read from a file (`deps.flow: unknown key 'feats'`).
Descriptors are key/value objects; an `_`-key refuses loudly — comments
are the prose now.

## Resolution laws

- **Exact, single-step.** An import from a bare name resolves only if
  a package with that `name` is mounted **and the consuming manifest
  declares it** — nameability is declaration-scoped, so a
  mounted-but-undeclared name is the D5 diagnostic naming the mount
  edge and the fix row ([dependency kinds](dependency-kinds.md)).
  Nothing is derived from directory listings: the module set is what the
  source's own import edges reach.
- **One package graph.** The walk is recursive with a normalized
  rooted key (`Key`) identity and one cycle test before any claim skip: a
  cyclic path dependency (self `path: "."`, absolute mutual, or relative
  mutual) refuses with `path dependency cycle: \`a\` -> \`b\` -> \`a\``;
  a plain path dep whose key/name is already claimed by a different
  directory refuses with `package name conflict: \`name\` is claimed by
  \`a\` (path ...) and \`b\` (path ...) — one program has one package per
  name; use distinct dep keys or content-addressed identity dirs`.
  Content-addressed identity dirs (`<name>@<fp16>`) and url/registry rows
  coexist by identity; a bare import under several identities of one
  name reports the compile-time ambiguity.
- **Name mismatch is an error.** A dep whose manifest `name`
  disagrees with its key fails, naming both.
- **The cross-table law.** A name in `deps` beside `dev-deps` is an
  error naming both rows.
- **`builtin` needs no `deps` row** — every package compile is offered
  the engine's compiled exports unconditionally, and the package name
  is reserved against user manifests ([builtin and the packages](packages.md)). Every gated name still rides an edge (`import { panic }
  from "builtin"`).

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
in the package, and the pack door refuses it. File-to-file cycles are
refused ([modules and visibility](modules-and-visibility.md)).

Visibility is per file: unannotated declarations are private to their
file, `export(pkg)` shares inside the package, `export` crosses
packages. Cross-file references ride the importing file's own edges
(`import * as layout from "./layout"`, or a named import from
`"@/layout"`), and package names stay the only cross-package door
(through the barrel's re-exports).

### Host rows and provider artifacts in the tree

A `host function` row is a declaration like any other, so it rides the
same tree: a root row sits in `src/index.rut`, and the rows of a
sub-module sit in that file. Its module path under `src/` (`index.rut`,
`net/index.rut`, `net/tls/index.rut`) is part of its `RowHash` and its
compiled demand; the provider SDK row declaration spells the same
`module = "…"` string, and a `rut_host::rust::RustProvider` row spells
the same `module_path`/`leaf` pair. An async row is still one row (the
demand carries `is_async: true` and the answer-only inner ret shape).
Consumers reach the tree through the barrel's namespace row (`import {
net } from "http"`, then `net::send(..)`).

An external provider row's implementing artifacts live under the
package's `host/<channel>/…` channel directories declared in the
manifest's `host.providers`; the `rut-provider` source crate lives
beside the package (`pkgs/<name>/host/` or any
`<package-dir>/provider/`), and the exact `Spec` includes the declared
provider files' paths and bytes ([providers](providers.md)). A `kind:
"rust"` row has no artifact path/file and no channel directory: it adds
only its manifest bytes to the package identity, and its implementing
Rust code lives in the embedding binary's `RustProvider` value (the
fixture/example provider crate beside the package is build-time host
code, never shipped in the source zip). `host/rust/` is not an artifact
channel — any file there is refused as undeclared.

```
my_pkg/
├── rut.jsonc           # { "name": "my_pkg", "host": { "providers": [...] } }
├── provider/           # external artifacts: or host/ for pkgs/<name>
└── src/
    ├── index.rut         # the root: export * as net from "./net";  + a flat row
    ├── net/
    │   └── index.rut     # the tree's rows (module_path "net/index.rut")
    └── host/…            # external provider artifacts at channel paths

my_rust_pkg/
├── rut.jsonc           # { "name": "my_rust_pkg", "host": { "providers": [ { "kind": "rust", "abi": 1 } ] } }
└── src/
    └── index.rut         # host rows; RustProvider lives in the embedding binary
```

## The repo tree

```
repo/
├── crates/
│   ├── rut-ast/          # the frontend: src/lexer/ (spans, tokens, the
│   │                     #   scanner + its impl files, diagnostics,
│   │                     #   source), flat arena AST one owner per file
│   │                     #   (printer/ the tree renderer), frame-machine
│   │                     #   parser (src/parser — one grammar, one file
│   │                     #   per frame), and the name table (src/sym:
│   │                     #   sym well-known table, Interner, IdentId)
│   ├── rut-abi/          # the ONE wire/ABI home: Shape, packet, trap packet,
│   │                     #   provider core ABI/signatures/result-block,
│   │                     #   rut:provider WIT contract, capability catalog v2,
│   │                     #   runtime symbols/static data/thunks/layout, hash
│   │                     #   helpers
│   ├── rut-wasmcheck/    # the ONE wasm/component validator (features,
│   │                     #   feature allowlist, static-data/result-block
│   │                     #   validation, imports/exports, limits, thunks,
│   │                     #   component providers)
│   ├── rut-runtime/      # no_std runtime core + glue.wat + committed
│   │                     #   artifacts/rut_runtime.wasm; feature `embed`
│   ├── rut-provider/     # provider-author SDK (explicit imports/macros/
│   │                     #   adapters, re-exporting rut-abi); no engine deps
│   ├── rut-host/         # EngineInput, HostValue/HostOpaque, Rut*Handle
│   │                     #   re-exports, HostArgs/HostRet/HostShape, Trap,
│   │                     #   ProviderPolicy, ProviderDriver,
│   │                     #   host-future/result tables, HostEngine trait,
│   │                     #   CapabilityHost, output capture, and the
│   │                     #   rut_host::rust in-process provider API;
│   │                     #   wasm32-clean
│   ├── rut-wasmi/        # the browser engine over wasmi (engine adapters,
│   │                     #   provider instance adapter, task drive/traps/
│   │                     #   reset/fuel/heap); native fixture tests too
│   ├── rut-wasmtime/     # the native engine: wasmtime JIT + wasmtime-wasi
│   │                     #   p3 + wasmtime-wasi-http p3, WASI 0.3 component
│   │                     #   provider adapter + host worker, explicit
│   │                     #   in-process rust registration
│   ├── rut-compiler/     # pure library: parsed `PackageInput` in, private
│   │                     #   vocab/ (Name, types, ops, primitives, linkage),
│   │                     #   typed IR, templates, Linker, private wasm/
│   │                     #   backend, Emitted/OfferSig/HostDemandRow,
│   │                     #   minimal Spec key
│   ├── rut-driver/       # pure staged pipeline: package contract (manifest
│   │                     #   data/version/validators, lock, identity strings/files/
│   │                     #   module/provider_files),
│   │                     #   bundle source-zip transport (entry/zip/srczip/load),
│   │                     #   pack (tree/walk/dir/check), program (Bundle/Pkg),
│   │                     #   run (Session/CompiledRun/Diag), builtin/ source
│   ├── rut-native/       # the host half: Disk, MemDepot, HttpRemote, dir_pkgs,
│   │                     #   pack_dir, embed_zip, rut_home
│   ├── rut-cli/          # the `rut` binary ([the rut CLI](cli.md))
│   ├── rut-fmt/          # the formatter (oracle over the engine)
│   ├── rut-wasm/         # the runtime/engine wasm-bindgen face (RutEngine)
│   ├── rut-lsp/          # language core: queries + sealed `doc` module
│   ├── rut-lsp-wasm/     # wasm-bindgen face over rut-lsp (editor ABI)
│   └── rut-testkit/      # dev/test scaffolding: Scratch, package_zip,
│                         #   fixture_package/fixture_policy, gate tests
├── pkgs/                 # user packages — <name>/rut/ source (+ host/ crate
│                         #   and rut/host/<channel>/ artifacts when external
│                         #   rows exist; kind:"rust" is declaration-only)
├── examples/             # 00-todolist, 01-sort, 02-digest, 06-github-viewer-cli,
│                         #   rust-embed-host (in-process kind:"rust" host rows)
├── demo/                 # the wasm playground (React + rspack over rut-wasm)
├── benches/              # cross-runtime benchmarks + probe
└── integrations/         # editor configs; the vscode extension
```

Dependency arrows point one way: `rut-abi` has none (no_std, alloc-free);
`rut-runtime` → `rut-abi`; `rut-provider` → `rut-abi`; `rut-wasmcheck` →
`rut-abi` + `wasmparser`; `rut-host` → `rut-abi` (+ validation helpers);
`rut-wasmi` → `wasmi` + `rut-abi`/`rut-host`/`rut-runtime(embed)`/
`rut-wasmcheck`; `rut-wasmtime` → wasmtime/wasmtime-wasi/wasmtime-wasi-http + the same;
`rut-compiler` → `rut-ast`/`rut-abi` (pure library — no
wasm-bindgen/engine/host/runtime deps; `rut-wasmcheck` is a test-only
dev-dependency for emitted-guest validation, never a production dep);
`rut-driver` →
`rut-compiler`/`rut-ast`/`rut-abi`/`rut-host` (pure, no fs/net);
`rut-native` → `rut-driver` (+ the filesystem/wire); `rut-wasm` is the
ONLY runtime/engine wasm-bindgen outer module (imports `rut-lsp` nowhere;
`rut-lsp-wasm` is the separate LSP face); `rut-cli`/`demo` sit on top.
`rut-lsp` layers point downward: `actor` → `session` → `load`/`feature`
→ `resolve` → `world` → `doc` → `rut-ast`, with shared laws from
`rut-compiler`/`rut-driver`. The cutover migrated `examples/00/01/02/06`,
`benches/probe`, the formatter's oracle and the LSP carriages onto the
driver/engine boundary (no interpreter or static-host rails remain); the old
re-entrant example, its web sibling and the reentrancy CLI test are
deleted, and host→guest reentry no longer exists as a surface.

Inside `rut-driver` one stage owns each concern: `key`/`fs`/`depot`/`jsonc`
are the rooted-key wall, the filesystem and depot seams, and the located
JSONC syntax; `package` owns the package contract and parsed source
model (`manifest/`, `lock.rs`, `identity.rs`, `files.rs`, `module.rs`
— `ParsedModule`, package `Interner`, `Doc::parse` once, module
discovery/staging, `PackageInput` — and `provider_files.rs`); `bundle`
owns the source-zip transport (`entry.rs`, `zip.rs`, `srczip.rs`) and the
entries-to-parsed-package-rows load (`load.rs`); `pack` owns the directory
lane (`tree.rs`, `walk.rs`, `dir.rs`, `check.rs`); `program` owns the
frozen `Bundle`/`Pkg`/`Builder` value and its `Bundle::parse` wire entry;
`run` owns `Session`, `SessionBuilder`, `RutRun`, `Walk`, `CompiledRun`,
`Diag`, `RunError` and the compile door.

## The packages

`pkgs/` is the repo's one user-package home: ONE directory per package.
Every row's source is `rut/`, an ordinary package directory (`rut.jsonc`
naming itself — its `"version"` is the workspace's — plus `src/`), the
one address `rut publish` packs. A row whose rut source declares `host
function` rows and uses external artifacts declares them in
`host.providers` (committed under `rut/host/<channel>/…`) and carries
its provider source crate at `host/` (`rut-<name>`, built with
`rut-provider`; any other package directory uses `<dir>/provider/`).
External artifacts are rebuilt with plain cargo using the pinned
`1.100.0` toolchain, committed `Cargo.lock`, and the target/flags/channel
recipes in [building provider artifacts with
cargo](providers.md#building-provider-artifacts-with-cargo); `rut` has no
artifact-build/check command. Validation belongs to manifest row grammar,
pack channel/regular-file gates, `rut-wasmcheck` at boot, and the
exact-`Spec` boot row join. The root `provider.lock.json` is the
committed ledger of those cargo-built artifacts (sha256/recipe/spec
hash), maintained by the documented recipe and never rewritten by a
CLI. A package that declares `{ "kind": "rust", "abi": 1 }` is
declaration-only: no artifact file or directory, no artifact bytes in
`Spec`/zip, no provider crate shipped with it, no `provider.lock.json`
entry, and nothing to build or check. The fixture
`crates/rut-testkit/tests/data/provider-fixtures/rust-host` and example
`examples/rust-embed-host` show the layout: a source package declaring
`{ "kind": "rust", "abi": 1 }` with the Rust provider code in a
companion crate built into the embedding binary. A
pure-rut row (no host rows) is `rut/` alone: no artifacts, no crate — it
is source, mounted through a manifest row like any package. The engine
surface `builtin` is not a `pkgs/` row: its source tree lives at
`crates/rut-driver/builtin/` (`rut.jsonc` + `src/`), embedded by the
driver, never offered or published.

| package | `rut/` half | implementation |
|---|---|---|
| `ink` | the logger rows + `Logger` wrapper struct | `pkgs/ink/host` provider crate → `wasi` (`wasm32-wasip3` component; `wasi:cli`+`clocks`+`random`) + `web-wasm` (`browser:console`) artifacts |
| `http` | the HTTP rows in `net/` + `stream/` + `HttpClient` face | `pkgs/http/host` provider crate → `wasi` (`wasm32-wasip3` component; `wasi:http`+`cli`+`clocks`+`random`) + `web-wasm` (`browser:fetch`) artifacts |
| `flow` | the push pipeline (`Flow<E>`) | pure rut: source only |
| `json` | the serde pkg over ambient `[T]`/`map<K, V>` | pure rut: source only |
| `sse` | the event-stream pkg over `http` | pure rut: source only |

Nothing in the engine knows the packages' names — deps are resolved by
name from manifests. The gates hold the law:
`crates/rut-testkit/tests/packages_gate.rs` checks the layout, embedded
zip bytes vs the packer, no production path reach, and the build-script
embed door; `test_home_gate` walks every crate's `src/` and the package
provider crates.

## The playground

`demo/` is a React + rspack + TypeScript page over the wasm build. The
outer module `rut-wasm` embeds the compiler, driver, host, `rut-wasmi`,
the runtime artifact, and fixed provider-bearing package zips; the
pinned JS face is documented in [the browser wasm engine](browser.md):
`compile(src)` returns `diags`, `ast`, `dump`, `runnable`, `error`;
`run(fuel, heap)` returns lines, trap, err, decimal fuelUsed/heapBytes,
pending, nextDeadline; `resume()` drives pending work without refueling;
`abandon()` cancels gracefully; `mount_package`/`set_capabilities` are
idle-only world mutations. Fuel is off by default (`0n` uncapped) and
opts in through the page's fuel box; auto-runs keep a checkpoint watchdog
so unbounded loops trip a terminal trap instead of hanging the page. The
served artifact is deployed at <https://playground.rut.hpp2334.com>.
